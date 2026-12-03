"""Sample one input revolution of the two saved default 0.11.0 assemblies, without installing a plugin."""
import argparse
import cmath
import hashlib
import json
import math
import subprocess
import tempfile
from pathlib import Path

from check_epicyclic import angle_deg, components, joint_value, occurrence, require_interference, wrap_deg
from check_mate import run, step


POS_TOL_MM = 2e-5
ANGLE_TOL_DEG = 2e-5
JOINT_TOL_DEG = 1e-7


def polar(radius, degrees):
    return cmath.rect(radius, math.radians(degrees))


def expected(family, angle):
    # Fixed-ring reference fixtures; these ratios are not read from the motion links under test.
    if family == "planetary":
        carrier = angle / 4
        relative = -(angle - carrier)  # zs = zp = 24
        poses = {"Ring": (0j, 0), "Sun": (0j, angle), "Carrier": (0j, carrier)}
        joints = {"Sun shaft": angle, "Carrier shaft": carrier}
        for i in range(3):
            name = f"Planet {i + 1}"
            station = 120 * i
            poses[name] = (polar(48, station + carrier),
                           180 - 180 / 24 + 2 * station + carrier + relative)
            joints[name + " shaft"] = relative
        return poses, joints
    disk = -angle / 11
    return ({"Stator": (0j, 0), "Eccentric": (0j, angle), "Cycloid disk": (polar(1.5, angle), disk),
             "Output": (0j, disk)},
            {"Eccentric shaft": angle, "Disk spin": disk - angle, "Output shaft": disk})


def check_pose(tree, listed, targets, angles):
    assert not listed["errors"] and not listed["conflicts"], listed
    observed = {j["name"]: joint_value(j) for j in listed["joints"] if j["values"]}
    assert observed.keys() == angles.keys(), observed
    cs = components(tree)
    assert cs.keys() == targets.keys(), cs.keys()
    for name, deg in angles.items():
        assert abs(observed[name] - deg) <= JOINT_TOL_DEG, (name, observed[name], deg)
    poses = {}
    for name, (xy, deg) in targets.items():
        item = occurrence(cs[name])
        assert item["parent"] == 0, (name, item["parent"])
        m = item["transform"]
        xyz = m[3][:3]
        yaw = angle_deg(m)
        assert math.dist(xyz, (xy.real, xy.imag, 0)) <= POS_TOL_MM, (name, xyz, xy)
        assert abs(wrap_deg(yaw - deg)) <= ANGLE_TOL_DEG, (name, yaw, deg)
        r = polar(1, deg)
        axes = ((r.real, r.imag, 0, 0), (-r.imag, r.real, 0, 0), (0, 0, 1, 0))
        assert all(math.dist(a, b) <= math.radians(ANGLE_TOL_DEG)
                   for a, b in zip(m[:3], axes)), (name, m)
        poses[name] = {"center_mm": xyz, "world_deg": yaw}
    return poses, observed


def disk_clearances(result):
    assert not result["truncated"] and not result["overlaps"], result
    assert result["unchecked_count"] == 0 and not result["unchecked"], result
    assert result["pairs_checked"] == 2 and len(result["near"]) == 2, result
    gaps = {}
    for pair in result["near"]:
        a, b = pair["a"], pair["b"]
        assert "Cycloid disk" in (a, b) and pair.get("exact", True), pair
        other = a if b == "Cycloid disk" else b
        distance = pair["distance_mm"]
        assert math.isfinite(distance) and distance > 0, pair
        gaps[other] = {"distance_mm": distance, "from": pair["from"], "to": pair["to"], "from_body": a}
    assert gaps.keys() == {"Stator", "Output"}, gaps
    # Fixture: 0.15 mm relief, declared disk chord error at most half the relief.
    assert gaps["Stator"]["distance_mm"] >= 0.075 - POS_TOL_MM, gaps
    assert abs(gaps["Output"]["distance_mm"] - 0.15) <= POS_TOL_MM, gaps
    return gaps


def sweep(scratch, source, family):
    driver, intervals = ("Sun shaft", 216) if family == "planetary" else ("Eccentric shaft", 144)
    angles = [360 * i / intervals for i in range(intervals + 1)]
    rows = []
    for start in range(0, len(angles), 24):
        batch = angles[start:start + 24]
        commands = []
        for angle in batch:
            commands.extend((step("joint.drive", joint=driver, value=angle), step("joint.list"),
                             step("component.list"), step("inspect.interference", budget_s=30)))
            if family == "cycloidal" and angle <= 30:
                commands.append(step("inspect.clearance", bodies=["Cycloid disk"], against=["Stator", "Output"],
                                     clearance=0.25, min_volume=0))
        replies = run(scratch, family, commands, "--in", source)
        assert len(replies) == len(commands), (family, start, len(replies))
        replies = iter(replies)
        for angle in batch:
            drive, joints, tree, inter = (next(replies) for _ in range(4))
            try:
                assert not drive["errors"] and not drive["conflicts"], drive
                assert not any(v for k, v in drive.items() if k.startswith("stopped_by_")), drive
                poses, observed = check_pose(tree, joints, *expected(family, angle))
                require_interference(inter, (family, angle))
                assert inter["checked"] == len(poses) and inter["pairs_excluded"] == 0, inter
                assert not inter["truncated"] and inter["skipped_pairs"] == 0, inter
                assert inter["pairs_cleared"] + inter["pairs_intersected"] == inter["pairs_candidate"], inter
                row = {"input_deg": angle, "joints_deg": observed, "poses": poses,
                       "interferences": inter["count"], "pairs_cleared": inter["pairs_cleared"],
                       "pairs_unchecked": inter["pairs_not_checked"]}
                if family == "cycloidal" and angle <= 30:
                    row["disk_clearance"] = disk_clearances(next(replies))
            except AssertionError as exc:
                raise AssertionError(f"{family}, {angle:g} deg: {exc}") from exc
            rows.append(row)
    return {"model": source.name, "sha256": hashlib.sha256(source.read_bytes()).hexdigest(),
            "input_step_deg": 360 / intervals, "rows": rows}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("models_dir", type=Path)
    parser.add_argument("report", type=Path, help="new JSON file; never overwrites a previous run")
    args = parser.parse_args()
    if not __debug__:
        parser.error("this regression requires assertions; remove -O or PYTHONOPTIMIZE")
    if args.report.exists():
        parser.error(f"report already exists: {args.report}")
    report = {"host": subprocess.check_output(["solidcraft-cli", "--version"], text=True).strip(),
              "scope": "Sampled input revolution, exact disk clearance only in 0..30 deg; not continuous contact.",
              "tolerances": {"position_mm": POS_TOL_MM, "orientation_deg": ANGLE_TOL_DEG, "joint_deg": JOINT_TOL_DEG}}
    with tempfile.TemporaryDirectory(prefix="gearlab-epicyclic-cycle-") as scratch:
        for family in ("planetary", "cycloidal"):
            source = args.models_dir.resolve() / f"configurator-{family}-0.11.0.sc"
            report[family] = sweep(Path(scratch), source, family)
    with args.report.open("x", encoding="utf-8") as out:
        json.dump(report, out, allow_nan=False, separators=(",", ":"))
        out.write("\n")
    print(f"Verified both saved assemblies: {args.report}")


if __name__ == "__main__":
    main()
