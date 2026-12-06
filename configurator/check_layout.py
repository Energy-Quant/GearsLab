"""Compare native preview and Apply in separate disposable designs (SolidCraft 0.53)."""
import argparse
import hashlib
import json
import math
import tempfile
import zipfile
import shutil
from pathlib import Path

from check_epicyclic import install
from check_mate import run, step


PAIR = {"Pinion", "Wheel"}
CASES = {
    **{k: ("spur", {"transmission_type": k, "pinion_teeth": 18, "wheel_teeth": 19,
                    "width_mm": 6, "pinion_hand": "left", "show_3d_preview": False}, PAIR, True)
       for k in ("spur", "helical", "herringbone", "double_helical")},
    **{k: ("bevel-family", {"bevel_style": k}, PAIR, True) for k in ("octoid", "spherical")},
    **{k: ("bevel-family", {"bevel_style": k, "axis_offset_mm": -9}, PAIR, True)
       for k in ("oblique", "circular", "hypoid")},
    "hypoid-positive": ("bevel-family", {"bevel_style": "hypoid"}, PAIR, True),
    "oblique-left": ("bevel-family", {"bevel_style": "oblique", "trace_angle_deg": -30}, PAIR, True),
    "za": ("worm-family", {}, {"Wheel", "Worm ZA"}, True),
    **{k: ("worm-family", {"worm_profile": k}, {"Wheel", f"Worm {k.upper()}"}, True)
       for k in ("zn", "zi", "zk", "zc")},
    "globoid": ("worm-family", {"worm_form": "globoid"}, {"Globoid worm", "Wheel"}, True),
    "globoid-worm": ("worm-family", {"worm_form": "globoid", "worm_style": "worm"}, {"Globoid worm"}, False),
    "worm": ("worm-family", {"worm_style": "worm", "starts": 1, "worm_length_mm": 12},
             {"Worm ZA"}, False),
    "planetary": ("planetary-draft", {}, {"Sun", "Ring", "Carrier", "Planet 1", "Planet 2",
                                          "Planet 3"}, True),
    "cycloidal": ("cycloidal-draft", {"ring_pins": 10, "output_pin_count": 4,
                                       "stator_style": "housing"},
                  {"Stator", "Eccentric", "Cycloid disk", "Output"}, True),
    "cycloidal-pins": ("cycloidal-draft", {"ring_pins": 10, "output_pin_count": 4,
                                            "stator_style": "pins"},
                       {*(f"Stator pin {i}" for i in range(1, 11)),
                        "Eccentric", "Cycloid disk", "Output"}, True),
}


def fingerprints(path):
    with zipfile.ZipFile(path) as archive:
        doc = json.loads(archive.read("document.json"))
        features = json.dumps(doc["features"], sort_keys=True, separators=(",", ":")).encode()
        # On 0.53 this payload contains actual serialized kernel bodies, not a display mesh.
        with archive.open("cache/bodies.bin") as records:
            assert records.read(8) == b"SCBREP05", "Unknown/missing native body cache format"
        with archive.open("cache/bodies.bin") as records:
            brep = hashlib.file_digest(records, "sha256").hexdigest()
    poses = {o["name"]: o["transform"] for o in doc.get("occurrences", [])}
    return {"features_sha256": hashlib.sha256(features).hexdigest(), "brep_sha256": brep,
            "poses": poses}


