#!/usr/bin/env python3
"""Isolated host regression for the epicyclic drafts."""
import hashlib
import json
import math
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

from check_host import cli
from check_mate import run, step

def install(archive, scratch):
    package = cli("plugin", "check", archive, "--json")
    assert package["ok"] and not package["problems"], package
    approval = package["approval"]
    sha = hashlib.sha256(archive.read_bytes()).hexdigest()
    cli("--plugins-dir", scratch, "--keep-plugin-approvals", "exec", "plugin.install",
        json.dumps({"path": str(archive), "approval": approval, "archive": sha}))
    return scratch / package["id"], approval


PLANETS = {"Sun", "Ring", "Carrier", "Planet 1", "Planet 2", "Planet 3"}
CYCLOID = {"Stator", "Eccentric", "Cycloid disk", "Output"}
CYCLOID_PINS = {f"Stator pin {i}" for i in range(1, 13)} | {"Eccentric", "Cycloid disk", "Output"}


def close(a, b, tolerance=1e-7):
    assert math.isfinite(a) and abs(a - b) <= tolerance, (a, b)


def wrap_deg(a):
    return (a + 180.0) % 360.0 - 180.0


def angle_deg(transform):
    return math.degrees(math.atan2(transform[0][1], transform[0][0]))


def translation(transform):
    return [transform[3][0], transform[3][1], transform[3][2]]


def components(tree):
    return {c["name"]: c for c in tree["components"] if c["id"] != 0}


def occurrence(comp):
    assert len(comp["occurrences"]) == 1, comp
    return comp["occurrences"][0]


def require_bodies(tree, measured, expected):
    cs = components(tree)
    assert set(cs) == expected, sorted(cs)
    bodies = {b["name"]: b for b in measured["bodies"]}
    for name in expected:
        assert cs[name]["bodies"] == [name], (name, cs[name]["bodies"])
        body = bodies[name]
        assert body["closed"] and body["volume_mm3"] > 0, (name, body)
    return cs, bodies


def require_links(listed, expected):
    joints = {j["name"]: j for j in listed["joints"]}
    assert not listed.get("errors") and not listed.get("conflicts")
    assert len(listed["links"]) == len(expected), listed["links"]
    for a_name, b_name, ratio in expected:
        pair = [x for x in listed["links"]
                if x["a"] == joints[a_name]["id"] and x["b"] == joints[b_name]["id"]]
        assert len(pair) == 1, (a_name, b_name, listed["links"])
        close(pair[0]["ratio"], ratio)
        assert pair[0].get("error") is None
    return joints


def joint_value(joint):
    return joint["values"][0]["value"]


def require_interference(result, label):
    assert result["budget_exceeded"] is False, (label, result)
    assert result["unchecked"] == [], (label, result["unchecked"])
    assert result["pairs_not_checked"] == 0, (label, result["pairs_not_checked"])
    assert result["interferences"] == [], (label, result["interferences"])
    assert result["count"] == 0, (label, result["count"])
    assert result["pairs_candidate"] > 0, (label, result["pairs_candidate"])
    return {
        "label": label,
        "pairs_candidate": result["pairs_candidate"],
        "pairs_intersected": result["pairs_intersected"],
        "ms": result["ms"],
    }


def phase_sweep(scratch, source, tag, joint, output, ratio, span):
    angles = [span * i / 12 for i in range(13)]
    steps = []
    for angle in angles:
        steps.extend((
            step("joint.drive", joint=joint, value=angle),
            step("joint.list"),
            step("inspect.interference", budget_s=30),
        ))
    results = run(scratch, tag + "-phase", steps, "--in", source)
    rows = []
    for i, angle in enumerate(angles):
        drive, listed, inter = results[3*i:3*i+3]
        assert not drive.get("errors") and not drive.get("conflicts")
        joints = {j["name"]: j for j in listed["joints"]}
        close(joint_value(joints[joint]), angle)
        close(joint_value(joints[output]), angle * ratio)
        row = require_interference(inter, f"{joint} {angle:g}")
        rows.append({"input_deg": angle, "output_deg": joint_value(joints[output]), **row})
    return rows


def unique_path(folder, name):
    path = folder / name
    if path.exists():
        raise RuntimeError(f"refusing to overwrite existing artifact: {path}")
    return path


def snapshot(source, target, view):
    subprocess.run([
        "solidcraft-cli", "snapshot", str(source), "--out", str(target),
        "--view", view, "--width", "1200", "--height", "900",
    ], check=True, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, timeout=120)


