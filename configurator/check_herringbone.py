"""Verify gapless herringbone geometry and axis-derived center actions headlessly."""

import hashlib
import json
import math
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time
import zipfile

from check_host import cli, close, has_reason, isolated_env
from check_mate import run, step


def plugin_step(scratch, package, entry, params, preview=None):
    payload = {
        "path": str(scratch / package["id"]),
        "approval": package["approval"],
        "entry": entry,
        "params": params,
    }
    if preview is not None:
        payload["preview"] = preview
    return step("plugin.run", **payload)


def snapshot(source, artifact_dir, version):
    design = artifact_dir / f"configurator-herringbone-{version}.sc"
    image = artifact_dir / f"configurator-herringbone-{version}.png"
    shutil.copyfile(source, design)
    started = time.monotonic()
    proc = subprocess.run([
        "solidcraft-cli", "snapshot", "--in", str(design), "--out", str(image),
        "--width", "1200", "--height", "900", "--view", "iso", "--no-grid", "--no-axes",
    ], capture_output=True, text=True)
    result = {
        "design": str(design),
        "design_bytes": design.stat().st_size,
        "snapshot_exit": proc.returncode,
        "snapshot_s": time.monotonic() - started,
    }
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

    herringbone = {
        "transmission_type": "herringbone",
        "with_load": True,
        "torque_nm": 30,
        "material_pinion": "steel45_n",
    }
    started = time.monotonic()
    preview_reply = cli("--plugins-dir", scratch, "--keep-plugin-approvals", "exec", "plugin.run",
                        json.dumps({"path": str(scratch / package["id"]), "approval": approval,
                                    "entry": "spur", "preview": True, "params": herringbone}))
    preview_s = time.monotonic() - started
    preview = preview_reply["result"]
    assert preview["preview"] is True and preview["preview_geometry"] is True
    assert preview["preview_kind"] == "exact_brep"
    assert preview["type"] == "external_herringbone_pair"
    close(preview["center_mm"], 76.62079961826566)
    assert preview["helix"]["center_gap_mm"] == 0
    close(preview["helix"]["total_contact_ratio_per_mesh"], 1.8086183700121126)
    assert preview["strength"]["status"] == "outside_scope"
    assert preview["helix"]["axial_force_abs_n"] is None
    assert preview["nominal_load"]["normal_n"] is None

    source = scratch / "Herringbone.sc"
    started = time.monotonic()
    [built] = run(scratch, "herringbone-build", [
        plugin_step(scratch, package, "spur", herringbone, preview=False),
    ], "--save", source)
    build_s = time.monotonic() - started
    built = built["result"]
    assert built["preview"] is False and "preview_geometry" not in built
    expected = dict(preview)
    expected.pop("preview")
    expected.pop("preview_geometry")
    assert expected.pop("geometry_generated") is False
    expected.pop("preview_kind")
    actual = dict(built)
    actual.pop("preview")
    assert actual == expected

    started = time.monotonic()
    [tree, measured, document] = run(scratch, "herringbone-inspect", [
        step("component.list", compact=True, bodies=True),
        step("inspect.measure"),
        step("document.inspect", bodies="names", timeline="summary"),
    ], "--in", source)
    inspect_s = time.monotonic() - started
    components = {c["name"]: c for c in tree["components"] if c["id"] != 0}
    assert set(components) == {"Pinion", "Wheel"}, tree
    assert all(c["bodies"] == [name] and c["sketches"] == 4
               for name, c in components.items()), components
    bodies = {b["name"]: b for b in measured["bodies"]}
    assert set(bodies) == {"Pinion", "Wheel"}, measured
    for name, body in bodies.items():
        assert body["closed"] and math.isfinite(body["volume_mm3"]) and body["volume_mm3"] > 0
        close(body["bbox"]["min"][2], 0.0)
        close(body["bbox"]["max"][2], 10.0)
    wheel, = components["Wheel"]["occurrences"]
    close(wheel["transform"][3][0], preview["center_mm"])
    timeline_types = [item.get("type", "") for item in document["timeline"]]
    assert timeline_types.count("SweepFeature") == 4, timeline_types
    assert timeline_types.count("StitchFeature") == 2, timeline_types
    assert "CylinderFeature" not in timeline_types, timeline_types

    def measure_action(entry):
        return plugin_step(scratch, package, entry, {})

    axis_steps = [
        step("solid.cylinder", radius=5, height=10, body_name="S1"),
        step("solid.cylinder", radius=5, height=8, base=[72, 0, 3], body_name="S2"),
        step("construct.axis.through_cylinder", face={"face": [77, 0, 7]}, name="Shaft"),
        step("select.set", items=[{"type": "axis", "name": "Z"}, {"type": "axis", "name": "Shaft"}]),
        step("document.inspect", bodies="names", timeline="summary"),
        measure_action("measure-axes"),
        step("document.inspect", bodies="names", timeline="summary"),
        step("select.set", items=[{"type": "face", "body": "S1", "point": [5, 0, 7]},
                                  {"type": "edge", "body": "S2", "point": [77, 0, 11]}]),
        measure_action("measure-axes"),
        step("select.set", items=[{"type": "axis", "name": "X"}, {"type": "axis", "name": "Z"}]),
        measure_action("measure-axes"),
        step("select.set", items=[{"type": "axis", "name": "Z"}, {"type": "axis", "name": "Shaft"}]),
        measure_action("configure-from-axes"),
    ]
    script = scratch / "axis-proof.json"
    script.write_text(json.dumps(axis_steps), encoding="utf-8")
    started = time.monotonic()
    proc = subprocess.run([
        "solidcraft-cli", "--plugins-dir", scratch, "--keep-plugin-approvals",
        "run", script, "--results", "--allow-errors",
    ], capture_output=True, text=True)
    axes_s = time.monotonic() - started
    assert proc.returncode != 0, (proc.returncode, proc.stdout, proc.stderr)
    axis_run = json.loads(proc.stdout)
    results = axis_run["results"]
    assert len(results) == 12, axis_run
    before, first, after = results[4], results[5]["result"], results[6]
    assert first["ok"] is True
    close(first["center_mm"], 72.0)
    assert before["bodies"] == after["bodies"] and before["timeline"] == after["timeline"]
    assert before.get("revision") == after.get("revision")
    mixed = results[8]["result"]
    assert mixed["ok"] is True
    close(mixed["center_mm"], 72.0)
    negative = results[10]["result"]
    assert negative["ok"] is False
    assert has_reason(negative["reason"], ("not parallel", "не параллельны")), negative
    refusal = axis_run["error"]["error"]
    assert "interactive_required" in refusal and "app form" in refusal, refusal

    return {
        "package": archive.name,
        "sha256": sha,
        "approval": approval,
        "ribbon_groups": json.loads(zipfile.ZipFile(archive).read("plugin.json"))["runtime"]["ribbon_groups"],
        "timings": {
            "preview_s": preview_s,
            "build_s": build_s,
            "reopen_inspect_s": inspect_s,
            "axis_proof_s": axes_s,
        },
        "herringbone": {
            "preview": preview,
            "build": built,
            "components": components,
            "measure": bodies,
            "timeline_types": timeline_types,
        },
        "axes": {
            "axis_pair": first,
            "mixed_face_edge": mixed,
            "negative": negative,
            "measurement_left_document_stable": True,
            "forms_refusal": refusal,
        },
        "artifacts": snapshot(source, archive.parent, package["version"]),
    }


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="gearlab-herringbone-") as tmp:
        scratch = Path(tmp)
        os.environ.update(isolated_env(scratch))
        result = check(Path(sys.argv[1]).resolve(), scratch)
        print(json.dumps(result, ensure_ascii=False, indent=2))
