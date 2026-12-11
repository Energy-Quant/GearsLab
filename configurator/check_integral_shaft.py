#!/usr/bin/env python3
"""Verify GearLab's integral shaft against an immutable ZIP in a disposable host."""

import argparse
import hashlib
import json
import math
from pathlib import Path
import tempfile

from check_shaft_fit import MANUAL, cli, environment, session

STOCK = "Shaft blank"
OTHER = "Other shaft"
WITNESS = "Witness"
WIDTH = 12
BASE = {"layout": "shafts", "series": "iso", "target_ratio": 1.94, "width_mm": WIDTH}


def near(actual, expected, tolerance=1e-5):
    assert math.isclose(actual, expected, rel_tol=0, abs_tol=tolerance), (
        actual,
        expected,
    )


def point_matches(actual, expected):
    for a, b in zip(actual, expected, strict=True):
        near(a, b)


def bodies(cmd):
    return {row["name"]: row for row in cmd("inspect.measure")["bodies"]}


def owners(tree):
    return {
        name: (component["id"], component["occurrences"])
        for component in tree["components"]
        for name in component["bodies"]
    }


def geometry(cmd, plugin_id):
    return {
        "bodies": bodies(cmd),
        "assembly": cmd("component.list", compact=True, bodies=True),
        "joints": cmd("joint.list", quiet=True),
        "motion": cmd("motion.list"),
        "storage": cmd("storage.get", plugin=plugin_id)["document"],
    }


def unchanged(cmd, plugin_id):
    doc = cmd("document.inspect", bodies=False, timeline="summary")
    return (
        cmd("document.revision"),
        doc["undo"],
        doc["redo"],
        doc["timeline"],
        geometry(cmd, plugin_id),
    )


def face(cmd, body, predicate, occurrence=None):
    (row,) = [f for f in cmd("model.faces", body=body)["faces"] if predicate(f)]
    assert row["point"] is not None, row
    pick = {"type": "face", "body": body, "index": row["index"], "point": row["point"]}
    if occurrence is not None:
        pick["path"] = [occurrence]
    return pick


def cylinder_face(cmd, name, radius, occurrence=None):
    return face(
        cmd,
        name,
        lambda f: (
            f["surface_type"] == "cylinder"
            and math.isclose(f["cylinder"]["radius"], radius)
        ),
        occurrence,
    )


def plane(cmd, body, axis, station, occurrence=None):
    return face(
        cmd,
        body,
        lambda f: (
            f["surface_type"] == "plane" and math.isclose(f["point"][axis], station)
        ),
        occurrence,
    )


def make_fixture(cmd, style, *, placed=False):
    cmd("file.new")
    occurrence = None
    if placed:
        component = cmd(
            "component.create", name="Blank component", grounded=False, activate=True
        )
        occurrence = component["occurrence"]
    blank_radius = 40 if style == "containment" else 8
    cmd(
        "solid.cylinder",
        name="Blank stock feature",
        radius=blank_radius,
        height=30 if style == "containment" else 7,
        body_name=STOCK,
    )
    if style == "stepped":
        cmd(
            "solid.cylinder",
            name="Journal feature",
            radius=3,
            height=16,
            base=[0, 0, 7],
            operation="join",
            targets=[STOCK],
        )
    cmd("component.activate", component=0)
    if placed:
        cmd("occurrence.ground", occurrence=occurrence, grounded=False)
        cmd(
            "occurrence.move",
            occurrence=occurrence,
            to_matrix=[[0, 0, 1, 16], [1, 0, 0, 4], [0, 1, 0, 8]],
        )
        cmd("component.capture_position")
        cmd("occurrence.ground", occurrence=occurrence, grounded=True)
    station = 8 if style == "gap" else 7
    cmd(
        "solid.cylinder",
        radius=5,
        height=25,
        body_name=OTHER,
        base=[20, 54, 8] if placed else [50, 0, station if style == "gap" else 0],
        axis="X" if placed else "Z",
    )
    cmd("solid.cylinder", radius=2, height=3, body_name=WITNESS, base=[120, 120, 0])
    axis, seat_station = (0, 23) if placed else (2, 7)
    picks = [
        cylinder_face(
            cmd, STOCK, 3 if style == "stepped" else blank_radius, occurrence
        ),
        cylinder_face(cmd, OTHER, 5),
    ]
    if style == "gap":
        # Fix the second shaft's datum at Z=8, keeping a 1 mm gap above the blank.
        cap = next(
            f
            for f in cmd("model.faces", body=OTHER)["faces"]
            if f["name"].endswith(":bottom")
        )
        (edge,) = [
            e
            for e in cmd("model.edges", body=OTHER)["edges"]
            if cap["name"] in e["name"]
        ]
        picks[1] = {
            "type": "edge",
            "body": OTHER,
            "index": edge["index"],
            "point": edge["mid"],
        }
    seat = None
    if style in {"stepped", "flat"}:
        seat = plane(cmd, STOCK, axis, seat_station, occurrence)
    cmd("select.set", items=picks)
    return seat, picks[0], axis, seat_station


