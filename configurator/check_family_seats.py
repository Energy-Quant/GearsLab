#!/usr/bin/env python3
"""Exercise physical axial seats on tilted SolidCraft fixtures with a GearLab ZIP."""

import argparse
import hashlib
import json
import math
from pathlib import Path
import tempfile

from check_shaft_fit import cli, close, environment, session


ORIGIN = (17, -3, 8)
FRAME = ((1, 0, 0), (0, 0.8, -0.6), (0, 0.6, 0.8))
Z = FRAME[2]
WORM = {"worm_length_mm": 24, "wheel_face_width_mm": 8, "wheel_blank_width_mm": 16}
CYCLOID = {"stator_style": "housing", "face_width_mm": 9}


def dot(a, b):
    return sum(x * y for x, y in zip(a, b))


def add(a, b, scale=1):
    return tuple(x + scale * y for x, y in zip(a, b))


def direction(v):
    return tuple(dot(v, col) for col in zip(*FRAME))


def world(v):
    return add(ORIGIN, direction(v))


def bevel_case(style, offset=0):
    options = {
        "bevel_style": style,
        "pinion_teeth": 20,
        "wheel_teeth": 40,
        "outer_module_mm": 3,
        "face_width_mm": 9 if style in {"spherical", "octoid"} else 20,
    }
    if style == "hypoid":
        options["axis_offset_mm"] = offset
    shafts = [((0, 0, 0), (0, 0, 1), None, 1), ((0, offset, 0), (1, 0, 0), None, 1)]
    return (
        "bevel-family",
        options,
        ("Pinion", "Wheel"),
        shafts,
        ("Pinion shaft", "Wheel shaft", -0.5),
    )


def component_name(member):
    return "Worm" if member in {"Worm ZA", "Worm ZN", "Globoid worm"} else member


CASES = {
    "spherical": bevel_case("spherical"),
    "octoid": bevel_case("octoid"),
    "oblique": bevel_case("oblique"),
    "circular": bevel_case("circular"),
    "hypoid-positive": bevel_case("hypoid", 8),
    "hypoid-negative": bevel_case("hypoid", -9),
    "worm": (
        "worm-family",
        WORM,
        ("Worm ZA", "Wheel"),
        [((0, 0, 0), (0, 0, 1), -12, -1), ((0, 67, 0), (1, 0, 0), 8, 1)],
        ("Worm shaft", "Wheel shaft", 2 / 30),
    ),
    "worm-zn": (
        "worm-family",
        {**WORM, "worm_profile": "zn", "wheel_blank_width_mm": 0},
        ("Worm ZN", "Wheel"),
        [((0, 0, 0), (0, 0, 1), -12, -1), ((0, 67, 0), (1, 0, 0), 4, 1)],
        ("Worm shaft", "Wheel shaft", 2 / 30),
    ),
    "globoid": (
        "worm-family",
        {**WORM, "worm_form": "globoid"},
        ("Globoid worm", "Wheel"),
        [((0, 0, 0), (0, 0, 1), -12, -1), ((0, 67, 0), (1, 0, 0), 8, 1)],
        ("Worm shaft", "Wheel shaft", 2 / 30),
    ),
    "rack": (
        "rack-pinion",
        {"width_mm": 13},
        ("Pinion", "Rack"),
        [((0, 0, 0), (0, 0, 1), 13, 1), ((0, -20, 0), (1, 0, 0), 7, 0)],
        ("Pinion shaft", "Rack slide", 20 * math.pi / 180),
    ),
    "planetary": (
        "planetary-draft",
        {"face_width_mm": 11},
        ("Sun",),
        [((0, 0, 0), (0, 0, 1), 0, -1)],
        ("Sun shaft", "Carrier shaft", 0.25),
    ),
    "cycloidal": (
        "cycloidal-draft",
        CYCLOID,
        ("Eccentric",),
        [((0, 0, 0), (0, 0, 1), -2.5, -1)],
        ("Eccentric shaft", "Output shaft", -1 / 11),
    ),
}


def face_pick(body, face):
    return {
        "type": "face",
        "body": body,
        "index": face["index"],
        "point": face["point"],
    }


def end_at(faces, origin, axis, sign):
    matches = [
        face
        for face in faces
        if face["surface_type"] == "plane"
        and face["exact"]
        and dot(face["plane_normal"], axis) * sign > 1 - 1e-8
        and abs(dot(add(face["point"], origin, -1), axis)) < 1e-5
    ]
    assert matches, ("no matching planar face", origin, axis, sign)
    return max(matches, key=lambda face: face["area"])


