"""Install the ZIP, attach to a tilted fixture, reopen, and drive native studies."""
import argparse
import hashlib
import json
import math
import os
from pathlib import Path
import subprocess
import tempfile


ORIGIN = (17, -3, 8)
# World directions of the test fixture's local X,Y,Z.
FRAME = ((1, 0, 0), (0, 0, -1), (0, 1, 0))
# Entry, location and direction of second datum (fixture-local), driven value
# per input degree, expected generated solid names (mounts carry no geometry).
CASES = {
    "spur": ((72, 0, 0), FRAME[2], "Wheel shaft", -0.5, {"Pinion", "Wheel"}),
    "bevel-family": ((0, 0, 0), FRAME[0], "Wheel shaft", -0.5, {"Pinion", "Wheel"}),
    "worm-family": ((0, 67, 0), FRAME[0], "Wheel shaft", 2/30, {"Worm ZA", "Wheel"}),
    "rack-pinion": ((0, -20, 0), FRAME[0], "Rack slide", 20*math.pi/180, {"Pinion", "Rack"}),
    "planetary-draft": (None, None, "Carrier shaft", 0.25,
                        {"Sun", "Planet 1", "Planet 2", "Planet 3", "Ring", "Carrier"}),
    "cycloidal-draft": (None, None, "Output shaft", -1/11,
                        {"Stator", "Eccentric", "Cycloid disk", "Output"}),
}


def world(p):
    return [o + sum(c*v[j] for c, v in zip(p, FRAME)) for j, o in enumerate(ORIGIN)]


