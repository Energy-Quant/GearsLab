"""Verify that a generated and reopened pair supports a native mate."""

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

    [tree, measured, mate, driven, joints] = run(scratch, "mate", [
        step("component.list", compact=True, bodies=True),
        step("inspect.measure"),
        step("joint.as_built", type="revolute", name="Mate proof", a="Pinion:1",
             b="Wheel:1", at={"occurrence": "Wheel:1", "point": [73, 0, 0], "z": [0, 0, 1]}),
        step("joint.drive", joint="Mate proof", value=15),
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
    assert pinion["grounded"] and not wheel.get("grounded", False)
    pose = wheel["transform"]
    close(pose[3][0], 73.0)
    close(pose[3][1], 0.0)
    close(math.atan2(pose[0][1], pose[0][0]), math.pi - math.pi / 49)
    assert not mate["errors"] and not mate["conflicts"]
    assert driven["moved"] and not driven["errors"] and not driven["conflicts"]
    close(driven["values"][0]["value"], 15.0)
    [saved_joint] = joints["joints"]
    assert {saved_joint["a"], saved_joint["b"]} == {pinion["id"], wheel["id"]}
    return {"package": archive.name, "sha256": sha, "reopened_components": components,
            "assembled_center_mm": 73, "joint": saved_joint, "drive": driven}


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="gearlab-mate-") as tmp:
        result = check(Path(sys.argv[1]).resolve(), Path(tmp))
        print(json.dumps(result, ensure_ascii=False, indent=2))
