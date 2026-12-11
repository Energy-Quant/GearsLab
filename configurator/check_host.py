"""Verify a released configurator ZIP on the real headless SolidCraft host."""

import hashlib
import json
import math
import os
from pathlib import Path
import subprocess
import sys
import tempfile


def isolated_env(scratch):
    return {
        **os.environ,
        "HOME": str(scratch),
        "XDG_RUNTIME_DIR": str(scratch),
        "SOLIDCRAFT_SETTINGS_DIR": str(scratch / "settings"),
        "SOLIDCRAFT_CONTROL_DIR": str(scratch / "control"),
        **{f"XDG_{key}_HOME": str(scratch / key.lower())
           for key in ("DATA", "CACHE", "CONFIG", "STATE")},
    }


def has_reason(message, expected):
    reasons = (expected,) if isinstance(expected, str) else expected
    return any(reason in message for reason in reasons)


def cli(*args, reject=None):
    proc = subprocess.run(["solidcraft-cli", *map(str, args)], capture_output=True, text=True)
    if reject:
        assert proc.returncode != 0 and has_reason(proc.stderr, reject), (args, proc.stderr)
        return {"exit_code": proc.returncode, "error": proc.stderr.strip()}
    assert proc.returncode == 0, (args, proc.stderr)
    return json.loads(proc.stdout)


def close(actual, expected):
    assert math.isclose(actual, expected, rel_tol=0.0, abs_tol=1e-9), (actual, expected)


