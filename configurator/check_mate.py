"""Verify that a generated and reopened pair carries native gear kinematics."""

import hashlib
import json
import math
from pathlib import Path
import sys
import tempfile

from check_host import cli, close


def step(command, **params):
    return {"command": command, "params": params}


def run(scratch, name, steps, *args):
    script = scratch / f"{name}.json"
    script.write_text(json.dumps(steps), encoding="utf-8")
    return cli("--plugins-dir", scratch, "--keep-plugin-approvals",
               "run", script, "--results", *args)


def check(archive, scratch):
    package = cli("plugin", "check", archive, "--json")
    assert package["ok"] and not package["problems"], package
    approval = package["approval"]
    sha = hashlib.sha256(archive.read_bytes()).hexdigest()
    cli("--plugins-dir", scratch, "--keep-plugin-approvals", "exec", "plugin.install",
        json.dumps({"path": str(archive), "approval": approval, "archive": sha}))

    # Odd wheel tooth count checks that the occurrence keeps the existing gap phase.
    source = scratch / "Draft.sc"
    [created] = run(scratch, "build", [
        step("plugin.run", path=str(scratch / package["id"]), approval=approval,
             entry="spur", params={"pinion_teeth": 24, "wheel_teeth": 49}),
    ], "--save", source)
    assert created["result"]["preview"] is False
    close(created["result"]["center_mm"], 73.0)

    [tree, measured, linked, driven, joints] = run(scratch, "mate", [
        step("component.list", compact=True, bodies=True),
        step("inspect.measure"),
        step("joint.list"),
        step("joint.drive", joint="Pinion shaft", value=15),
        step("joint.list"),
    ], "--in", source)

    components = {c["name"]: c for c in tree["components"] if c["id"] != 0}
    root = next(c for c in tree["components"] if c["id"] == 0)
    assert tree["active"] == 0 and root["bodies"] == []
    assert set(components) == {"Pinion", "Wheel"}
    assert all(c["bodies"] == [name] and c["sketches"] == 1 and c["features"] >= 1
               for name, c in components.items()), tree
    by_name = {body["name"]: body for body in measured["bodies"]}
    assert all(by_name[name]["closed"] and by_name[name]["volume_mm3"] > 0
               for name in components)
    pinion, = components["Pinion"]["occurrences"]
    wheel, = components["Wheel"]["occurrences"]
    assert not pinion.get("grounded", False) and not wheel.get("grounded", False)
    pose = wheel["transform"]
    close(pose[3][0], 73.0)
    close(pose[3][1], 0.0)
    close(math.atan2(pose[0][1], pose[0][0]), math.pi - math.pi / 49)
    assert not linked["errors"] and not linked["conflicts"]
    saved_joints = {j["name"]: j for j in linked["joints"]}
    assert set(saved_joints) == {"Pinion shaft", "Wheel shaft"}
    assert all(j["type"] == "revolute" and j["a"] == 0 for j in saved_joints.values())
    assert saved_joints["Pinion shaft"]["b"] == pinion["id"]
    assert saved_joints["Wheel shaft"]["b"] == wheel["id"]
    [link] = linked["links"]
    close(link["ratio"], -24.0 / 49.0)
    assert link["coupling"]["type"] == "gear"
    close(link["coupling"]["ra"], 24.0)
    close(link["coupling"]["rb"], 49.0)
    assert driven["moved"] and not driven["errors"] and not driven["conflicts"]
    close(driven["values"][0]["value"], 15.0)
    moved = {j["name"]: j for j in joints["joints"]}
    close(moved["Pinion shaft"]["values"][0]["value"], 15.0)
    close(moved["Wheel shaft"]["values"][0]["value"], -15.0 * 24.0 / 49.0)
    return {"package": archive.name, "sha256": sha, "reopened_components": components,
            "assembled_center_mm": 73, "joints": saved_joints, "link": link, "drive": driven}


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="gearlab-mate-") as tmp:
        result = check(Path(sys.argv[1]).resolve(), Path(tmp))
        print(json.dumps(result, ensure_ascii=False, indent=2))
