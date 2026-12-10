"""Repeatable small host regression: tooth module catalog and profiles on the real SolidCraft host."""
import hashlib
import json
import math
import sys
import tempfile
from pathlib import Path

from check_host import cli
from check_epicyclic import install


def close(a, b, tol=1e-9):
    assert math.isfinite(a) and abs(a - b) <= tol, (a, b)


def check(archive, scratch):
    plugin, approval = install(archive, scratch)

    def run(entry, params, reject=False):
        import subprocess
        payload = json.dumps({"path": str(plugin), "approval": approval,
                              "entry": entry, "preview": True, "params": params})
        proc = subprocess.run(["solidcraft-cli", "--plugins-dir", str(scratch),
                               "--keep-plugin-approvals", "exec", "plugin.run", payload],
                              capture_output=True, text=True)
        if reject:
            assert proc.returncode != 0, (entry, params, proc.stdout[:300])
            return None
        assert proc.returncode == 0, (entry, params, proc.stderr[:400])
        return json.loads(proc.stdout)["result"]

    results = {}

    # Legacy payloads: gost/din row I keep standard_module, both entries.
    for entry in ("spur", "rack-pinion"):
        for series, module in (("gost", 8.0), ("din", 5.0)):
            r = run(entry, {"series": series, "standard_module": str(int(module))})
            close(r["module_mm"], module)
            assert r["module_source"] == series
            pinion = r["pinion"]
            close(pinion["pitch_diameter_mm"], module * pinion["teeth"])
            results[f"{entry}:{series}_standard{int(module)}"] = {
                "module_mm": r["module_mm"], "pitch_diameter_mm": pinion["pitch_diameter_mm"],
                "teeth": pinion["teeth"]}

    # Small-module options below 1 mm.
    for series, field, value in (("gost1_small", "gost_module", "0.8"),
                                 ("din1_small", "din_module", "0.7")):
        for entry in ("spur", "rack-pinion"):
            r = run(entry, {"series": series, field: value})
            close(r["module_mm"], float(value))
            assert r["module_source"] == series
            results[f"{entry}:{series}_{value}"] = r["module_mm"]

    # Foreign values are rejected by the active row.
    run("spur", {"series": "gost1_small", "gost_module": "0.7"}, reject=True)
    run("spur", {"series": "iso", "standard_module": "0.5"}, reject=True)
    run("rack-pinion", {"series": "din", "standard_module": "18"}, reject=True)
    run("spur", {"series": "custom", "custom_module_mm": 20.01}, reject=True)
    results["foreign_values_rejected"] = True

    # Project profiles still reach geometry on both entries.
    r = run("spur", {"profile": "project25full"})
    close(r["pressure_angle_deg"], 25.0)
    assert r["profile"] == "project25full"
    r = run("rack-pinion", {"series": "gost1_small", "gost_module": "0.5",
                            "profile": "project20stub", "pinion_teeth": 20, "rack_teeth": 24})
    close(r["module_mm"], 0.5)
    close(r["addendum_coeff"], 0.8)
    assert r["profile"] == "project20stub"
    results["project_profiles"] = True

    return {"status": "ok", "zip_sha256": hashlib.sha256(archive.read_bytes()).hexdigest(),
            "results": results}


if __name__ == "__main__":
    import os
    archive = Path(sys.argv[1]).resolve(strict=True)
    with tempfile.TemporaryDirectory(prefix="gearlab-teeth-") as tmp:
        scratch = Path(tmp)
        os.environ.update(HOME=tmp, XDG_RUNTIME_DIR=tmp, SOLIDCRAFT_SETTINGS_DIR=str(scratch / "settings"))
        for key in ("DATA", "STATE", "CACHE", "CONFIG"):
            os.environ[f"XDG_{key}_HOME"] = str(scratch / key.lower())
        print(json.dumps(check(archive, scratch), ensure_ascii=False, indent=2))
