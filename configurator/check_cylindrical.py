"""Verify helical and gapped double-helical drafts on the headless SolidCraft host."""

import hashlib
import json
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

from check_host import cli, close
from check_mate import run, step


def plugin_run(scratch, package, params, preview):
    started = time.monotonic()
    result = cli(
        "--plugins-dir", scratch, "--keep-plugin-approvals", "exec", "plugin.run",
        json.dumps({
            "path": str(scratch / package["id"]), "approval": package["approval"],
            "entry": "spur", "preview": preview, "params": params,
        }),
    )
    return result["result"], time.monotonic() - started


def assert_common_report(report, family):
    close(report["center_mm"], 76.62079961826566)
    close(report["contact_ratio"], 1.536447387775719)
    helix = report["helix"]
    close(helix["module_t_mm"], 2.128355544951824)
    close(helix["pressure_angle_t_deg"], 21.17283218516298)
    assert report["type"] == family
    assert report["strength"]["status"] == "outside_scope"
    assert report["strength"]["bending_method"] is None
    assert report["strength"]["contact_method"] is None
    assert report["strength"]["sources"] is None
    assert all(x is None for x in report["strength"]["checks"].values())
    assert report["strength"]["static_screen"]["method"] is None
    assert report["strength"]["static_screen"]["static_contact_supported"] is None
    assert not report["rated"]
    return helix


def check_family(archive, scratch, package, name, params):
    timings = {}
    first, seconds = plugin_run(scratch, package, params, True)
    timings["preview_default_s"] = seconds
    second, seconds = plugin_run(scratch, package, {**params, "show_3d_preview": True}, True)
    timings["preview_3d_s"] = seconds
    assert first["preview"] is True and first["preview_geometry"] is True
    assert first == second and first["preview_kind"] == "exact_brep"

    source = scratch / f"{name}.sc"
    started = time.monotonic()
    [created] = run(scratch, f"build-{name}", [
        step("plugin.run", path=str(scratch / package["id"]), approval=package["approval"],
             entry="spur", params=params),
    ], "--save", source)
    timings["commit_s"] = time.monotonic() - started
    built = created["result"]
    expected = dict(second)
    expected.pop("preview_kind")
    expected.pop("preview_geometry")
    assert expected.pop("geometry_generated") is False
    actual = dict(built)
    assert expected.pop("preview") is True
    assert actual.pop("preview") is False
    assert actual == expected

    started = time.monotonic()
    [tree, measured, document] = run(scratch, f"inspect-{name}", [
        step("component.list", compact=True, bodies=True),
        step("inspect.measure"),
        step("document.inspect", **{"bodies": "names", "timeline": "summary"}),
    ], "--in", source)
    timings["reopen_inspect_s"] = time.monotonic() - started

    components = {c["name"]: c for c in tree["components"] if c["id"] != 0}
    assert set(components) == {"Pinion", "Wheel"}, tree
    assert all(c["bodies"] == [part] and c["features"] >= 1 and c["sketches"] >= 2
               for part, c in components.items()), tree
    pinion, = components["Pinion"]["occurrences"]
    wheel, = components["Wheel"]["occurrences"]
    assert not pinion.get("grounded", False) and not wheel.get("grounded", False)
    close(wheel["transform"][3][0], 76.62079961826566)

    bodies = {b["name"]: b for b in measured["bodies"]}
    assert set(bodies) == {"Pinion", "Wheel"}, measured
    for body in bodies.values():
        assert body["closed"] and body["volume_mm3"] > 0
        close(body["bbox"]["min"][2], 0.0)
        close(body["bbox"]["max"][2], 10.0)

    timeline = document.get("timeline", [])
    types = [item.get("type", "") for item in timeline]
    assert any("Sweep" in kind for kind in types), timeline
    if name == "double_helical":
        assert any("Cylinder" in kind for kind in types), timeline

    report = built
    family = "external_helical_pair" if name == "helical" else "external_double_helical_pair"
    helix = assert_common_report(report, family)
    close(built["nominal_load"]["radial_n"], 454.962792832753)
    if name == "helical":
        close(built["nominal_load"]["normal_n"], 1330.22221559489)
        close(helix["overlap_per_mesh"], 0.5443419644727869)
        close(helix["axial_force_abs_n"], 427.525179157086)
        close(helix["sections"][0][0]["turn_deg"], 8.165129467091806)
        close(helix["sections"][1][0]["turn_deg"], -4.082564733545903)
    else:
        assert built["nominal_load"]["normal_n"] is None
        close(helix["overlap_per_mesh"], 0.21773678578911476)
        assert helix["axial_force_abs_n"] is None
        sections = helix["sections"][0]
        assert [x["start_mm"] for x in sections] == [0, 6]
        assert [x["length_mm"] for x in sections] == [4, 4]
        assert sections[0]["turn_deg"] < 0 < sections[1]["turn_deg"]

    return {
        "report": report,
        "source": str(source),
        "timings": timings,
        "components": {
            part: {"bodies": c["bodies"], "features": c["features"], "sketches": c["sketches"]}
            for part, c in components.items()
        },
        "measure": {
            part: {"closed": b["closed"], "volume_mm3": b["volume_mm3"], "bbox": b["bbox"]}
            for part, b in bodies.items()
        },
        "timeline_types": types,
    }