def build(scratch, plugin, approval, entry, tag, params=None):
    source = scratch / f"{tag}.sc"
    [created] = run(scratch, f"{tag}-build", [
        step("plugin.run", path=str(plugin), approval=approval,
             entry=entry, preview=False, params=params or {}),
    ], "--save", source)
    result = created["result"]
    assert result["preview"] is False and result["geometry_generated"] is True
    return source, result


def inspect_saved(scratch, source, tag):
    return run(scratch, f"{tag}-inspect", [
        step("component.list", compact=True, bodies=True),
        step("inspect.measure"),
        step("joint.list"),
        step("inspect.interference", budget_s=30),
    ], "--in", source)


def driven(scratch, source, tag, joint, value):
    return run(scratch, f"{tag}-drive-{value:g}", [
        step("joint.drive", joint=joint, value=value),
        step("joint.list"),
        step("component.list", compact=True, bodies=True),
        step("inspect.interference", budget_s=30),
    ], "--in", source)


def check_planetary(scratch, source):
    [tree, measured, listed, interference] = inspect_saved(scratch, source, "planetary")
    cs, bodies = require_bodies(tree, measured, PLANETS)
    joints = require_links(listed, [
        ("Sun shaft", "Carrier shaft", 0.25),
        ("Sun shaft", "Planet 1 shaft", -0.75),
        ("Sun shaft", "Planet 2 shaft", -0.75),
        ("Sun shaft", "Planet 3 shaft", -0.75),
    ])
    expected_joints = {"Ring fixed", "Sun shaft", "Carrier shaft",
                       "Planet 1 shaft", "Planet 2 shaft", "Planet 3 shaft"}
    assert set(joints) == expected_joints, sorted(joints)
    assert joints["Ring fixed"]["type"] == "rigid"
    assert joints["Ring fixed"]["a"] == 0 and joints["Ring fixed"]["b"] == occurrence(cs["Ring"])["id"]
    assert joints["Sun shaft"]["a"] == 0 and joints["Sun shaft"]["b"] == occurrence(cs["Sun"])["id"]
    assert joints["Carrier shaft"]["a"] == 0 and joints["Carrier shaft"]["b"] == occurrence(cs["Carrier"])["id"]
    for i in range(1, 4):
        joint = joints[f"Planet {i} shaft"]
        assert joint["type"] == "revolute"
        assert joint["a"] == occurrence(cs["Carrier"])["id"]
        assert joint["b"] == occurrence(cs[f"Planet {i}"])["id"]
    stats = [require_interference(interference, "planetary default")]

    [drive, driven_joints, driven_tree, moved_interference] = driven(
        scratch, source, "planetary", "Sun shaft", 24.0)
    assert not drive.get("stopped_by_contact") and not drive.get("stopped_by_budget"), drive
    close(drive["values"][0]["value"], 24.0)
    moved = {j["name"]: j for j in driven_joints["joints"]}
    close(joint_value(moved["Sun shaft"]), 24.0)
    close(joint_value(moved["Carrier shaft"]), 6.0)
    for i in range(1, 4):
        close(joint_value(moved[f"Planet {i} shaft"]), -18.0)
    moved_cs = components(driven_tree)
    p1 = occurrence(moved_cs["Planet 1"])["transform"]
    x, y, _ = translation(p1)
    close(x, 48.0 * math.cos(math.radians(6.0)), 2e-5)
    close(y, 48.0 * math.sin(math.radians(6.0)), 2e-5)
    expected_world = 180.0 - 180.0 / 24.0 - 12.0
    close(wrap_deg(angle_deg(p1) - expected_world), 0.0, 2e-5)
    stats.append(require_interference(moved_interference, "planetary sun +24°"))

    [drive2, driven_joints2, _, moved_interference2] = driven(
        scratch, source, "planetary", "Sun shaft", 48.0)
    assert not drive2.get("stopped_by_contact") and not drive2.get("stopped_by_budget"), drive2
    moved2 = {j["name"]: j for j in driven_joints2["joints"]}
    close(joint_value(moved2["Carrier shaft"]), 12.0)
    close(joint_value(moved2["Planet 1 shaft"]), -36.0)
    stats.append(require_interference(moved_interference2, "planetary sun +48°"))
    return {
        "volumes_mm3": {k: bodies[k]["volume_mm3"] for k in sorted(bodies)},
        "joint_count": len(joints), "link_count": len(listed["links"]),
        "sun_deg": 24.0, "carrier_deg": joint_value(moved["Carrier shaft"]),
        "planet_relative_deg": joint_value(moved["Planet 1 shaft"]),
        "planet1_center_mm": [x, y], "planet1_world_deg": angle_deg(p1),
        "interference": stats,
        "phase_sweep": phase_sweep(scratch, source, "planetary", "Sun shaft", "Carrier shaft", 0.25, 20.0),
    }