def check_za(path, scratch):
    """Read real end edges and a driven, reopened default GOST-depth pair (not a TCA)."""
    worm, wheel, drive, joints = run(scratch, "worm-edges", [
        step("model.edges", body="Worm ZA"), step("model.edges", body="Wheel"),
        step("joint.drive", joint="Worm shaft", value=90), step("joint.list"),
    ], "--in", path)
    assert drive["moved"] and not drive["errors"] and not drive["conflicts"], drive
    end_radii = {z: [] for z in (-12.5, 12.5)}
    turns = []
    for edge in worm["edges"]:
        lo, hi = sorted((edge["start"], edge["end"]), key=lambda p: p[2])
        for x, y, z in (lo, hi):
            for end, radii in end_radii.items():
                if abs(z - end) < 1e-7:
                    radii.append(math.hypot(x, y))
        if hi[2] - lo[2] > 24.999:
            for point in (edge["mid"], hi):
                da = math.atan2(point[1], point[0]) - math.atan2(lo[1], lo[0])
                # Default lead per radian: m_x * z1 / 2 = 3 mm.
                turns.append(abs(math.remainder(da - (point[2] - lo[2]) / 3, math.tau)))
    for radii in end_radii.values():
        assert abs(2 * min(radii) - 36.8) < 1e-6 and abs(2 * max(radii) - 50) < 1e-6
    assert turns and max(turns) < 1e-6
    faces = {}
    for end in (-4.0, 4.0):
        radii = [math.hypot(y - 67, z) for e in wheel["edges"]
                 for x, y, z in (e["start"], e["end"]) if abs(x - end) < 1e-7]
        assert radii and abs(2 * min(radii) - 82.8) < 1e-6
        assert abs(2 * max(radii) - 96.851648758) < 1e-6
        faces[end] = [2 * min(radii), 2 * max(radii)]
    # A correct angular ratio in the JSON report does not prove the motion link is restored.
    angles = {j["name"]: j["values"][0]["value"] for j in joints["joints"]}
    assert abs(angles["Worm shaft"] - 90) < 1e-8 and abs(angles["Wheel shaft"] - 6) < 1e-8
    return {"end_vertex_diameters_mm": faces, "max_twist_residual_rad": max(turns),
            "driven_angles_deg": angles}


def check_case(archive, case, keep_models=None):
    entry, params, expected, coupled = CASES[case]
    with tempfile.TemporaryDirectory(prefix=f"gearlab-parity-{case}-") as tmp:
        scratch = Path(tmp)
        plugin, approval = install(archive, scratch)
        captures = []
        physical_check = {}
        for preview in (True, False):
            path = scratch / f"{preview}.sc"
            reply, measured, joints, store = run(scratch, f"run-{preview}", [
                step("plugin.run", path=str(plugin), approval=approval, entry=entry,
                     params=params, preview=preview),
                step("inspect.measure"), step("joint.list"), step("storage.get", plugin=plugin.name),
            ], "--save", path)
            r = reply["result"]
            assert r["preview"] is preview, (case, r)
            if preview:
                assert r["preview_kind"] == "exact_brep" and r["preview_geometry"], (case, r)
            assert bool(joints["links"]) == (not preview and coupled), (case, joints)
            if preview:
                assert not joints["joints"] and not joints["links"], (case, joints)
                assert store["document"] is None and not store.get("blobs"), (case, store)
            else:
                assert store["document"] is not None, (case, store)
            bodies = measured["bodies"]
            assert {b["name"] for b in bodies} == expected and len(bodies) == len(expected), case
            assert all(b["closed"] and b["volume_mm3"] > 0 for b in bodies), (case, bodies)
            capture = fingerprints(path)
            capture["volumes_mm3"] = {b["name"]: b["volume_mm3"] for b in bodies}
            captures.append(capture)
            if case == "za" and not preview:
                physical_check = {"za_reopened": check_za(path, scratch)}
            if not preview and keep_models is not None:
                keep_models.mkdir(parents=True, exist_ok=True)
                shutil.copy2(path, keep_models / f"{case}.sc")
        preview, built = captures
        for k in ("features_sha256", "brep_sha256"):
            assert preview[k] == built[k], (case, k, preview[k], built[k])
        assert preview["poses"].keys() == built["poses"].keys(), case
        for name, pose in built["poses"].items():
            other = preview["poses"][name]
            assert all(abs(pose[i][j] - other[i][j]) < 1e-9
                       for i in range(4) for j in range(4)), (case, name, pose, other)
        for name, v in built["volumes_mm3"].items():
            assert math.isclose(v, preview["volumes_mm3"][name], abs_tol=1e-7, rel_tol=1e-10)
        return {"case": case, "entry": entry, "params": params, **built, **physical_check}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path)
    parser.add_argument("--case", choices=CASES, action="append", help="Repeat to select cases")
    parser.add_argument("--keep-models", type=Path, help="Directory retaining each Apply .sc model")
    args = parser.parse_args()
    for case in args.case or CASES:
        print(json.dumps(check_case(args.archive.resolve(), case, args.keep_models), ensure_ascii=False), flush=True)