def snapshot_double(source, artifact_dir, version):
    design = artifact_dir / f"configurator-double-helical-{version}.sc"
    image = artifact_dir / f"configurator-double-helical-{version}.png"
    shutil.copyfile(source, design)
    started = time.monotonic()
    proc = subprocess.run([
        "solidcraft-cli", "snapshot", "--in", str(design), "--out", str(image),
        "--width", "1200", "--height", "900", "--view", "iso", "--no-grid", "--no-axes",
    ], capture_output=True, text=True)
    elapsed = time.monotonic() - started
    result = {"design": str(design), "design_bytes": design.stat().st_size,
              "snapshot_exit": proc.returncode, "snapshot_s": elapsed}
    if proc.returncode == 0 and image.exists():
        result["image"] = str(image)
        result["image_bytes"] = image.stat().st_size
        result["combined_bytes"] = design.stat().st_size + image.stat().st_size
    else:
        result["snapshot_error"] = (proc.stderr or proc.stdout).strip()[:1000]
    return result


def check(archive, scratch):
    package = cli("plugin", "check", archive, "--json")
    assert package["ok"] and not package["problems"], package
    approval = package["approval"]
    sha = hashlib.sha256(archive.read_bytes()).hexdigest()
    cli("--plugins-dir", scratch, "--keep-plugin-approvals", "exec", "plugin.install",
        json.dumps({"path": str(archive), "approval": approval, "archive": sha}))

    base = {"with_load": True, "torque_nm": 30, "material_pinion": "steel45_n"}
    helical = check_family(archive, scratch, package, "helical",
                           {**base, "transmission_type": "helical"})
    double = check_family(archive, scratch, package, "double_helical",
                          {**base, "transmission_type": "double_helical", "pinion_hand": "left"})

    stainless, stainless_s = plugin_run(scratch, package, {
        "with_load": True, "torque_nm": 5, "material_pinion": "ss40kh13",
    }, True)
    strength = stainless["strength"]
    material = strength["static_screen"]["materials"]["pinion"]
    close(material["elastic_gpa"], 214.0)
    assert material["yield_mpa"] is None
    assert strength["checks"]["pitch_contact"]["stress_mpa"] > 0
    assert strength["static_screen"]["torque_at_yield_nm"] is None
    assert strength["static_screen"]["torque_with_reserve_nm"] is None
    assert strength["static_screen"]["actual_reserve"] is None
    assert strength["static_screen"]["static_contact_supported"] is False

    return {
        "package": archive.name, "sha256": sha,
        "helical": helical, "double_helical": double,
        "stainless_40kh13": {
            "preview_s": stainless_s,
            "material": material,
            "pitch_contact": strength["checks"]["pitch_contact"],
            "static_contact_supported": strength["static_screen"]["static_contact_supported"],
        },
        "artifacts": snapshot_double(Path(double["source"]), archive.parent, package["version"]),
    }


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="gearlab-cylindrical-") as tmp:
        result = check(Path(sys.argv[1]).resolve(), Path(tmp))
        print(json.dumps(result, ensure_ascii=False, indent=2))
