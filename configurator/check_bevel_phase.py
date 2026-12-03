"""Adaptive sampled clearance on a saved native bevel assembly; never edit the source."""
import argparse
import concurrent.futures
import hashlib
import json
from pathlib import Path
import subprocess


def op(cmd, **kw):
    return {"command":cmd, "params":kw}


def native(source, steps):
    p=subprocess.run(["solidcraft-cli","run","-","--in",source,"--results"],input=json.dumps(steps),text=True,capture_output=True,timeout=300)
    if p.returncode:
        raise RuntimeError(p.stderr[:1000])
    return json.loads(p.stdout)


def place(angle, output_bias, ratio):
    steps=[op("joint.drive",joint="Pinion shaft",value=angle)]
    if output_bias:
        steps.extend([op("joint.delete",link=0),op("joint.drive",joint="Wheel shaft",value=-angle*ratio+output_bias)])
    return steps


def measure(source, angle, output_bias, ratio):
    pair={"bodies":["Pinion"],"against":["Wheel"]}
    loc=place(angle,output_bias,ratio)
    data=native(source, [*loc,op("joint.list"),op("inspect.interference",**pair,budget_s=60),
        op("inspect.clearance",**pair,clearance=20,nearest=1,min_volume=1e-8,tolerance=1e-6)])
    js, inter, gap=data[-3:]
    assert not js["errors"] and not js["conflicts"],js
    coords={j["name"]:j["values"][0]["value"] for j in js["joints"]}
    assert abs(coords["Pinion shaft"]-angle)<1e-7 and abs(coords["Wheel shaft"]+angle*ratio-output_bias)<1e-7,coords
    assert not inter["budget_exceeded"] and not inter["truncated"] and inter["pairs_candidate"]>0 and inter["unchecked"]==[] and inter["pairs_not_checked"]==0,inter
    assert not gap["unchecked"] and gap["pairs_checked"]==1,gap
    volume=sum(b["volume_mm3"] for b in gap["overlaps"])
    distance=gap["nearest"]["Pinion"][0]["distance_mm"]
    nearest=next(iter(gap["near"]),None)
    if not volume:
        assert nearest is not None and nearest.get("exact",True) and abs(nearest["distance_mm"]-distance)<1e-8, gap
    return {"phase_deg":angle,"wheel_bias_deg":output_bias,"distance_mm":distance,"overlap_mm3":volume,
            "nearest":nearest,"interference":inter,"overlaps":gap["overlaps"]}


def run(source, output, z1, z2, jobs):
    pitch, ratio=360/z1,z1/z2
    rows={}
    def save():
        report["samples"]=sorted(rows.values(),key=lambda x:x["phase_deg"])
        output.write_text(json.dumps(report,indent=2))
    report={"source_sha256":hashlib.sha256(source.read_bytes()).hexdigest(),"source":source.name,
            "host":subprocess.check_output(["solidcraft-cli","--version"],text=True).strip(),
            "zero_bias_sweep_complete":False,"clearance_tolerance_mm":1e-6,"minimum_overlap_mm3":1e-8,
            "contact_validated":False}
    with concurrent.futures.ThreadPoolExecutor(max_workers=jobs) as pool:
        def batch(angles):
            todo={pool.submit(measure,source,x,0,ratio):x for x in set(angles) if x not in rows}
            for f in concurrent.futures.as_completed(todo):
                x=todo[f]
                try:
                    rows[x]=f.result()
                except (AssertionError, RuntimeError, subprocess.SubprocessError) as error:
                    report["failure"]={"phase_deg":x,"error":str(error)}
                    save()
                    raise
                save()
                assert not rows[x]["overlap_mm3"] and not rows[x]["interference"]["interferences"],rows[x]
        batch([pitch*i/4 for i in range(5)])
        for div in (8,16):
            x=min(rows,key=lambda p:rows[p]["distance_mm"])%pitch
            batch([(x+sign*pitch/div)%pitch for sign in [-1,1]])
    worst=min(rows.values(),key=lambda row:row["distance_mm"])
    n=worst["nearest"]
    items=[{"type":"face","body":part,"point":n[key]} for part,key in [("Pinion","from"),("Wheel","to")]]
    _,sel,detail=native(source,[*place(worst["phase_deg"],0,ratio),op("select.set",items=items),op("selection.get",detail=True)])
    report.update(worst_phase_deg=worst["phase_deg"],worst_pair=detail,worst_distance_mm=worst["distance_mm"],zero_bias_sweep_complete=True)
    save()


if __name__=="__main__":
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("design",type=Path)
    p.add_argument("result",type=Path)
    p.add_argument("--teeth",nargs=2,type=int,default=[20,40])
    p.add_argument("--jobs",type=int,default=2)
    a=p.parse_args()
    if a.result.exists():p.error("choose a new report path")
    run(a.design.resolve(),a.result,*a.teeth,a.jobs)
