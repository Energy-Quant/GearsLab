#!/usr/bin/env python3
"""Check scoped sectional sketch visibility or recover an existing GearLab hypoid."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import tempfile
import zipfile

import check_family_seats as seating
from check_attached_families import FRAME, ORIGIN, world
from check_epicyclic import install
from check_host import isolated_env
from check_layout import fingerprints
from check_mate import run, step
from check_shaft_fit import session


USER_SKETCH = "Pinion tooth sector section 01"


def document(path):
    with zipfile.ZipFile(path) as archive:
        return json.loads(archive.read("document.json"))


def sectional_ids(doc, *, with_backing=False):
    """Follow feature references, requiring backing on both members when requested."""
    features = {f["id"]: f for f in doc["features"]}
    members = {}
    for name in ("Pinion", "Wheel"):
        loft, = [f for f in features.values()
                 if f["type"] == "loft" and f["name"] == f"{name} indexed tooth sections"]
        component = loft["component"]
        trim, = [f for f in features.values() if f["type"] == "revolve"
                 and f.get("component") == component and f["name"] == f"{name} sectional face limits"
                 and f["operation"] == "intersect"]
        sections = [section["sketch"] for section in loft["sections"]]
        assert len(sections) >= 9 and len(set(sections)) == len(sections)
        refs = [(sketch, f"{name} tooth sector section {i:02}")
                for i, sketch in enumerate(sections, 1)]
        refs.append((trim["sketch"], f"{name} sectional blank meridian"))
        backing = [f for f in features.values()
                   if f.get("component") == component and f["type"] == "revolve"
                   and f["name"] == f"{name} root backing" and f["operation"] == "join"
                   and f["targets"] == [name]]
        if with_backing or backing:
            revolve, = backing
            refs.append((revolve["sketch"], f"{name} root backing meridian"))
        for sketch, label in refs:
            f = features[sketch]
            assert (f["type"], f["component"], f["name"]) == ("sketch", component, label), f
        members[component] = {sketch for sketch, _ in refs}
        assert len(members[component]) == len(refs)
    assert len(members) == 2 and 0 not in members
    return members


def sketch_visibility(result):
    return {s["id"]: s["visible"] for s in result["sketches"]}


def verify_groups(saved, inspection, user_id=None):
    doc = document(saved)
    members = sectional_ids(doc, with_backing=True)
    groups = doc["browser_groups"]
    assert len(groups) == 2
    visibility = sketch_visibility(inspection)
    expected_keys = set()
    for component, ids in members.items():
        group, = [g for g in groups if g["component"] == component and g["folder"] == "sketches"]
        occurrence, = [o["id"] for o in doc["occurrences"] if o["component"] == component]
        expected_keys.add(f"o:{occurrence}/g{group['id']}")
        assert set(group["items"]) == {str(id_) for id_ in ids}, group
        assert all(visibility[id_] is False for id_ in ids), visibility
    assert visibility.keys() == set().union(*members.values()) | (
        {user_id} if user_id is not None else set()
    ), visibility
    if user_id is not None:
        assert visibility[user_id] is True, visibility
    assert set(doc["visibility"]["hidden_folders"]) == expected_keys, doc["visibility"]
    return sorted(expected_keys)


def check(archive, scratch):
    plugin, approval = install(archive, scratch)
    test_user_sketch(plugin, approval, scratch)
    test_attached_user_sketch(archive, plugin, approval, scratch)
    for offset in (8, -9):
        results = []
        for preview in (True, False):
            model = scratch / f"hypoid-{offset}-{preview}.sc"
            reply, inspected, measured = run(scratch, "build", [
                step("plugin.run", path=str(plugin), approval=approval, entry="bevel-family",
                     params={"bevel_style": "hypoid", "axis_offset_mm": offset}, preview=preview),
                step("document.inspect"),
                step("inspect.measure", bodies=["Pinion", "Wheel"]),
            ], "--save", model)
            assert reply["result"]["preview"] is preview, reply
            bodies = {body["name"]: body for body in measured["bodies"]}
            assert bodies.keys() == {"Pinion", "Wheel"} and all(
                b["closed"] and b["volume_mm3"] > 0 for b in bodies.values()
            ), measured
            groups = verify_groups(model, inspected)
            reopened, = run(scratch, "reopen", [step("document.inspect")], "--in", model)
            assert verify_groups(model, reopened) == groups
            results.append(fingerprints(model))
            assert results[-1]["poses"]["Wheel:1"][3][1] == offset
            print(json.dumps({"offset_mm": offset, "preview": preview, "groups": groups,
                              **results[-1]}), flush=True)
        assert results[0] == results[1], results
    test_manufactured_user_sketch(archive, plugin, approval, scratch)


def test_user_sketch(plugin, approval, scratch):
    # Preview supports an existing design. Standalone Apply requires an empty one.
    model = scratch / "hypoid-user-sketch.sc"
    created, _, _, _, inspected = run(scratch, "with-user-sketch", [
        step("sketch.create", plane="XY", name=USER_SKETCH),
        step("sketch.rectangle.two_point", p0=[-40, -30], p1=[-36, -26]),
        step("sketch.finish"),
        step("plugin.run", path=str(plugin), approval=approval, entry="bevel-family",
             params={"bevel_style": "hypoid", "axis_offset_mm": 8}, preview=True),
        step("document.inspect"),
    ], "--save", model)
    user_id = created["sketch"]
    verify_groups(model, inspected, user_id)
    reopened, = run(scratch, "reopen", [step("document.inspect")], "--in", model)
    verify_groups(model, reopened, user_id)
    print(json.dumps({"offset_mm": 8, "preview": True, "user_sketch_visible": True}), flush=True)


def test_attached_user_sketch(archive, plugin, approval, scratch):
    offset = -9
    with session(os.environ, scratch, archive, scratch) as execute:
        execute("component.create", name="Test stand", grounded=True)
        user = execute("sketch.create", name=USER_SKETCH,
                       plane={"origin": ORIGIN, "x_dir": FRAME[0], "y_dir": FRAME[1]})["sketch"]
        execute("sketch.line", points=[[0, 0], [3, 2]])
        execute("sketch.finish")
        start = world((0, offset, 0))
        end = [coordinate + 10 * direction for coordinate, direction in zip(start, FRAME[0])]
        execute("construct.axis.two_points", name="Second support",
                a={"point": start}, b={"point": end})
        execute("component.activate", component=0)
        execute("select.set", items=[
            {"type": "external_sketch_point", "sketch": user, "id": "l1.start"},
            {"type": "axis", "name": "Second support"},
        ])
        binding = execute("plugin.run", path=str(plugin), approval=approval,
                          entry="capture-datums", params={})["result"]
        result = execute("plugin.run", path=str(plugin), approval=approval, entry="bevel-family",
                         params={**binding, "bevel_style": "hypoid", "axis_offset_mm": offset})["result"]
        assert result["build_mode"] == "attached" and result["preview"] is False
        model = scratch / "hypoid-attached.sc"
        execute("file.save", path=str(model))
        verify_groups(model, execute("document.inspect"), user)
        execute("doc.open", path=str(model))
        verify_groups(model, execute("document.inspect"), user)
    print(json.dumps({"offset_mm": offset, "attached_apply": True, "user_sketch_visible": True}), flush=True)


def test_manufactured_user_sketch(archive, plugin, approval, scratch):
    entry, options, members, shafts, _ = seating.CASES["hypoid-positive"]
    with session(os.environ, scratch, archive, scratch) as execute:
        execute("doc.open", path=str(scratch / "hypoid-8-False.sc"))
        back_webs = []
        for member, (origin, axis, _, side) in zip(members, shafts):
            patches = {}
            for face in execute("model.faces", body=member)["faces"]:
                if face["surface_type"] != "plane" or not face["exact"]:
                    continue
                if seating.dot(face["plane_normal"], axis) > 1 - 1e-8:
                    station = seating.dot(seating.add(face["point"], origin, -1), axis)
                    patches.setdefault(round(station, 6), []).append((face["area"], station))
            web = max(patches.values(), key=lambda group: sum(area for area, _ in group))
            back_webs.append((origin, axis, web[0][1], side))

        execute("file.new", name="Seated hypoid fixture")
        seating.fixture(execute, back_webs, False)
        user = execute("sketch.create", name=USER_SKETCH, plane="XY")["sketch"]
        execute("sketch.line", points=[[120, 80], [125, 80]])
        execute("sketch.finish")
        axes, seats = [], []
        for i, (origin, axis, station, _) in enumerate(back_webs, 1):
            name = f"Shaft stock {i}"
            faces = execute("model.faces", body=name)["faces"]
            side = max((f for f in faces if f["surface_type"] == "cylinder"),
                       key=lambda f: f["cylinder"]["radius"])
            axes.append(seating.face_pick(name, side))
            point = seating.world(seating.add(origin, axis, station))
            seat = seating.end_at(faces, point, seating.direction(axis), -1)
            seats.append(seating.face_pick(name, seat))

        execute("select.set", items=axes)
        binding = execute("plugin.run", path=str(plugin), approval=approval,
                          entry="capture-datums", params={})["result"]
        result = execute("plugin.run", path=str(plugin), approval=approval, entry=entry,
                         params={**binding, **options, "seat_picks": seats,
                                 "join_selected": True, "join_target": [axes[0]]})["result"]
        assert result["manufacturing"] and result["connected_solid"], result
        assert result["target_body"] == "Shaft stock 1" and result["role_body"] == "Pinion", result
        model = scratch / "hypoid-seated-join.sc"
        execute("file.save", path=str(model))
        groups = verify_groups(model, execute("document.inspect"), user)
        execute("file.new", name="Fresh design")
        execute("doc.open", path=str(model))
        assert verify_groups(model, execute("document.inspect"), user) == groups
        bodies = {body["name"]: body for body in execute("inspect.measure")["bodies"]}
        assert "Pinion" not in bodies and {"Wheel", "Shaft stock 1"} <= bodies.keys()
        assert all(b["closed"] and b["volume_mm3"] > 0 for b in bodies.values())
        assert not execute("joint.list")["joints"] and not execute("motion.list")["studies"]
    print(json.dumps({"offset_mm": 8, "seated_join": True, "user_sketch_visible": True,
                      "groups_hidden_after_reopen": groups}), flush=True)


def recover(source, output, scratch):
    # Early refusal keeps the original and any existing destination intact.
    if output.exists():
        raise ValueError(f"Destination already exists: {output}")
    with zipfile.ZipFile(source) as archive:
        report = json.loads(archive.read("plugins/gearlab-configurator/data.json"))
    report = report.get("document", report)
    if report["input"].get("bevel_style") != "hypoid":
        raise ValueError("Expected an existing GearLab hypoid document")
    ids = set().union(*sectional_ids(document(source), with_backing="root_backing" in report).values())
    before = fingerprints(source)
    model = scratch / "recovered.sc"
    original, _, hidden = run(scratch, "recover", [
        step("document.inspect"),
        step("browser.visibility", visible=False, items=sorted(ids)),
        step("document.inspect"),
    ], "--in", source, "--save", model)
    expected = sketch_visibility(original) | dict.fromkeys(ids, False)
    reopened, = run(scratch, "reopen", [step("document.inspect")], "--in", model)
    assert sketch_visibility(hidden) == sketch_visibility(reopened) == expected
    assert fingerprints(model) == before
    with output.open("xb") as file:
        file.write(model.read_bytes())
    print(json.dumps({"output": str(output), "sketches_hidden": len(ids), **before}), flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    modes = parser.add_subparsers(dest="mode", required=True)
    modes.add_parser("check").add_argument("archive", type=Path)
    recovery = modes.add_parser("recover")
    recovery.add_argument("source", type=Path)
    recovery.add_argument("output", type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="hypoid-artifacts-") as tmp:
        scratch = Path(tmp)
        os.environ.update(isolated_env(scratch))
        os.environ.pop("SOLIDCRAFT_PLUGINS_DIR", None)
        if args.mode == "recover":
            recover(args.source.resolve(strict=True), args.output.resolve(), scratch)
        else:
            archive = args.archive.resolve(strict=True)
            print(json.dumps({"archive": str(archive),
                              "sha256": hashlib.sha256(archive.read_bytes()).hexdigest()}), flush=True)
            check(archive, scratch)


if __name__ == "__main__":
    main()