def check_cycloidal(scratch, source):
    [tree, measured, listed, interference] = inspect_saved(scratch, source, "cycloidal")
    cs, bodies = require_bodies(tree, measured, CYCLOID)
    joints = require_links(listed, [
        ("Eccentric shaft", "Disk spin", -12.0 / 11.0),
        ("Eccentric shaft", "Output shaft", -1.0 / 11.0),
    ])
    expected_joints = {"Stator fixed", "Eccentric shaft", "Disk spin", "Output shaft"}
    assert set(joints) == expected_joints, sorted(joints)
    assert joints["Stator fixed"]["type"] == "rigid"
    assert joints["Stator fixed"]["a"] == 0 and joints["Stator fixed"]["b"] == occurrence(cs["Stator"])["id"]
    assert joints["Eccentric shaft"]["a"] == 0 and joints["Eccentric shaft"]["b"] == occurrence(cs["Eccentric"])["id"]
    assert joints["Output shaft"]["a"] == 0 and joints["Output shaft"]["b"] == occurrence(cs["Output"])["id"]
    assert joints["Disk spin"]["type"] == "revolute"
    assert joints["Disk spin"]["a"] == occurrence(cs["Eccentric"])["id"]
    assert joints["Disk spin"]["b"] == occurrence(cs["Cycloid disk"])["id"]
    stats = [require_interference(interference, "cycloidal default")]

    [drive, driven_joints, driven_tree, moved_interference] = driven(
        scratch, source, "cycloidal", "Eccentric shaft", 90.0)
    assert not drive.get("stopped_by_contact") and not drive.get("stopped_by_budget"), drive
    close(drive["values"][0]["value"], 90.0)
    moved = {j["name"]: j for j in driven_joints["joints"]}
    close(joint_value(moved["Eccentric shaft"]), 90.0)
    close(joint_value(moved["Disk spin"]), -90.0 * 12.0 / 11.0)
    close(joint_value(moved["Output shaft"]), -90.0 / 11.0)
    moved_cs = components(driven_tree)
    disk = occurrence(moved_cs["Cycloid disk"])["transform"]
    out = occurrence(moved_cs["Output"])["transform"]
    x, y, _ = translation(disk)
    close(x, 0.0, 2e-5)
    close(y, 1.5, 2e-5)
    expected = -90.0 / 11.0
    close(wrap_deg(angle_deg(disk) - expected), 0.0, 2e-5)
    close(wrap_deg(angle_deg(out) - expected), 0.0, 2e-5)
    stats.append(require_interference(moved_interference, "cycloidal eccentric +90°"))

    [drive2, driven_joints2, _, moved_interference2] = driven(
        scratch, source, "cycloidal", "Eccentric shaft", 180.0)
    assert not drive2.get("stopped_by_contact") and not drive2.get("stopped_by_budget"), drive2
    moved2 = {j["name"]: j for j in driven_joints2["joints"]}
    close(joint_value(moved2["Output shaft"]), -180.0 / 11.0)
    close(joint_value(moved2["Disk spin"]), -180.0 * 12.0 / 11.0)
    stats.append(require_interference(moved_interference2, "cycloidal eccentric +180°"))
    return {
        "volumes_mm3": {k: bodies[k]["volume_mm3"] for k in sorted(bodies)},
        "joint_count": len(joints), "link_count": len(listed["links"]),
        "eccentric_deg": 90.0, "disk_center_mm": [x, y],
        "disk_relative_deg": joint_value(moved["Disk spin"]),
        "disk_world_deg": angle_deg(disk), "output_world_deg": angle_deg(out),
        "interference": stats,
        "phase_sweep": phase_sweep(scratch, source, "cycloidal", "Eccentric shaft", "Output shaft", -1.0 / 11.0, 30.0),
    }


