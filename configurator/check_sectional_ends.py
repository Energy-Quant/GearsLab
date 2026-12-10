"""Verify real sectional tooth-end contact with both blank boundaries on reopened B-reps.

This is a geometric checker, not a contact/TCA or load rating.  End points are
transformed world→local directly from the row-major occurrence matrix: row j is
the world direction of local axis j.  For hypoid members the constant-u end is
the normal surface of the instantaneous-screw hyperboloid; its zero-offset
limit is exactly the ordinary cone projection.
"""
import argparse
import json
import math
import sys
import tempfile
import zipfile
from pathlib import Path

from check_mate import run, step


def design_input(model):
    with zipfile.ZipFile(model) as z:
        data = json.loads(z.read("plugins/gearlab-configurator/data.json"))
    if "input" not in data:
        data = data["document"]
    return data["input"], data


def screw_offsets(inp, family):
    if family != "hypoid":
        return [0.0, 0.0], inp.get("axis_offset_mm")
    e = inp.get("axis_offset_mm")
    z1, z2 = inp["teeth"]
    k = z1 / z2
    sigma = math.radians(inp["shaft_angle_deg"])
    y = k * e * (math.cos(sigma) + k) / (1 + 2 * k * math.cos(sigma) + k * k)
    return [y, e - y], e


def check(model, angular_bins=5.0):
    model = Path(model).resolve(strict=True)
    inp, report = design_input(model)
    z1, z2 = inp["teeth"]
    module = inp["outer_module_mm"]
    width = inp["face_width_mm"]
    sigma = math.radians(inp["shaft_angle_deg"])
    family = inp.get("bevel_style") or report.get("family") or str(report.get("type", "")).split("_", 1)[0]
    if family not in ("oblique", "circular", "hypoid"):
        raise AssertionError(f"not a sectional spatial report: {family!r}")
    d1 = math.atan2(math.sin(sigma), z2 / z1 + math.cos(sigma))
    deltas = [d1, sigma - d1]
    re = z1 * module / (2 * math.sin(d1))
    ends = [("toe", re - width), ("heel", re)]
    screws, axis_offset = screw_offsets(inp, family)
    with tempfile.TemporaryDirectory(prefix="gearlab-sectional-ends-") as scratch:
        pinion_edges, wheel_edges, tree, measured = run(
            Path(scratch), "measure",
            [step("model.edges", body="Pinion"), step("model.edges", body="Wheel"),
             step("component.list"), step("inspect.measure", bodies=["Pinion", "Wheel"])],
            "--in", model)
        bodies = {b["name"]: b for b in measured["bodies"]}
        assert set(bodies) == {"Pinion", "Wheel"}, bodies.keys()
        assert all(bodies[n]["closed"] and bodies[n]["volume_mm3"] > 0 for n in bodies), bodies
        result = {"model": str(model), "family": family, "members": {}, "passed": True}
        for member, (name, edge_doc) in enumerate((("Pinion", pinion_edges), ("Wheel", wheel_edges))):
            mats = [o["transform"] for comp in tree["components"] if comp["name"] == name for o in comp["occurrences"]]
            assert len(mats) == 1, (name, len(mats))
            mat = mats[0]
            if member == 1 and family == "hypoid":
                actual_offset = mat[3][1]
                assert math.copysign(1, actual_offset) == math.copysign(1, axis_offset), (actual_offset, axis_offset)
                assert abs(actual_offset - axis_offset) < 1e-8, (actual_offset, axis_offset)
                result["wheel_axis_offset_mm"] = actual_offset
            delta = deltas[member]
            sd, cd, td = math.sin(delta), math.cos(delta), math.tan(delta)
            screw = abs(screws[member])
            member_rows = {}
            for end_name, u in ends:
                rho = math.hypot(u * sd, screw)
                z0 = u * cd
                slope = z0 * td * td / rho
                norm = math.hypot(1.0, slope)
                # Blank tooth height in the same normal coordinates used by
                # sectional_blank: root below zero, tip above zero.  Points of
                # the flat core outside this interval are not evidence.
                hmin, hmax = -1.30 * module - 0.05, 1.25 * module + 0.05
                contacts = []
                for edge in edge_doc["edges"]:
                    for key in ("start", "mid", "end"):
                        if key not in edge:
                            continue
                        world = [a - b for a, b in zip(edge[key], mat[3][:3])]
                        x, y, z = [sum(a * b for a, b in zip(world, axis[:3])) for axis in mat[:3]]
                        r = math.hypot(x, y)
                        residual = (slope * (r - rho) + (z - z0)) / norm
                        h = (r - rho) * norm
                        if abs(residual) <= 0.02 and hmin <= h <= hmax:
                            contacts.append((r, z, math.atan2(y, x), h, residual))
                assert contacts, (name, end_name, "no tooth-boundary contact")
                rs = [p[0] for p in contacts]
                hs = [p[3] for p in contacts]
                bins = {int((p[2] % (2 * math.pi)) / math.radians(angular_bins)) for p in contacts}
                required_bins = math.ceil(300 / angular_bins)
                radial_spread = max(rs) - min(rs)
                height_spread = max(hs) - min(hs)
                assert radial_spread >= module / 2, (name, end_name, "radial_spread", radial_spread)
                assert height_spread >= module / 2, (name, end_name, "height_spread", height_spread)
                assert len(bins) >= required_bins, (name, end_name, "angular_bins", len(bins), required_bins)
                member_rows[end_name] = {
                    "contacts": len(contacts), "radial_spread_mm": radial_spread,
                    "tooth_height_spread_mm": height_spread, "angular_bins": len(bins),
                    "u_mm": u, "screw_offset_mm": screws[member],
                    "max_abs_normal_residual_mm": max(abs(p[4]) for p in contacts),
                }
            result["members"][name] = member_rows
        return result


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("models", type=Path, nargs="+")
    args = parser.parse_args()
    rows = []
    try:
        for model in args.models:
            rows.append(check(model))
        print(json.dumps({"passed": True, "models": rows}, indent=2))
    except Exception as exc:
        print(json.dumps({"passed": False, "error": str(exc), "models": rows}, indent=2))
        sys.exit(1)