def fixture(cmd, shafts, apex):
    stand = cmd("component.create", name="Tilted stand", grounded=False)["occurrence"]
    for i, (origin, axis, seat, side) in enumerate(shafts):
        length = 5
        base = add(origin, axis, seat - (length if side < 0 else 0))
        name = f"Shaft stock {i + 1}"
        cmd(
            "solid.cylinder",
            body_name=name,
            base=base,
            axis=axis,
            radius=3.0,
            height=length,
        )
        if side:
            # A 2 mm journal reaches 0.7 mm inside the gear while leaving a real
            # annular shoulder from radius 2 to 3 mm in the stock's end plane.
            journal = add(origin, axis, seat - (0.7 if side > 0 else 0.3))
            cmd(
                "solid.cylinder",
                base=journal,
                axis=axis,
                radius=2,
                height=1,
                operation="join",
                targets=[name],
            )
    if apex:
        cmd(
            "solid.cylinder",
            body_name="Apex stock",
            base=(0, 0, -5),
            radius=3,
            height=5,
        )
    cmd(
        "solid.cylinder", body_name="Wrong stock", radius=2, height=5, base=(70, 50, 37)
    )
    cmd("component.activate", component=0)
    matrix = [[*row, offset] for row, offset in zip(zip(*FRAME), ORIGIN)]
    moved = cmd("occurrence.move", occurrence=stand, space="world", to_matrix=matrix)
    assert moved["pending"] is False and not moved.get("warning"), moved
    cmd("occurrence.ground", occurrence=stand, grounded=True)
    return stand


def state(cmd, plugin):
    return (
        cmd("document.revision"),
        cmd("component.list"),
        cmd("inspect.measure"),
        cmd("joint.list"),
        cmd("storage.get", plugin=plugin)["document"],
    )