def check_cycloidal_pins(scratch, source):
    [tree, measured, listed, interference] = inspect_saved(scratch, source, "cycloidal-pins")
    cs = components(tree)
    assert set(cs) == {"Stator", "Eccentric", "Cycloid disk", "Output"}, sorted(cs)
    pin_names = [f"Stator pin {i}" for i in range(1, 13)]
    assert cs["Stator"]["bodies"] == pin_names, cs["Stator"]["bodies"]
    bodies = {b["name"]: b for b in measured["bodies"]}
    assert set(bodies) == CYCLOID_PINS, sorted(bodies)
    for name in pin_names:
        close(bodies[name]["volume_mm3"], math.pi * 3**2 * 9, 0.01)
    for name in CYCLOID_PINS:
        assert bodies[name]["closed"] and bodies[name]["volume_mm3"] > 0, (name, bodies[name])
    joints = require_links(listed, [
        ("Eccentric shaft", "Disk spin", -12.0 / 11.0),
        ("Eccentric shaft", "Output shaft", -1.0 / 11.0),
    ])
    assert joints["Stator fixed"]["type"] == "rigid"
    assert joints["Stator fixed"]["b"] == occurrence(cs["Stator"])["id"]
    stats = [require_interference(interference, "cycloidal separate pins")]
    [drive, driven_joints, _, moved_interference] = driven(
        scratch, source, "cycloidal-pins", "Eccentric shaft", 90.0)
    assert not drive.get("stopped_by_contact") and not drive.get("stopped_by_budget"), drive
    moved = {j["name"]: j for j in driven_joints["joints"]}
    close(joint_value(moved["Disk spin"]), -90.0 * 12.0 / 11.0)
    close(joint_value(moved["Output shaft"]), -90.0 / 11.0)
    stats.append(require_interference(moved_interference, "cycloidal pins eccentric +90°"))
    return {
        "pin_count": len(pin_names),
        "pin_volume_mm3": bodies["Stator pin 1"]["volume_mm3"],
        "body_count": len(bodies),
        "interference": stats,
    }


def check_housing_geometry(scratch, source):
    [faces] = run(scratch, "cycloidal-housing-faces", [
        step("model.faces", body="Stator"),
    ], "--in", source)
    cylinders = [f for f in faces["faces"] if f["surface_type"] == "cylinder"]
    outer = [f for f in cylinders if math.isclose(f["cylinder"]["radius"], 41.0, abs_tol=1e-8)]
    assert len(outer) == 1, outer
    origin = outer[0]["cylinder"]["origin"]
    close(math.hypot(origin[0], origin[1]), 0.0, 1e-7)
    working = [f for f in cylinders if math.isclose(f["cylinder"]["radius"], 3.0, abs_tol=1e-8)]
    centers = {(round(f["cylinder"]["origin"][0], 5), round(f["cylinder"]["origin"][1], 5))
               for f in working}
    expected = {(round(35.0 * math.cos(math.tau * i / 12), 5),
                 round(35.0 * math.sin(math.tau * i / 12), 5)) for i in range(12)}
    # Seam faces may split a cylindrical lobe, but their axis origins must be these 12 centers.
    assert centers == expected, (sorted(centers), sorted(expected))
    # Independent default values: blend radius f, concentric pocket radius 38.
    blend_f = 2.7721518987341773
    pocket = 38.0
    blends = [f for f in cylinders if math.isclose(f["cylinder"]["radius"], blend_f, abs_tol=1e-6)]
    blend_centers = {(round(f["cylinder"]["origin"][0], 5), round(f["cylinder"]["origin"][1], 5))
                     for f in blends}
    assert len(blend_centers) == 24, (len(blend_centers), sorted(blend_centers))
    center_radius = pocket - blend_f
    for x, y in blend_centers:
        close(math.hypot(x, y), center_radius, 1e-4)
    pockets = [f for f in cylinders if math.isclose(f["cylinder"]["radius"], pocket, abs_tol=1e-8)]
    assert pockets, "no concentric pocket cylinder"
    for f in pockets:
        close(math.hypot(f["cylinder"]["origin"][0], f["cylinder"]["origin"][1]), 0.0, 1e-7)
    surface_types = {f["surface_type"] for f in faces["faces"]}
    assert surface_types <= {"cylinder", "plane"}, surface_types
    return {"outer_radius_mm": outer[0]["cylinder"]["radius"],
            "working_cylinders": len(centers), "working_cylinder_faces": len(working),
            "blend_cylinders": len(blend_centers), "blend_radius_mm": blend_f,
            "pocket_radius_mm": pocket, "pocket_faces": len(pockets)}


