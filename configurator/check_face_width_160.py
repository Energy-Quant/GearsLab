"""Build, reopen, measure and drive representative 160 mm gears from the packaged plugin."""
import argparse
import json
import math
import tempfile
from pathlib import Path

from check_bevel_blank import check as check_cone_ends
from check_epicyclic import PLANETS, close, install
from check_mate import run, step


WIDTH = 160.0
CASES = {
    **{f"external-{kind}": ("spur", {"transmission_type": kind, "width_mm": WIDTH})
       for kind in ("spur", "helical", "herringbone", "double_helical")},
    **{f"planetary-{kind}": ("planetary-draft", {"planetary_tooth_type": kind, "face_width_mm": WIDTH})
       for kind in ("spur", "helical", "herringbone")},
    "rack": ("rack-pinion", {"width_mm": WIDTH}),
    "bevel": ("bevel-family", {"face_width_mm": WIDTH, "pinion_teeth": 60, "wheel_teeth": 80,
                               "outer_module_mm": 10, "shaft_angle_deg": 90}),
}


def check_flanks(edges, kind):
    # Sun and external pinion both have 24 teeth, normal module 2, and their axis is local +Z.
    beta = math.radians(20)
    slope = math.sin(beta) / 24
    tip = 24 / math.cos(beta) + 2
    gap = 2.0 if kind == "double_helical" else 0.0
    half = (WIDTH - gap) / 2
    sections = [(0, WIDTH, 1)] if kind == "helical" else [(0, half, 1), (half+gap, WIDTH, -1)]
    for bottom, top, sign in sections:
        traces = 0
        for edge in edges:
            p, q = sorted((edge["start"], edge["end"]), key=lambda pt: pt[2])
            if abs(p[2]-bottom) > 1e-6 or abs(q[2]-top) > 1e-6:
                continue
            if abs(math.hypot(*p[:2]) - tip) > 1e-6:
                continue
            close(math.hypot(*q[:2]), tip, 1e-6)
            turn = math.atan2(q[1], q[0]) - math.atan2(p[1], p[0])
            close(math.remainder(turn - sign*(top-bottom)*slope, math.tau), 0, 1e-6)
            traces += 1
        assert traces >= 24, (kind, bottom, top, traces)


def check(archive, case, scratch, model):
    entry, params = CASES[case]
    plugin, approval = install(archive, scratch)
    assert not model.exists(), f"refusing to overwrite {model}"
    [created] = run(scratch, "build", [
        step("plugin.run", path=str(plugin), approval=approval, entry=entry, params=params),
    ], "--save", model)
    report = created["result"]
    assert not report["preview"] and not report["rated"]
    if entry != "spur":
        assert report["geometry_generated"]
    planetary = entry == "planetary-draft"
    kind = params.get("transmission_type", params.get("planetary_tooth_type", "spur"))
    expected = PLANETS if planetary else ({"Pinion", "Rack"} if case == "rack" else {"Pinion", "Wheel"})
    driver = "Sun shaft" if planetary else "Pinion shaft"
    output = "Carrier shaft" if planetary else ("Rack slide" if case == "rack" else "Wheel shaft")
    angle = 12.0
    predicted = (angle / 4 if planetary else math.radians(angle)*20 if case == "rack"
                 else -angle*60/80 if case == "bevel" else -angle/2)
    steps = [step("inspect.measure"), step("joint.drive", joint=driver, value=angle), step("joint.list")]
    if kind != "spur":
        steps.append(step("model.edges", body="Sun" if planetary else "Pinion"))
    measure, drive, joints, *profiles = run(scratch, "reopen", steps, "--in", model)
    bodies = measure["bodies"]
    assert len(bodies) == len(expected) and {b["name"] for b in bodies} == expected
    assert drive["moved"] and not drive["errors"] and not drive["conflicts"]
    assert not joints["errors"] and not joints["conflicts"]
    values = {j["name"]: j["values"][0]["value"] for j in joints["joints"] if j["values"]}
    close(values[driver], angle)
    close(values[output], predicted)
    for b in bodies:
        assert b["closed"] and b["kernel"]["shells"] == 1 and b["volume_mm3"] > 0
        if b["name"] != "Carrier" and case != "bevel":
            close(b["bbox"]["min"][2], 0, 1e-6)
            close(b["bbox"]["max"][2], WIDTH, 1e-6)
    if profiles:
        check_flanks(profiles[0]["edges"], kind)
    if case == "bevel":
        check_cone_ends(model, [60, 80], 10, WIDTH, 90, [1, 1])
    return {"case": case, "params": params, "width_mm": WIDTH, "bodies": len(bodies),
            "driver_deg": angle, "output": output, "output_value": values[output]}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path)
    parser.add_argument("--case", choices=CASES, action="append")
    parser.add_argument("--models", type=Path, help="existing folder for new example .sc files")
    args = parser.parse_args()
    for case in args.case or CASES:
        with tempfile.TemporaryDirectory(prefix="gearlab-width160-") as tmp:
            scratch = Path(tmp)
            path = (args.models or scratch).resolve() / f"{case}-160mm.sc"
            print(json.dumps(check(args.archive.resolve(strict=True), case, scratch, path)), flush=True)
