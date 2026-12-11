"""Reopen a saved GearLab assembly and probe one tooth period without saving over it."""
import argparse
import hashlib
import json
import math
import os
import subprocess
import tempfile
import zipfile
from pathlib import Path


def step(command, **params):
    return {"command": command, "params": params}


def check(model, output, intervals=12, budget=45):
    with zipfile.ZipFile(model) as z:
        report = json.loads(z.read("plugins/gearlab-configurator/data.json"))
    if "input" not in report:
        report = report["document"]
    params = report["input"]
    if params.get("worm_form") == "globoid":
        body, driver = "Globoid worm", "Worm shaft"
        n, m = params["starts"], params["wheel_teeth"]
        ratio = n / m
        module = params["axial_module_mm"]
        limit = module * .12
    else:
        body, driver = "Pinion", "Pinion shaft"
        n, m = params["teeth"]
        ratio = -n / m
        # A collision-free pair separated by an arbitrary space must fail.
        module = params["outer_module_mm"]
        limit = params["backlash_mm"] / 2 + .02 * module
    with model.open("rb") as source:
        digest = hashlib.file_digest(source, "sha256").hexdigest()
    data = {"model": model.name, "sha256": digest,
            "host": subprocess.check_output(["solidcraft-cli", "--version"], text=True).strip(),
            "gear_ratio": ratio, "distance_limit_mm": limit, "interference_budget_s": budget,
            "rows": [], "passed": False}
    with tempfile.TemporaryDirectory(prefix="gearlab-mesh-probe-") as home:
        env = {**os.environ, "HOME": home, "SOLIDCRAFT_SETTINGS_DIR": home,
               **{f"XDG_{k}_HOME": home for k in ("DATA", "CACHE", "CONFIG", "STATE")}}
        def call(steps):
            p = subprocess.run(["solidcraft-cli", "run", "-", "--in", model, "--results"],
                               input=json.dumps(steps), text=True, capture_output=True, env=env,
                               timeout=max(420, 2 * budget + 120))
            if p.returncode:
                raise RuntimeError(p.stderr[:3000])
            return json.loads(p.stdout)
        pair = dict(bodies=[body], against=["Wheel"])
        try:
            measured, = call([step("inspect.measure", bodies=[body, "Wheel"])])
            bodies = {b["name"]: b for b in measured["bodies"]}
            assert bodies.keys() == {body, "Wheel"} and all(
                b["closed"] and b["volume_mm3"] > 0 for b in bodies.values()), bodies
            for j in range(intervals+1):
                a = 360/n*j/intervals
                _, link, inter, gap = call([
                    step("joint.drive", joint=driver, value=a), step("joint.list"),
                    step("inspect.interference", **pair, budget_s=budget),
                    step("inspect.clearance", **pair, clearance=max(2.,limit), nearest=1,
                         min_volume=1e-8, tolerance=1e-6)])
                coords = {v["name"]: v["values"][0]["value"] for v in link["joints"]}
                assert not link["errors"] and not link["conflicts"]
                assert abs(coords[driver]-a)<1e-7 and abs(coords["Wheel shaft"]-ratio*a)<1e-7, coords
                assert inter["pairs_candidate"] == 1 and inter["pairs_not_checked"] == 0, inter
                assert not (inter["budget_exceeded"] or inter["truncated"] or inter["unchecked"])
                assert gap["pairs_checked"] == 1 and not (gap["unchecked"] or gap["truncated"])
                distance = gap["nearest"][body][0]["distance_mm"]
                overlap = sum(p["volume_mm3"] for p in gap["overlaps"])
                data["rows"].append(dict(deg=a, wheel_deg=coords["Wheel shaft"], gap_mm=distance,
                                         intersection_count=inter["count"], overlap_mm3=overlap,
                                         closest=gap["near"][:1]))
                output.write_text(json.dumps(data, indent=2))
                assert not inter["count"] and not gap["overlaps"], data["rows"][-1]
                assert math.isfinite(distance) and 0 <= distance <= limit and gap["near"], data["rows"][-1]
                assert gap["near"][0].get("exact", True)
            # With the driver held at half a tooth step, take up the play in
            # either direction. A prescribed gear link alone cannot pass this.
            bias = min(.18*360/m, math.degrees((2*limit+.1*module)/(m*module/2)))
            a = 180/n
            for sign in [-1, 1]:
                _, _, _, joints, inter = call([
                    step("joint.drive", joint=driver, value=a), step("joint.delete", link=0),
                    step("joint.drive", joint="Wheel shaft", value=ratio*a+sign*bias),
                    step("joint.list"), step("inspect.interference", **pair, budget_s=240)])
                probe = {"bias_deg": sign*bias, "interference_raw": inter}
                data.setdefault("free_play_probes", []).append(probe)
                output.write_text(json.dumps(data, indent=2))
                try:
                    coords = {v["name"]: v["values"][0]["value"] for v in joints["joints"]}
                    assert not joints["links"] and not joints["errors"] and not joints["conflicts"]
                    assert abs(coords[driver]-a)<1e-7 and abs(coords["Wheel shaft"]-ratio*a-sign*bias)<1e-7
                    assert inter["pairs_candidate"] == 1 and not (inter["budget_exceeded"] or
                           inter["truncated"] or inter["unchecked"] or inter["pairs_not_checked"]), inter
                    volume = sum(item["volume_mm3"] for item in inter["interferences"])
                    probe["volume_mm3"] = volume
                    assert volume > 1e-8, ("flank not reached within wheel rotation bound", sign*bias)
                    probe["status"] = "passed"
                except Exception as probe_error:
                    probe["status"] = "failed"
                    probe["error"] = str(probe_error) or repr(probe_error)
                    output.write_text(json.dumps(data, indent=2))
            failed = [p for p in data.get("free_play_probes", []) if p.get("status") != "passed"]
            assert not failed, {"free_play_failures": [{"bias_deg": p["bias_deg"], "error": p.get("error"), "interference": p.get("interference_raw")} for p in failed]}
            data["passed"] = True
        except Exception as e:
            data["error"] = str(e)
            raise
        finally:
            output.write_text(json.dumps(data, indent=2))
    print(f"{model.name}: {len(data['rows'])} verified positions")


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("model", type=Path)
    p.add_argument("report", type=Path)
    p.add_argument("--intervals", type=int, default=12)
    p.add_argument("--budget", type=int, default=45, help="Seconds allowed for the nominal interference check per pose.")
    args = p.parse_args()
    if args.report.exists() or not 2 <= args.intervals <= 360 or not 1 <= args.budget <= 600:
        p.error("use a new report path, 2..360 sampling intervals and a budget of 1..600 seconds")
    check(args.model.resolve(strict=True), args.report, args.intervals, args.budget)