def check(archive, artifact_dir=None):
    artifact_dir = Path(artifact_dir) if artifact_dir else None
    if artifact_dir is not None:
        artifact_dir.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="gearlab-epicyclic-") as temp:
        scratch = Path(temp)
        folder = artifact_dir or scratch
        plugin, approval = install(archive, scratch)
        version = cli("plugin", "check", archive, "--json")["version"]
        previews = {}
        for entry in ("planetary-draft", "cycloidal-draft"):
            [created] = run(scratch, f"{entry}-preview", [
                step("plugin.run", path=str(plugin), approval=approval,
                     entry=entry, preview=True, params={}),
            ])
            result = created["result"]
            assert result["preview"] is True and result["geometry_generated"] is False
            assert result["preview_geometry"] and result["preview_kind"] == "exact_brep"
            assert result["type"] == entry.replace("-draft", "_draft")
            assert result["status"] == "geometry_draft_not_rated"
            previews[entry] = {
                "output_per_input": result["output_per_input"],
                "reduction": result["reduction"],
                "profile_segments": result.get("ring_profile_segments", result.get("profile_segments")),
            }

        planetary_source, planetary_report = build(scratch, plugin, approval, "planetary-draft", "planetary")
        cycloidal_source, cycloidal_report = build(
            scratch, plugin, approval, "cycloidal-draft", "cycloidal",
            {"stator_style": "housing"})
        pins_source, pins_report = build(scratch, plugin, approval, "cycloidal-draft", "cycloidal-pins")
        planetary = check_planetary(scratch, planetary_source)
        cycloidal = check_cycloidal(scratch, cycloidal_source)
        housing_geometry = check_housing_geometry(scratch, cycloidal_source)
        pins_geometry = check_cycloidal_pins(scratch, pins_source)
        assert cycloidal_report["input"]["stator_style"] == "housing"
        close(cycloidal_report["stator_outer_radius_mm"], 41.0)
        close(cycloidal["volumes_mm3"]["Stator"], 10627.858739053594, 0.01)
        close(cycloidal_report["stator_transition_start_radius_mm"], 35.0)
        close(cycloidal_report["stator_blend_radius_mm"], 2.7721518987341773)
        close(cycloidal_report["stator_inner_radius_mm"], 38.0)
        assert pins_report["input"]["stator_style"] == "pins"
        assert "stator_inner_radius_mm" not in pins_report

        protocol = {
            "archive": str(archive), "previews": previews,
            "planetary": {"report": planetary_report, "verification": planetary,
                          "model": None, "preview_png": None},
            "cycloidal": {"report": cycloidal_report, "verification": cycloidal,
                          "housing_geometry": housing_geometry,
                          "model": None, "preview_png": None},
            "cycloidal_pins": {"report": pins_report, "verification": pins_geometry,
                               "model": None, "preview_png": None},
        }
        report_path = None
        if artifact_dir is not None:
            planet_sc = unique_path(folder, f"configurator-planetary-{version}.sc")
            cycloid_sc = unique_path(folder, f"configurator-cycloidal-housing-{version}.sc")
            pins_sc = unique_path(folder, f"configurator-cycloidal-pins-{version}.sc")
            planet_png = unique_path(folder, f"configurator-planetary-{version}.png")
            cycloid_png = unique_path(folder, f"configurator-cycloidal-housing-top-{version}.png")
            pins_png = unique_path(folder, f"configurator-cycloidal-pins-top-{version}.png")
            report_path = unique_path(folder, f"configurator-epicyclic-{version}.json")
            snapshot(planetary_source, planet_png, "iso")
            snapshot(cycloidal_source, cycloid_png, "top")
            snapshot(pins_source, pins_png, "top")
            shutil.copyfile(planetary_source, planet_sc)
            shutil.copyfile(cycloidal_source, cycloid_sc)
            shutil.copyfile(pins_source, pins_sc)
            protocol["planetary"]["model"] = str(planet_sc)
            protocol["planetary"]["preview_png"] = str(planet_png)
            protocol["cycloidal"]["model"] = str(cycloid_sc)
            protocol["cycloidal"]["preview_png"] = str(cycloid_png)
            protocol["cycloidal_pins"]["model"] = str(pins_sc)
            protocol["cycloidal_pins"]["preview_png"] = str(pins_png)
            report_path.write_text(json.dumps(protocol, ensure_ascii=False, indent=2) + "\n")
        return protocol, report_path


def main():
    if len(sys.argv) not in (2, 3):
        raise SystemExit("usage: check_epicyclic.py ARCHIVE.zip [ARTIFACT_DIR]")
    archive = Path(sys.argv[1]).resolve()
    protocol, report_path = check(archive, Path(sys.argv[2]).resolve() if len(sys.argv) == 3 else None)
    if report_path is not None:
        print(json.dumps({
            "report": str(report_path),
            "planetary_model": protocol["planetary"]["model"],
            "cycloidal_model": protocol["cycloidal"]["model"],
            "cycloidal_pins_model": protocol["cycloidal_pins"]["model"],
        }, ensure_ascii=False, indent=2))
    print("SolidCraft epicyclic regression passed")


if __name__ == "__main__":
    main()