def check(archive, scratch):
    package = cli("plugin", "check", archive, "--json")
    assert package["ok"] and not package["problems"], package
    sha = hashlib.sha256(archive.read_bytes()).hexdigest()

    def host(cmd, params, reject=None):
        return cli("--plugins-dir", scratch, "--keep-plugin-approvals", "exec",
                   cmd, json.dumps(params), reject=reject)

    host("plugin.install", {"path": str(archive), "approval": package["approval"],
                            "archive": sha})

    def run(params, preview=True, reject=None):
        result = host("plugin.run", {"path": str(scratch / package["id"]),
                                     "approval": package["approval"], "entry": "spur",
                                     "preview": preview, "params": params}, reject)
        if reject:
            return result
        data = result["result"]
        assert data["preview"] is preview and data["rated"] is False, data
        assert data["status"] == "geometry_draft_not_rated", data
        return data

    default = run({})
    legacy = run({"show_3d_preview": False})
    assert legacy["preview_geometry"] is True and legacy["preview_kind"] == "exact_brep" and legacy == default
    fixed = {"layout": "center", "center_mm": 72, "target_ratio": 2, "ratio_tolerance_pct": 0}
    reduced = run({**fixed, "standard_module": "1.5"})
    close(default["center_mm"], 72)
    width = default["standards"]["face_width"]
    assert width["status"] == "reference_only"
    close(width["coefficient"], 10 / 72)
    close(width["nearest_series_coefficient"], 0.125)
    close(default["contact_ratio"], 1.6747051481919764)
    close(reduced["center_mm"], 72)
    close(reduced["contact_ratio"], 1.7311146354533185)
    assert (reduced["pinion"]["teeth"], reduced["wheel"]["teeth"]) == (32, 64)
    assert default["nominal_load"] is None

    alternate = run({"series": "custom", "custom_module_mm": 2.1, "profile": "custom",
                     "pressure_angle_deg": 25, "addendum_coeff": 0.9, "clearance_coeff": 0.3,
                     "backlash_mm": 0.1, "width_mm": 12, "with_load": True, "torque_nm": 30},
                    preview=False)
    close(alternate["module_mm"], 2.1)
    close(alternate["pressure_angle_deg"], 25)
    close(alternate["center_mm"], 75.6)
    close(alternate["pinion"]["tip_diameter_mm"], 54.18)
    close(alternate["nominal_load"]["tangential_n"], 1190.4761904761904)
    close(alternate["nominal_load"]["radial_n"], 555.128164470236)

    assert default["strength"]["status"] == "missing_torque"
    assert alternate["strength"]["status"] == "outside_scope"
    assert all(v is None for v in alternate["strength"]["checks"].values())
    load = {"with_load": True, "torque_nm": 20}
    material = {"pinion_e_gpa": 210, "wheel_e_gpa": 100,
                "pinion_poisson": 0.3, "wheel_poisson": 0.25}
    limits = {"pinion_bending_limit_mpa": 120, "wheel_bending_limit_mpa": 150,
              "pair_contact_limit_mpa": 650}
    full = {**load, **material, **limits}
    missing = run(load)["strength"]
    assert missing["status"] == "missing_elastic_data"
    assert missing["checks"]["pitch_contact"] is None
    assert missing["nominal_torque_at_first_limit_nm"] is None
    no_limits = run({**load, **material})["strength"]
    assert no_limits["status"] == "missing_limits"
    assert no_limits["governing_check"] is None
    exceeded = run(full)["strength"]
    assert exceeded["status"] == "limit_exceeded"
    assert exceeded["bending_method"] == "lewis_shigley8_nominal_v1"
    assert exceeded["contact_method"] == "hertz_pitch_point_nominal_v1"
    assert exceeded["governing_check"] == "pinion_bending"
    close(exceeded["nominal_torque_at_first_limit_nm"], 19.4112)
    for key, stress, torque in [("pinion_bending", 123.63996043521266, 19.4112),
                                ("wheel_bending", 102.7357050604673, 29.20114285714286),
                                ("pitch_contact", 613.4276823515461, 22.455874251763177)]:
        close(exceeded["checks"][key]["stress_mpa"], stress)
        close(exceeded["checks"][key]["nominal_torque_at_limit_nm"], torque)
    assert run(full, preview=False)["strength"] == exceeded
    within = run({**full, "torque_nm": 10})["strength"]
    assert within["status"] == "within_supplied_limits"
    close(within["nominal_torque_at_first_limit_nm"], 19.4112)
    reduced_stress = run({**fixed, **full, "standard_module": "1.5"})["strength"]
    close(reduced_stress["checks"]["pinion_bending"]["stress_mpa"], 152.20700152207004)
    close(reduced_stress["checks"]["pitch_contact"]["stress_mpa"], 613.4276823515461)
    disabled = run({**full, "with_load": False})["strength"]
    assert disabled["status"] == "missing_torque"
    assert disabled["inputs"]["elastic_gpa"] == [None, None]
    run({**full, "wheel_poisson": 0.5}, reject="must be at most 0.499")
    strength_scenarios = {"missing_elastic_data": missing, "missing_limits": no_limits,
                          "exceeded": exceeded, "within_supplied_limits": within,
                          "reduced_module": reduced_stress}

    steel45 = {"with_load": True, "torque_nm": 30, "material_pinion": "steel45_n"}
    high = run(steel45)["strength"]
    assert high["material_mode"] == "catalog" and high["status"] == "limit_exceeded"
    assert high["static_screen"]["materials"]["pinion"]["yield_mpa"] == 355
    assert high["static_screen"]["materials"]["wheel"]["grade_id"] == "steel45_n"
    assert high["static_screen"]["wheel_inherits_pinion"] is True
    assert high["static_screen"]["target_torque_reserve"] == 2
    assert high["inputs"]["elastic_gpa"] == [206, 206]
    assert high["inputs"]["poisson"] == [0.3, 0.3]
    assert high["governing_check"] == "pitch_contact"
    close(high["checks"]["pitch_contact"]["stress_mpa"], 935.8349155508841)
    close(high["checks"]["pitch_contact"]["limit_mpa"], 418.37151220204066)
    close(high["static_screen"]["torque_with_reserve_nm"], 5.995797758628924)
    close(high["static_screen"]["torque_at_yield_nm"], 11.991595517257847)
    close(high["static_screen"]["actual_reserve"], 0.3997198505752616)
    assert run(steel45, preview=False)["strength"] == high
    low = run({**steel45, "torque_nm": 5})["strength"]
    assert low["status"] == "within_supplied_limits"
    close(low["static_screen"]["actual_reserve"], 2.398319103451569)
    mixed = run({**steel45, "material_wheel": "steel20_n"})["strength"]
    close(mixed["static_screen"]["torque_with_reserve_nm"], 2.855764812233295)
    revised = run({**steel45, "material_mode": "refined", "target_torque_reserve": 1.5,
                   "wheel_e_gpa": 190, "wheel_yield_mpa": 410})["strength"]
    assert revised["inputs"]["elastic_gpa"] == [206, 190]
    assert revised["static_screen"]["materials"]["wheel"]["applied_overrides"]["yield_mpa"] == 410
    close(revised["static_screen"]["torque_with_reserve_nm"], 8.33100320146335)
    changed_nu = run({**steel45, "torque_nm": 5, "material_mode": "refined", "wheel_poisson": 0.28})["strength"]
    assert changed_nu["status"] == "missing_limits" and changed_nu["static_screen"]["static_contact_supported"] is False
    assert changed_nu["checks"]["pitch_contact"]["limit_mpa"] is None
    assert changed_nu["static_screen"]["torque_with_reserve_nm"] is None
    ignored = run({**steel45, "material_mode": "catalog", "wheel_e_gpa": 190,
                   "wheel_yield_mpa": 410, "wheel_bending_limit_mpa": 1})["strength"]
    assert ignored == high
    unknown = run({"with_load": True, "torque_nm": 30, "material_mode": "catalog"})["strength"]
    assert unknown["status"] == "missing_elastic_data" and unknown["static_screen"]["actual_reserve"] is None
    manual = run({**full, "material_mode": "manual_limits", "material_pinion": "steel45_n"})["strength"]
    assert manual == exceeded and manual["static_screen"] is None
    material_scenarios = {"steel45_at_30_nm": high, "steel45_at_5_nm": low, "steel45_steel20": mixed,
                          "refined_steel45": revised, "unsupported_poisson": changed_nu, "unknown_material": unknown}

    series = {label: run({"series": label, "standard_module": "2.5",
                          "profile": "gost13755"}) for label in ("iso", "gost", "din")}
    for label, result in series.items():
        assert result["module_source"] == label
        close(result["center_mm"], 90)
    rejected = {
        "incompatible_center": run({**fixed, "standard_module": "2.5"}, reject="2a/m"),
        "undercut": run({"pinion_teeth": 12}, reject=("Risk of pinion undercut", "Риск подрезания")),
        "missing_moment": run({"with_load": True}, reject=("Allowed range", "Допустимый диапазон")),
    }
    return {"package": archive.name, "sha256": sha, "approval": package["approval"],
            "default_preview": default, "fixed_center_preview": reduced, "custom_draft": alternate,
            "standard_module_sources": {label: r["module_source"] for label, r in series.items()},
            "strength_scenarios": strength_scenarios, "material_scenarios": material_scenarios,
            "rejected": rejected}


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="gearlab-configurator-") as tmp:
        scratch = Path(tmp)
        os.environ.update(isolated_env(scratch))
        result = check(Path(sys.argv[1]).resolve(), scratch)
        print(json.dumps(result, ensure_ascii=False, indent=2))