def run(cmd, archive, package, sha, plugins, root):
    plugin_id = package["id"]
    cmd("plugin.install", path=str(archive), approval=package["approval"], archive=sha)

    def invoke(entry, params, *, preview=False, raw=False):
        result = cmd(
            "plugin.run",
            path=str(plugins / plugin_id),
            approval=package["approval"],
            entry=entry,
            params=params,
            preview=preview,
            raw=raw,
        )
        return result if raw else result["result"]

    assert invoke("gearlab-settings", {"language": "en"})["effective_language"] == "en"

    def parameters(style, placed=False):
        seat, target, axis, station = make_fixture(cmd, style, placed=placed)
        params = {
            **BASE,
            **invoke("capture-datums", {}),
            "join_selected": True,
            "join_target": [target],
        }
        if seat:
            params["seat_picks"] = [seat]
        return params, axis, station

    def reject(label, params, reason, *, preview_too=False, entry="en-spur"):
        before = unchanged(cmd, plugin_id)
        errors = []
        for preview in (True, False) if preview_too else (False,):
            reply = invoke(entry, params, preview=preview, raw=True)
            assert reply.get("isError"), (label, preview, reply)
            error = reply["structuredContent"]
            assert reason.casefold() in json.dumps(error).casefold(), (label, error)
            assert unchanged(cmd, plugin_id) == before, (label, preview)
            errors.append(error)
        assert errors[0] == errors[-1], errors
        print(
            json.dumps(
                {
                    "case": label,
                    "preview_and_apply": preview_too,
                    "unchanged": True,
                    "error": errors[0],
                }
            ),
            flush=True,
        )

    def verify_preview(params):
        before = unchanged(cmd, plugin_id)
        for entry in ("en-spur", "spur"):
            result = invoke(entry, params, preview=True)
            assert result["preview"] is True and result["preview_geometry"] is False, (
                result
            )
            assert (
                result["geometry_generated"] is False
                and result["join_verified"] is False
            ), result
            assert (result["target_body"], result["role_body"]) == (STOCK, "Pinion"), (
                result
            )
            assert result["manufacturing_status"] == (
                "References and blank checked. Apply checks contact and performs the join."
            ), result
            assert unchanged(cmd, plugin_id) == before, entry

    for style, placed in (("stepped", False), ("flat", False), ("stepped", True)):
        params, axis, station = parameters(style, placed=placed)
        fixture = geometry(cmd, plugin_id)

        ordinary = invoke(
            "en-spur", {**params, "join_selected": False, "join_target": []}
        )
        assert (
            ordinary.get("manufacturing") is not True
            and ordinary["motion_study"]["study"] >= 0
        )
        separate = bodies(cmd)
        assert set(separate) == {STOCK, OTHER, WITNESS, "Pinion", "Wheel"}
        pinion = separate["Pinion"]
        near(pinion["bbox"]["min"][axis], station)
        near(pinion["bbox"]["max"][axis], station + WIDTH)
        undo = cmd("edit.undo")
        assert undo["undone"], undo
        assert geometry(cmd, plugin_id) == fixture

        # Undo advances the revision. Reacquire the immutable face snapshot.
        cmd("select.set", items=json.loads(params["attachment_binding"])["picks"])
        params.update(invoke("capture-datums", {}))
        fixture = geometry(cmd, plugin_id)
        verify_preview(params)
        data = invoke("en-spur", params)
        assert data["manufacturing"] is True and data["connected_solid"] is True, data
        assert data["target_body"] == STOCK and data["role_body"] == "Pinion", data
        assert data["motion_study"] is None and data["preview"] is False
        assert cmd("joint.list", quiet=True) == fixture["joints"]
        assert cmd("motion.list") == fixture["motion"]
        assert cmd("storage.get", plugin=plugin_id)["document"] == data
        expected_volume = fixture["bodies"][STOCK]["volume_mm3"] + pinion["volume_mm3"]
        if style == "stepped":
            expected_volume -= math.pi * 3**2 * WIDTH

        def verify_result():
            result = bodies(cmd)
            assert set(result) == {STOCK, OTHER, WITNESS, "Wheel"}, result
            original = fixture["bodies"][STOCK]
            joined = result[STOCK]
            assert joined["closed"] is True and joined["kernel"]["shells"] == 1, joined
            near(joined["volume_mm3"], expected_volume)
            point_matches(
                joined["bbox"]["min"],
                [
                    min(a, b)
                    for a, b in zip(
                        original["bbox"]["min"], pinion["bbox"]["min"], strict=True
                    )
                ],
            )
            point_matches(
                joined["bbox"]["max"],
                [
                    max(a, b)
                    for a, b in zip(
                        original["bbox"]["max"], pinion["bbox"]["max"], strict=True
                    )
                ],
            )
            for name in (OTHER, WITNESS):
                assert result[name] == fixture["bodies"][name], (name, result[name])
            point_matches(
                result["Wheel"]["bbox"]["min"], separate["Wheel"]["bbox"]["min"]
            )
            point_matches(
                result["Wheel"]["bbox"]["max"], separate["Wheel"]["bbox"]["max"]
            )
            before = owners(fixture["assembly"])
            after = owners(cmd("component.list", compact=True, bodies=True))
            assert all(before[n] == after[n] for n in before), (before, after)
            timeline = cmd("document.inspect", bodies=False, timeline="summary")[
                "timeline"
            ]
            combines = [f for f in timeline if f["name"] == "GearLab integral shaft"]
            (combine,) = combines
            assert combine["type"] == "CombineFeature" and not combine.get("error"), (
                combine
            )

        verify_result()
        undo = cmd("edit.undo")
        assert undo["undone"], undo
        after_undo = geometry(cmd, plugin_id)
        assert after_undo == fixture, (
            undo,
            list(k for k in fixture if fixture[k] != after_undo[k]),
        )
        cmd("edit.redo")
        verify_result()
        path = str(root / f"{style}-{placed}.sc")
        cmd("file.save", path=path)
        cmd("doc.open", path=path)
        verify_result()
        assert cmd("joint.list", quiet=True) == fixture["joints"]
        assert cmd("motion.list") == fixture["motion"]
        assert cmd("storage.get", plugin=plugin_id)["document"] == data
        print(
            json.dumps(
                {
                    "case": style,
                    "placed": placed,
                    "one_shell": True,
                    "volume_mm3": expected_volume,
                    "undo": True,
                    "reopen": True,
                }
            ),
            flush=True,
        )

    params, _, _ = parameters("stepped")
    reject("missing_target", {**params, "join_target": []}, "one face")
    reject(
        "duplicate_target",
        {**params, "join_target": params["join_target"] * 2},
        "too many items",
    )
    witness = cylinder_face(cmd, WITNESS, 2)
    reject(
        "wrong_target",
        {**params, "join_target": [witness]},
        "one shaft reference",
        preview_too=True,
    )
    witness_seat = plane(cmd, WITNESS, 2, 3)
    reject(
        "wrong_seat",
        {**params, "seat_picks": [witness_seat]},
        "seat must belong",
        preview_too=True,
    )
    join_request = {k: v for k, v in params.items() if k not in BASE}
    reject("manual_17_33", {**join_request, **MANUAL}, "17/33", preview_too=True)
    reject(
        "unsupported_legacy",
        {"join_selected": True},
        "does not join",
        preview_too=True,
        entry="configure",
    )
    cmd(
        "solid.cylinder",
        radius=1,
        height=1,
        base=[150, 150, 0],
        body_name="Revision change",
    )
    reject("stale_target", params, "document changed", preview_too=True)
    params, _, _ = parameters("stepped")
    linked = cmd("component.create", name="Preexisting support", activate=False)
    cmd(
        "joint.as_built",
        type="rigid",
        a=0,
        b=linked["occurrence"],
        name="Preexisting shaft support",
        at={
            "occurrence": 0,
            "body": STOCK,
            "circle": next(
                f["name"]
                for f in cmd("model.faces", body=STOCK)["faces"]
                if f["index"] == params["join_target"][0]["index"]
            ),
        },
    )
    cmd("select.set", items=json.loads(params["attachment_binding"])["picks"])
    params.update(invoke("capture-datums", {}))
    reject("preexisting_joint", params, "existing joint", preview_too=True)
    for style, reason in (
        ("gap", "no contact was found"),
        ("containment", "one solid"),
    ):
        params, _, _ = parameters(style)
        verify_preview(params)
        reject(style, params, reason)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path)
    archive = parser.parse_args().archive.resolve(strict=True)
    with tempfile.TemporaryDirectory(prefix="gearlab-integral-shaft-") as tmp:
        root = Path(tmp)
        env = environment(root)
        package = cli(env, "plugin", "check", archive, "--json")
        assert package["ok"] and not package["problems"], package
        sha = hashlib.sha256(archive.read_bytes()).hexdigest()
        print(
            json.dumps(
                {"archive": str(archive), "sha256": sha, "plugin": package["version"]}
            ),
            flush=True,
        )
        plugins = root / "plugins"
        with session(env, root, archive, plugins) as cmd:
            run(cmd, archive, package, sha, plugins, root)


if __name__ == "__main__":
    main()
