"""Smoke-test family build modes from an actual ZIP in a disposable SolidCraft profile."""
import json
import os
import sys
import tempfile
from pathlib import Path

from check_epicyclic import install
from check_host import cli, close, isolated_env
from check_mate import run, step


def check(archive, scratch):
    plugin, approval = install(archive, scratch)
    base = {"path": str(plugin), "approval": approval, "entry": "spur"}
    teeth = {"pinion_teeth": 18, "wheel_teeth": 19}
    for mode in ("parts", None):
        params = teeth if mode is None else {**teeth, "build_mode": mode}
        created, measured, linked, motion = run(scratch, mode or "legacy", [
            step("plugin.run", **base, params=params), step("inspect.measure"),
            step("joint.list"), step("motion.list"),
        ])
        assert created["result"].get("build_mode") == mode, created
        bodies = measured["bodies"]
        assert len(bodies) == 2 and {b["name"] for b in bodies} == {"Pinion", "Wheel"}, bodies
        assert all(b["closed"] and b["volume_mm3"] > 0 for b in bodies), bodies
        assert not linked["errors"] and not linked["conflicts"] and not motion["studies"]
        if mode == "parts":
            assert not linked["joints"] and not linked["links"], linked
        else:
            assert {j["name"] for j in linked["joints"]} == {"Pinion shaft", "Wheel shaft"}
            assert all(j["type"] == "revolute" and j["a"] == 0 for j in linked["joints"])
            link, = linked["links"]
            close(link["ratio"], -18 / 19)

    missing_references = (
        "Pick the required number of references in shaft order.",
        "Выберите нужное число баз в порядке валов.",
        "Выберите базы привязки.",
    )
    cli("--plugins-dir", scratch, "--keep-plugin-approvals", "exec", "plugin.run",
        json.dumps({**base, "params": {**teeth, "build_mode": "attached"}}),
        reject=missing_references)
    cli("--plugins-dir", scratch, "--keep-plugin-approvals", "exec", "plugin.run",
        json.dumps({**base, "entry": "bevel-family",
                    "params": {"bevel_style": "hypoid", "build_mode": "attached"}}),
        reject=missing_references)
    opened, doc = run(scratch, "launcher-preview", [
        step("plugin.run", **{**base, "entry": "new-cylindrical"}, params={}, preview=True),
        step("document.inspect", bodies="names", timeline="summary"),
    ])
    assert not opened["result"]["preview_geometry"] and not doc["bodies"] and not doc["timeline"]


if __name__ == "__main__":
    archive = Path(sys.argv[1]).resolve(strict=True)
    with tempfile.TemporaryDirectory(prefix="gearlab-build-modes-") as directory:
        scratch = Path(directory)
        os.environ.update(isolated_env(scratch))
        check(archive, scratch)
    print("OK: parts, legacy gear link and missing attachment datums")