def check_one(archive, entry, stator_style=None):
    cases = {"oblique": ("bevel-family", {"bevel_style": "oblique"}),
             "hypoid": ("bevel-family", {"bevel_style": "hypoid", "axis_offset_mm": -9}),
             "globoid": ("worm-family", {"worm_form": "globoid"})}
    label = entry
    entry, options = cases.get(entry, (entry, {}))
    with tempfile.TemporaryDirectory(prefix="gear-attach-") as td:
        root = Path(td)
        env = {**os.environ, "HOME": td, "SOLIDCRAFT_SETTINGS_DIR": str(root / "settings"),
               "XDG_RUNTIME_DIR": td}
        env.update({f"XDG_{k}_HOME": str(root / k.lower()) for k in ("CONFIG", "DATA", "STATE", "CACHE")})
        info = json.loads(subprocess.check_output(
            ["solidcraft-cli", "plugin", "check", archive, "--json"], env=env))
        assert info["ok"] and not info["problems"], info
        sha = hashlib.sha256(archive.read_bytes()).hexdigest()
        plugins = root / "plugins"
        with subprocess.Popen(["solidcraft-cli", "--plugins-dir", plugins, "--keep-plugin-approvals",
                               "mcp", "--headless", "--structured", "--allow-path", root,
                               "--allow-path", archive.parent], stdin=subprocess.PIPE,
                              stdout=subprocess.PIPE, text=True, env=env) as proc:
            serial = 0

            def rpc(method, params):
                nonlocal serial
                serial += 1
                proc.stdin.write(json.dumps(dict(jsonrpc="2.0", id=serial, method=method, params=params))+"\n")
                proc.stdin.flush()
                for line in proc.stdout:
                    response = json.loads(line)
                    if response.get("id") == serial:
                        assert "error" not in response, response
                        return response["result"]
                raise RuntimeError(f"SolidCraft stopped before answering {method}")

            def execute(command, **params):
                return rpc("tools/call", {"name": "execute", "arguments": {
                    "command": command, "params": params, "verbose": False}})

            def cmd(command, **params):
                r = execute(command, **params)
                assert not r.get("isError"), (command, r)
                return r["structuredContent"]["result"]

            def invoke(name, params):
                return cmd("plugin.run", entry=name, approval=info["approval"],
                           path=str(plugins / info["id"]), params=params)["result"]

            try:
                rpc("initialize", {"protocolVersion": "2024-11-05", "capabilities": {},
                                   "clientInfo": {"name": "gear-attach-release-check", "version": "1"}})
                proc.stdin.write('{"jsonrpc":"2.0","method":"notifications/initialized"}\n')
                proc.stdin.flush()
                cmd("plugin.install", path=str(archive), approval=info["approval"], archive=sha)
                if label == "spur":
                    args = {"path": str(plugins / info["id"]), "approval": info["approval"]}
                    empty = execute("plugin.run", **args, entry="capture-datums", params={})
                    assert empty["isError"] and "required number of references" in str(empty), empty
                    form = execute("plugin.run", **args, entry="new-cylindrical",
                                   params={"build_mode": "attached"})
                    # The headless host reports the requested form instead of opening a window.
                    error = form["structuredContent"]["plugin_error"]
                    assert error["kind"] == "interactive_required", form
                    assert error["entry"] == f'{info["id"]}.en-spur', form
                offset, direction, driven, ratio, bodies = CASES[entry]
                if label == "hypoid":
                    offset = (0, -9, 0)
                if label == "globoid":
                    bodies = {"Globoid worm", "Wheel"}
                if entry == "cycloidal-draft" and stator_style == "pins":
                    bodies = {f"Stator pin {i}" for i in range(1, 13)} | {
                        "Eccentric", "Cycloid disk", "Output"}
                fixture = cmd("component.create", name="Test stand", grounded=True)["occurrence"]
                cmd("solid.cylinder", body_name="Witness", base=[160, 70, 50], radius=2, height=5)
                cmd("sketch.create", name="Shaft station", plane={
                    "origin": ORIGIN, "x_dir": FRAME[0], "y_dir": FRAME[1]})
                cmd("sketch.line", points=[[0, 0], [3, 2]])
                cmd("sketch.finish")
                sketch = cmd("sketch.inspect", sketch="Shaft station")["id"]
                picks = [{"type": "external_sketch_point", "sketch": sketch, "id": "l1.start"}]
                if offset is not None:
                    a = world(offset)
                    cmd("construct.axis.two_points", name="Second support", a={"point": a},
                        b={"point": [x+10*v for x, v in zip(a, direction)]})
                    picks.append({"type": "axis", "name": "Second support"})
                cmd("component.activate", component=0)
                cmd("select.set", items=picks)
                token = invoke("capture-datums", {})
                snapshot = json.loads(token["attachment_binding"])
                assert len(snapshot["picks"]) == len(picks)
                assert json.loads(token["attachment_revision"]) == snapshot["token"]
                params = {**token, **options}
                if entry == "cycloidal-draft":
                    assert stator_style in {"housing", "pins"}
                    params["stator_style"] = stator_style
                result = invoke(entry, params)
                assert result["build_mode"] == "attached" and result.get("preview") is not True
                study_id = result["motion_study"]["study"]
                saved = root / "mechanism.sc"
                cmd("file.save", path=str(saved))
                cmd("doc.open", path=str(saved))
                stored = cmd("storage.get", plugin=info["id"])["document"]
                assert stored["build_mode"] == "attached" and stored["motion_study"]["study"] == study_id
                measured = {b["name"]: b for b in cmd("inspect.measure")["bodies"]}
                assert set(measured) == bodies | {"Witness"}, measured.keys()
                assert all(b["closed"] and b["volume_mm3"] > 0 for b in measured.values())
                assert math.isclose(measured["Witness"]["volume_mm3"], 20*math.pi, abs_tol=1e-8)
                tree = cmd("component.list")
                stand, = [c for c in tree["components"] if c["name"] == "Test stand"]
                occ, = stand["occurrences"]
                assert occ["id"] == fixture and occ["grounded"] and occ["transform"][3][:3] == [0, 0, 0]
                origins = {j["name"]: j for j in cmd("joint.inspect")["joints"]}
                for i, pick in enumerate(picks):
                    side = origins[f"GearLab mount {i+1}"]["a"]
                    assert side["occurrence"] == fixture and side["snap"]["type"] == (
                        "axis" if pick["type"] == "axis" else "sketch_point"), side
                study, = cmd("motion.list")["studies"]
                assert study["id"] == study_id and study["name"] == "GearLab motion"
                driver = {"worm-family": "Worm shaft", "planetary-draft": "Sun shaft",
                          "cycloidal-draft": "Eccentric shaft"}.get(entry, "Pinion shaft")
                reply = cmd("motion.play", study=study_id, step=30)
                assert reply["moved"] and not reply.get("unmoved"), reply
                linked = cmd("joint.list")
                assert not linked["conflicts"] and not linked["errors"] and linked["links"]
                joints = {j["name"]: j for j in linked["joints"]}
                expected = 90.0
                if entry == "rack-pinion":
                    expected = result["stroke_deg"][1] / 4
                angle = joints[driver]["values"][0]["value"]
                follower = joints[driven]["values"][0]["value"]
                assert math.isclose(angle, expected, abs_tol=1e-6), (angle, expected)
                assert math.isclose(follower, expected*ratio, abs_tol=1e-6), (follower, expected*ratio)
                return {"entry": label, "zip_sha256": sha, "new_closed_solids": len(bodies),
                        "persistent_mounts": len(picks), "driver_deg": angle, "follower": driven,
                        "value": follower, "unit": "mm" if entry == "rack-pinion" else "deg",
                        **({"stator_style": stator_style} if entry == "cycloidal-draft" else {})}
            finally:
                proc.stdin.close()


def check(archive, entry):
    if entry == "cycloidal-draft":
        housing = check_one(archive, entry, "housing")
        pins = check_one(archive, entry, "pins")
        assert housing["zip_sha256"] == pins["zip_sha256"]
        assert housing["new_closed_solids"] == 4 and pins["new_closed_solids"] == 15
        assert housing["value"] == pins["value"]
        return {"entry": entry, "zip_sha256": housing["zip_sha256"],
                "stator_styles": {"housing": housing, "pins": pins}}
    return check_one(archive, entry)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("zip", type=Path)
    parser.add_argument("families", nargs="*", metavar="FAMILY", help=", ".join(CASES))
    args = parser.parse_args()
    for family in args.families or [*CASES, "oblique", "hypoid", "globoid"]:
        if family not in CASES and family not in {"oblique", "hypoid", "globoid"}:
            parser.error(f"Unknown family: {family}")
        print(json.dumps(check(args.zip.resolve(strict=True), family)), flush=True)
