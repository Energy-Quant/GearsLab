"""SolidCraft 0.53: exact saved Preview/Apply, real flanks at the seam, native timings.

Run: python check_herringbone_native.py path/to/plugin.zip
"""
import hashlib
import json
import math
import os
import subprocess
import sys
import tempfile
import zipfile
from pathlib import Path

from check_host import cli


def records(path):
    with zipfile.ZipFile(path) as archive:
        brep = hashlib.sha256(archive.read("cache/bodies.bin")).hexdigest()
        doc = json.loads(archive.read("document.json"))
        return brep, doc["features"], doc["occurrences"]


def inspect_pair(path, report):
    def command(name, **args):
        return cli("exec", "--in", path, name, json.dumps(args))

    def near(a, b):
        return abs(a - b) < 1e-6

    width = report["width_mm"]
    gap = report["helix"]["center_gap_mm"]
    length = (width - gap) / 2
    beta = math.radians(report["helix"]["beta_deg"])
    hand = 1 if report["helix"]["pinion_hand_at_z0"] == "right" else -1
    measured = command("inspect.measure")["bodies"]
    assert {b["name"] for b in measured} == {"Pinion", "Wheel"} and len(measured) == 2
    result = {}
    for body in measured:
        role = body["name"]
        assert body["closed"] and body["kernel"]["shells"] == 1 and body["volume_mm3"] > 0
        assert near(body["bbox"]["min"][2], 0) and near(body["bbox"]["max"][2], width)
        member = report[role.lower()]
        cx = 0 if role == "Pinion" else report["center_mm"]
        turn = hand * length * math.tan(beta) / (member["pitch_diameter_mm"] / 2)
        if role == "Wheel":
            turn = -turn
        edges = command("model.edges", body=role)["edges"]
        patterns = []
        for i, (bottom, top) in enumerate(((0, length), (length + gap, width))):
            seam = set()
            for edge in edges:
                p, q = sorted((edge["start"], edge["end"]), key=lambda pt: pt[2])
                if not (near(p[2], bottom) and near(q[2], top)):
                    continue
                a = math.atan2(p[1], p[0] - cx)
                for point in (edge["mid"], q):
                    b = math.atan2(point[1], point[0] - cx)
                    actual = math.remainder(b - a, 2 * math.pi)
                    expected = (1 - 2 * i) * turn * (point[2] - bottom) / length
                    assert abs(actual - expected) < 1e-5, (role, i, actual, expected)
                seam.add(tuple(round(v, 6) for v in (p if i else q)[:2]))
            assert len(seam) >= 2 * member["teeth"], (role, i, len(seam))
            patterns.append(seam)
        assert patterns[0] == patterns[1], (role, "tooth outlines mismatch at seam")
        if gap:
            # Only the cylindrical relief extends across this interval.
            bridges = [e for e in edges if near(min(e["start"][2], e["end"][2]), length)
                       and near(max(e["start"][2], e["end"][2]), length + gap)]
            assert bridges, (role, "missing relief")
            for edge in bridges:
                for x, y, _ in (edge["start"], edge["mid"], edge["end"]):
                    assert near(math.hypot(x - cx, y), .95 * member["root_diameter_mm"] / 2)
        result[role] = {"volume_mm3": body["volume_mm3"], "shells": body["kernel"]["shells"],
                        "seam_vertices_per_half": len(patterns[0]), "first_turn_deg": math.degrees(turn)}
    return result


def check(archive, scratch):
    plugins = scratch / "plugins"
    plugins.mkdir()
    package = cli("plugin", "check", archive, "--json")
    assert package["ok"] and not package["problems"], package
    base = ["--plugins-dir", plugins, "--keep-plugin-approvals"]
    archive_sha = hashlib.sha256(archive.read_bytes()).hexdigest()
    cli(*base, "exec", "plugin.install", json.dumps({
        "path": str(archive), "approval": package["approval"],
        "archive": archive_sha,
    }))
    for name, params in [
        ("default", {"transmission_type": "herringbone"}),
        ("gap", {"transmission_type": "double_helical", "pinion_hand": "left"}),
        ("small", {"transmission_type": "herringbone", "pinion_hand": "left",
                   "pinion_teeth": 18, "wheel_teeth": 19}),
    ]:
        versions = []
        timings = {}
        for preview in (True, False):
            mode = "preview" if preview else "apply"
            saved = scratch / f"{name}-{mode}.sc"
            script = json.dumps([{"command": "plugin.run", "params": {
                "entry": "spur", "path": str(plugins / package["id"]),
                "approval": package["approval"], "params": params, "preview": preview,
            }}])
            run = subprocess.run(["solidcraft-cli", *base, "run", "-", "--profile", "--timings", "--results",
                                  "--save", saved], input=script, text=True, capture_output=True)
            assert run.returncode == 0, (run.stdout[-2000:], run.stderr[-2000:])
            reply = json.loads(run.stdout)
            report = reply["results"][0]["result"]
            assert report["preview"] is preview
            if preview:
                assert report["preview_kind"] == "exact_brep" and report["preview_geometry"]
            versions.append(records(saved))
            timings[mode + "_plugin_run_s"] = reply["timings"][0]["ms"] / 1000
            timings[mode + "_timing"] = reply["timings"][0]
        assert versions[0] == versions[1], (name, "native geometry or occurrence changed")
        print(json.dumps({"case": name, "archive_sha256": archive_sha, "params": params,
                          "brep_sha256": versions[0][0], **timings,
                          "bodies": inspect_pair(saved, report)}), flush=True)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="gearlab-helices-") as tmp:
        scratch = Path(tmp)
        home = scratch / "home"
        home.mkdir()
        os.environ.update(HOME=str(home), XDG_CONFIG_HOME=str(home / "config"),
                          XDG_CACHE_HOME=str(home / "cache"), XDG_DATA_HOME=str(home / "data"))
        check(Path(sys.argv[1]).resolve(), scratch)
