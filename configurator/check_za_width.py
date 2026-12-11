"""Reopen and measure the default and wide ZA wheel on SolidCraft 0.53.

python configurator/check_za_width.py /absolute/path/to/gearlab-configurator.zip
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

from check_epicyclic import install
from check_host import cli, has_reason, isolated_env


def close(x, y, tol=1e-6):
    assert abs(x - y) <= tol, (x, y, tol)


def inspect(path, report, length, band, blank):
    def get(command, **params):
        return cli("exec", "--in", path, command, json.dumps(params))

    close(report["center_mm"], 67)
    assert report["type"] == "cylindrical_worm_za_pair" and not report["tooth_contact_validated"]
    close(report["input"]["worm_length_mm"], length)
    close(report["input"]["wheel_face_width_mm"], band)
    close(report["wheel_blank_width_mm"], blank)
    stations = [s["axial_mm"] for s in report["wheel_sections"]]
    close(min(stations), -band / 2)
    close(max(stations), band / 2)
    bodies = get("inspect.measure")["bodies"]
    assert len(bodies) == 2 and {b["name"] for b in bodies} == {"Worm ZA", "Wheel"}
    for b in bodies:
        assert b["closed"] and b["kernel"]["shells"] == 1 and b["volume_mm3"] > 0
        dim, half = (2, length / 2) if b["name"] == "Worm ZA" else (0, blank / 2)
        close(b["bbox"]["min"][dim], -half)
        close(b["bbox"]["max"][dim], half)
    faces = get("model.faces", body="Wheel")["faces"]
    cylinders = sorted((f for f in faces if f["surface_type"] == "cylinder"),
                       key=lambda f: f["centroid"][0])
    if blank > band:
        shoulders = [f for f in cylinders if abs(f["centroid"][0]) > band / 2]
        clipped = [f for f in cylinders if abs(f["centroid"][0]) <= band / 2]
        assert len(shoulders) == 2 and clipped
        for f in clipped:
            close(f["cylinder"]["radius"], report["wheel_outer_diameter_mm"] / 2)
        for f, start in zip(shoulders, [-blank / 2, band / 2], strict=True):
            c = f["cylinder"]
            assert f["exact"]
            for actual, expected in zip(c["origin"], [start, 67, 0], strict=True):
                close(actual, expected)
            close(abs(c["axis"][0]), 1)
            close(c["radius"], 41.4)
            close(f["area"], math.tau * 41.4 * (blank - band) / 2, 0.06)
        ends = [f for f in faces if f["surface_type"] == "plane"
                and abs(abs(f["centroid"][0]) - blank / 2) < 1e-6]
        assert sorted(round(f["centroid"][0], 5) for f in ends) == [-blank / 2, blank / 2]
        for f in ends:
            close(f["area"], math.pi * 41.4**2, 0.02)
        # Inspect the resulting B-rep, not just the input sketches: outside
        # the band only boundary circles and the two cylinder seams may occur.
        edges = get("model.edges", body="Wheel")["edges"]
        for edge in edges:
            for x, y, z in (edge["start"], edge["mid"], edge["end"]):
                if abs(x) > band / 2 + 1e-6:
                    close(math.hypot(y - 67, z), 41.4)
    else:
        assert not cylinders
        # GOST default 0.14/0.53 archived native reference, 25 mm x 8 mm.
        for body in bodies:
            vol = 38002.53173912 if body["name"] == "Worm ZA" else 49701.45478279
            close(body["volume_mm3"], vol, .001)
    return {b["name"]: {"volume_mm3": b["volume_mm3"], "bbox": b["bbox"]} for b in bodies}


def check(archive, scratch):
    plugins = scratch / "plugins"
    plugins.mkdir()
    path, approval = install(archive, plugins)
    print("ZIP SHA-256", hashlib.sha256(archive.read_bytes()).hexdigest(), flush=True)

    def run(params, preview, saved=None):
        args = ["solidcraft-cli", "--plugins-dir", plugins, "--keep-plugin-approvals", "exec"]
        if saved:
            args += ["--save", saved]
        args += ["plugin.run", json.dumps({"path": str(path), "approval": approval,
                                          "entry": "worm-family", "preview": preview, "params": params})]
        return subprocess.run(args, capture_output=True, text=True, check=False)

    for params, reasons in [
        ({"worm_length_mm": 5}, ("cutting length", "длина нарезки")),
        ({"worm_length_mm": 40, "wheel_face_width_mm": 38, "wheel_blank_width_mm": 40},
         ("envelope yields no smooth working branch", "огибающая не даёт гладкой рабочей ветви")),
        ({"wheel_face_width_mm": 20, "wheel_blank_width_mm": 19}, ("Blank width", "Ширина заготовки")),
    ]:
        errors = []
        for preview in (True, False):
            dest = scratch / "rejected.sc"
            failure = run(params, preview, dest)
            assert failure.returncode != 0 and has_reason(failure.stderr, reasons), failure.stderr
            assert not dest.exists(), dest
            errors.append(failure.stderr.strip())
        assert errors[0] == errors[1], errors
        print("rejected:", errors[0], flush=True)

    for name, params, sizes in [
        ("default", {}, (25, 8, 8)),
        ("wide", {"build_mode": "parts", "worm_length_mm": 40, "wheel_face_width_mm": 20,
                  "wheel_blank_width_mm": 32}, (40, 20, 32)),
    ]:
        records = []
        for preview in (True, False):
            saved = scratch / f"{name}-{preview}.sc"
            call = run(params, preview, saved)
            assert call.returncode == 0, call.stderr
            report = json.loads(call.stdout)["result"]
            assert report["preview"] is preview
            if preview:
                assert report["preview_kind"] == "exact_brep"
            if name == "wide":
                assert report["build_mode"] == report["input"]["build_mode"] == "parts"
            with zipfile.ZipFile(saved) as z:
                doc = json.loads(z.read("document.json"))
                records.append((hashlib.sha256(z.read("cache/bodies.bin")).hexdigest(),
                                doc["features"], doc["occurrences"]))
        assert records[0] == records[1], name
        bodies = inspect(saved, report, *sizes)
        print(json.dumps({"case": name, "brep_sha256": records[0][0], "bodies": bodies}), flush=True)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="gearlab-za-width-") as tmp:
        root = Path(tmp)
        os.environ.update(isolated_env(root))
        check(Path(sys.argv[1]).resolve(), root)