def run(cmd, package, plugins, archive, sha, root, label):
    entry, options, members, shafts, (driver, follower, ratio) = CASES[label]
    cmd("plugin.install", path=str(archive), approval=package["approval"], archive=sha)
    plugin = package["id"]
    args = {"path": str(plugins / plugin), "approval": package["approval"]}
    reference_rotations = {}
    if entry == "bevel-family":
        # Read each physical back web from a free-standing reference build.
        # Locate the broad, axial-facing planar face of each stock web. This
        # does not depend on the adapter's stations or the blank's thickness.
        baseline = cmd(
            "plugin.run", **args, entry=entry, params={**options, "build_mode": "parts"}
        )["result"]
        assert baseline["geometry_generated"], baseline
        back_webs = []
        for member, (origin, axis, _, side) in zip(members, shafts):
            by_station = {}
            for face in cmd("model.faces", body=member)["faces"]:
                if face["surface_type"] != "plane" or not face["exact"]:
                    continue
                if dot(face["plane_normal"], axis) < 1 - 1e-8:
                    continue
                station = dot(add(face["point"], origin, -1), axis)
                # Circular patterns can retain coplanar patches of one web.
                by_station.setdefault(round(station, 6), []).append(
                    (face["area"], station)
                )
            assert by_station, (member, "no axial-facing planar web")
            patches = max(
                by_station.values(), key=lambda group: sum(area for area, _ in group)
            )
            area = sum(area for area, _ in patches)
            station = patches[0][1]
            assert area > math.pi * 3**2 and station > 20, (member, area, station)
            back_webs.append((origin, axis, station, side))
        shafts = back_webs
        reference_rotations = {
            c["name"]: c["occurrences"][0]["transform"][:3]
            for c in cmd("component.list")["components"]
            if c["name"] in members
        }
        cmd("file.new", name="Shoulder fixture")
    elif entry == "worm-family":
        reference_rotations = {
            members[0]: ((1, 0, 0), (0, 1, 0), (0, 0, 1)),
            "Wheel": ((0, -1, 0), (0, 0, -1), (1, 0, 0)),
        }
    axial_shift = 14 if len(shafts) == 1 else 0
    placed_shafts = [
        (add(origin, axis, axial_shift), axis, seat, side)
        for origin, axis, seat, side in shafts
    ]
    stand = fixture(cmd, placed_shafts, label == "spherical")
    axes, seats, wrong_seats, planes, guide_face = [], [], [], [], None
    for i, (origin, axis, seat, side) in enumerate(placed_shafts):
        name = f"Shaft stock {i + 1}"
        faces = cmd("model.faces", body=name)["faces"]
        wall = max(
            (f for f in faces if f["surface_type"] == "cylinder"),
            key=lambda f: f["cylinder"]["radius"],
        )
        assert (
            wall["exact"]
            and abs(dot(wall["cylinder"]["axis"], direction(axis))) > 1 - 1e-8
        ), wall
        axes.append(face_pick(name, wall))
        cap = end_at(
            faces,
            world(add(origin, axis, seat)),
            direction(axis),
            -1 if side >= 0 else 1,
        )
        if side == 0:
            guide_face = face_pick(name, cap)
            continue
        seats.append(face_pick(name, cap))
        planes.append(cap)
        other = end_at(
            faces, world(add(origin, axis, seat + side * 5)), direction(axis), side
        )
        wrong_seats.append(face_pick(name, other))

    cmd("select.set", items=axes)
    captured = cmd("plugin.run", **args, entry="capture-datums", params={})["result"]
    params = {**captured, **options, "seat_picks": seats}
    fixture_file = root / "fixture.sc"
    cmd("file.save", path=str(fixture_file))
    before = state(cmd, plugin)

    def reject(changes, reason):
        reply = cmd(
            "plugin.run", **args, entry=entry, raw=True, params={**params, **changes}
        )
        assert reply.get("isError"), reply
        assert reason in str(reply), reply
        assert state(cmd, plugin) == before

    if len(shafts) == 2:
        reject({"seat_picks": [wrong_seats[0], *seats[1:]]}, "preserve the mesh")
    if label == "spherical":
        faces = cmd("model.faces", body="Apex stock")["faces"]
        (wall,) = [face for face in faces if face["surface_type"] == "cylinder"]
        end = end_at(faces, ORIGIN, Z, 1)
        cmd("select.set", items=[face_pick("Apex stock", wall), axes[1]])
        apex_token = cmd("plugin.run", **args, entry="capture-datums", params={})[
            "result"
        ]
        reject(
            {**apex_token, "seat_picks": [face_pick("Apex stock", end), seats[1]]},
            "preserve the mesh",
        )
        cmd("select.set", items=axes)
    if guide_face:
        reject({"seat_picks": [guide_face]}, "no suitable planar contact face")
    else:
        wrong = next(
            f
            for f in cmd("model.faces", body="Wrong stock")["faces"]
            if f["surface_type"] == "plane"
        )
        reject({"seat_picks": [face_pick("Wrong stock", wrong)]}, "selected shaft")
    wrong_join = face_pick(
        "Wrong stock", cmd("model.faces", body="Wrong stock")["faces"][0]
    )
    reject(
        {"join_selected": True, "join_target": [axes[1] if guide_face else wrong_join]},
        "no joinable part" if guide_face else "must match exactly one shaft",
    )

    if entry == "worm-family":
        reject({"worm_style": "worm"}, "lone worm")
    join_index = 1 if label == "worm" else 0
    join_options = {"join_selected": True, "join_target": [axes[join_index]]}
    preview = cmd(
        "plugin.run",
        **args,
        entry=entry,
        preview=True,
        params={**params, **join_options},
    )["result"]
    assert preview["preview"] and not preview["geometry_generated"], preview
    assert state(cmd, plugin) == before

    result = cmd("plugin.run", **args, entry=entry, params=params)["result"]
    assert result["geometry_generated"] and result["build_mode"] == "attached", result
    saved = root / "seated.sc"
    cmd("file.save", path=str(saved))
    cmd("doc.open", path=str(saved))
    components = {c["name"]: c for c in cmd("component.list")["components"]}
    (stand_occ,) = components["Tilted stand"]["occurrences"]
    assert stand_occ["grounded"] and stand_occ["id"] == stand
    assert stand_occ["transform"][3][:3] == list(ORIGIN), stand_occ
    stations = []
    for member, (origin, axis, seat, side), plane in zip(
        members, placed_shafts, planes
    ):
        (occurrence,) = components[component_name(member)]["occurrences"]
        transform = occurrence["transform"]
        world_axis = direction(axis)
        close(dot(transform[2][:3], world_axis), 1)
        for actual_axis, reference_axis in zip(
            transform, reference_rotations.get(member, ())
        ):
            close(math.dist(actual_axis[:3], direction(reference_axis[:3])), 0)
        shaft_delta = add(transform[3][:3], world(origin), -1)
        close(
            math.dist(
                shaft_delta, tuple(dot(shaft_delta, world_axis) * x for x in world_axis)
            ),
            0,
        )
        mating = end_at(
            cmd("model.faces", body=member)["faces"], plane["point"], world_axis, side
        )
        close(dot(mating["plane_normal"], plane["plane_normal"]), -1)
        actual = dot(add(mating["point"], transform[3][:3], -1), world_axis)
        close(actual, seat)
        stations.append(actual)
    # For rolling pairs the two lines fix the full mesh placement. The central
    # drives instead translate by the selected shoulder's 14 mm axial offset.
    for member, (origin, _, _, side) in zip(members, placed_shafts):
        if side == 0:
            assert (
                components[member]["occurrences"][0]["transform"]
                == components["Pinion"]["occurrences"][0]["transform"]
            )
            continue
        placed = components[component_name(member)]["occurrences"][0]["transform"][3][
            :3
        ]
        close(math.dist(placed, world(origin)), 0)
    stored = cmd("storage.get", plugin=plugin)["document"]
    assert stored["motion_study"] == result["motion_study"]
    details = {joint["name"]: joint for joint in cmd("joint.inspect")["joints"]}
    for i, plane in enumerate(planes, 1):
        support = details[f"GearLab mount {i}"]["a"]
        assert support["occurrence"] == stand and support["resolves"], support
        assert support["snap"]["end"] == plane["name"], support
    eccentric_faces = (
        cmd("model.faces", body="Eccentric")["faces"] if label == "cycloidal" else []
    )
    studies = cmd("motion.list")["studies"]
    (study,) = studies
    assert study["id"] == result["motion_study"]["study"]
    assert cmd("motion.play", study=study["id"], step=30)["moved"]
    native = cmd("joint.list")
    assert not native["errors"] and not native["conflicts"] and native["links"], native
    joints = {joint["name"]: joint for joint in native["joints"]}
    input_deg = result["stroke_deg"][1] / 4 if label == "rack" else 90
    close(joints[driver]["values"][0]["value"], input_deg)
    close(joints[follower]["values"][0]["value"], input_deg * ratio)
    # The upper contact is the exposed input flange band at z=-0.5. The
    # journal cap is at z=9 and has a laterally offset centroid.
    if label == "cycloidal":
        (occ,) = components["Eccentric"]["occurrences"]
        origin = occ["transform"][3][:3]
        faces = eccentric_faces
        flange = end_at(faces, add(origin, Z, -0.5), Z, 1)
        journal = end_at(faces, add(origin, Z, 9.0), Z, 1)
        close(flange["area"], math.pi * (8.5**2 - 5.85**2))
        close(math.dist(journal["centroid"], add(origin, Z, 9.0)), 1.5)

    cmd("doc.open", path=str(fixture_file))
    cmd("select.set", items=axes)
    captured = cmd("plugin.run", **args, entry="capture-datums", params={})["result"]
    joined = cmd(
        "plugin.run",
        **args,
        entry=entry,
        params={
            **captured,
            **options,
            "seat_picks": seats,
            **join_options,
        },
    )["result"]
    stock, role = f"Shaft stock {join_index + 1}", members[join_index]
    assert (
        joined["manufacturing"]
        and joined["connected_solid"]
        and joined["geometry_generated"]
    ), joined
    assert joined["target_body"] == stock and joined["role_body"] == role, joined
    manufactured = root / "manufactured.sc"
    cmd("file.save", path=str(manufactured))
    cmd("doc.open", path=str(manufactured))
    assert not cmd("motion.list")["studies"] and not cmd("joint.list")["joints"]
    bodies = {b["name"]: b for b in cmd("inspect.measure")["bodies"]}
    assert role not in bodies and all(
        b["closed"] and b["volume_mm3"] > 0 for b in bodies.values()
    )
    assert all(member in bodies for member in members if member != role)
    assert bodies[stock]["volume_mm3"] > 5 * math.pi * 3**2 + 0.7 * math.pi * 2**2
    return {
        "family": label,
        "local_seat_stations_mm": stations,
        "driver_deg": input_deg,
        "manufactured_role": role,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("zip", type=Path)
    parser.add_argument("families", nargs="*", metavar="FAMILY", help=", ".join(CASES))
    args = parser.parse_args()
    archive = args.zip.resolve(strict=True)
    sha = hashlib.sha256(archive.read_bytes()).hexdigest()
    for label in args.families or CASES:
        if label not in CASES:
            parser.error(f"unknown family: {label}")
        with tempfile.TemporaryDirectory(prefix="gearlab-family-seats-") as temp:
            root = Path(temp)
            env = environment(root)
            package = cli(
                env,
                "--plugins-dir",
                root / "plugins",
                "plugin",
                "check",
                archive,
                "--json",
            )
            assert package["ok"] and not package["problems"], package
            with session(env, root, archive, root / "plugins") as cmd:
                report = run(cmd, package, root / "plugins", archive, sha, root, label)
            print(
                json.dumps({**report, "zip_sha256": sha, "plugin": package["version"]}),
                flush=True,
            )


if __name__ == "__main__":
    main()
