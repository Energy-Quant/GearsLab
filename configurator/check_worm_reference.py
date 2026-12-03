"""Independent numeric fixtures and invalid-input parity for GearLab's right-angle ZA."""
import argparse
import json
import math
import re
import subprocess
import tempfile
from pathlib import Path

from check_epicyclic import install
from check_host import cli


def check(archive, scratch):
    package, approval = install(archive, scratch)

    def args(entry, params, preview=False):
        return ("--plugins-dir", str(scratch), "--keep-plugin-approvals", "exec", "plugin.run",
                json.dumps({"path": str(package), "approval": approval, "entry": entry,
                            "params": params, "preview": preview}))

    def close(x, y):
        assert math.isclose(x, y, rel_tol=0, abs_tol=1e-7), (x, y)

    rows = []
    # Same physical inputs, different specified height proportions. The KHK example
    # gives alpha_n=20 deg; don't use its angle as an axial-angle reference.
    for system, roots in (("gost", [36.8, 82.8]), ("khk", [36.5, 82.5])):
        p = {"worm_depth_system": system, "axial_pressure_angle_deg": 20}
        r = cli(*args("worm-reference", p))["result"]
        for a, b in zip(r["root_diameters_mm"], roots, strict=True):
            close(a, b)
        for key, expected in (("ratio", 15), ("center_mm", 67), ("diameter_factor", 44 / 3),
                              ("lead_angle_deg", 7.7651660184), ("axial_pitch_mm", 9.4247779608),
                              ("lead_mm", 18.8495559215), ("normal_module_mm", 2.9724905041),
                              ("normal_pressure_angle_deg", 19.8309612185),
                              ("worm_tip_diameter_mm", 50), ("wheel_throat_diameter_mm", 96)):
            close(r[key], expected)
        rows.append({"system": system, "root_diameters_mm": r["root_diameters_mm"]})

    # High lead angle exercises a different worm clearance, not a new wheel clearance.
    r = cli(*args("worm-reference", {"worm_depth_system": "gost", "starts": 4,
                                    "worm_reference_diameter_mm": 15}))["result"]
    close(r["root_diameters_mm"][0], 15 - 6 * (1 + 0.2 * 15 / math.hypot(15, 12)))
    close(r["root_diameters_mm"][1], 82.8)
    for angle, limit, status in ((15, 0.1961524227, "outside_calculated_limits"),
                                 (20, -0.4037333413, "within_calculated_limits")):
        r = cli(*args("worm-reference", {"axial_pressure_angle_deg": angle,
                                        "wheel_teeth": 24}))["result"]
        shift = r["standards"]["profile_shift"]
        close(shift["minimum_no_undercut"], limit)
        assert shift["status"] == status, shift
        rows.append({"angle_deg": angle, "x_min": shift["minimum_no_undercut"], "status": status})
    # A reference calculation remains available outside the wheel-builder's 72-tooth limit.
    r = cli(*args("worm-reference", {"wheel_teeth": 120}))["result"]
    close(r["center_mm"], 202)
    assert not r["geometry_generated"]

    p = {"worm_length_mm": 5}
    errors = []
    for scratch_mode in (True, False):
        result = subprocess.run(["solidcraft-cli", *args("worm-family", p, scratch_mode)],
                                capture_output=True, text=True, check=False)
        assert result.returncode != 0, (scratch_mode, result.stdout)
        assert re.search(r"длин|нарезк", result.stderr, re.IGNORECASE), result.stderr
        errors.append(result.stderr.strip())
    assert errors[0] == errors[1], errors
    return {"archive": archive.name, "fixtures": rows, "short_pair_error": errors[0]}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="gearlab-za-") as tmp:
        print(json.dumps(check(args.archive.resolve(), Path(tmp)), indent=2, ensure_ascii=False))
