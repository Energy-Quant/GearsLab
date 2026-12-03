"""Measure both ends on reopened native B-rep edges; not a contact or load rating."""
import argparse
import json
import math
from pathlib import Path
import tempfile

from check_mate import run, step


def check(source, teeth, module, width, sigma, coefficients):
    sigma = math.radians(sigma)
    delta1 = math.atan2(math.sin(sigma), teeth[1]/teeth[0]+math.cos(sigma))
    distance = module*teeth[0]/(2*math.sin(delta1))
    rows = []
    with tempfile.TemporaryDirectory(prefix="gearlab-bevel-ends-") as scratch:
        p, w, tree, moved, joints = run(Path(scratch), "measure", [
            step("model.edges", body="Pinion"), step("model.edges", body="Wheel"),
            step("component.list"), step("joint.drive", joint="Pinion shaft", value=9), step("joint.list"),
        ], "--in", source)
        assert moved["moved"] and not joints["errors"] and not joints["conflicts"]
        driven, = [j for j in joints["joints"] if j["name"] == "Wheel shaft"]
        assert abs(driven["values"][0]["value"] + 9*teeth[0]/teeth[1]) < 1e-7
        for idx,(name,edges,d) in enumerate([("Pinion",p,delta1),("Wheel",w,sigma-delta1)]):
            mat, = [o["transform"] for comp in tree["components"] if comp["name"] == name for o in comp["occurrences"]]
            h = module*coefficients[idx]
            ends = {}
            for scale,tag in [(1,"heel"),(1-width/distance,"toe")]:
                r_exp = scale*(distance*math.sin(d)+h*math.cos(d))
                z_exp = scale*(distance*math.cos(d)-h*math.sin(d))
                rz = []
                for edge in edges["edges"]:
                    for key in ("start","end"):
                        world = [a-b for a,b in zip(edge[key],mat[3][:3])]
                        x,y,z = [sum(a*b for a,b in zip(world,axis[:3])) for axis in mat[:3]]
                        r=math.hypot(x,y)
                        if abs(r*math.sin(d)+z*math.cos(d)-scale*distance)<0.001:
                            rz.append((r,z))
                actual=max(rz)
                assert abs(actual[0]-r_exp)<0.001 and abs(actual[1]-z_exp)<0.001,(name,tag,actual,(r_exp,z_exp))
                ends[tag]={"tip_diameter_mm":2*actual[0],"tip_axial_mm":actual[1]}
            rows.append({"part":name,**ends})
    return rows


if __name__ == "__main__":
    a=argparse.ArgumentParser(description=__doc__)
    a.add_argument("design",type=Path)
    a.add_argument("--teeth",type=int,nargs=2,default=[20,40])
    a.add_argument("--module",type=float,default=3)
    a.add_argument("--width",type=float,default=20)
    a.add_argument("--shaft-angle",type=float,default=90)
    a.add_argument("--coefficients",type=float,nargs=2,default=[1,1])
    args=a.parse_args()
    print(json.dumps(check(args.design.resolve(),args.teeth,args.module,args.width,args.shaft_angle,args.coefficients),indent=2))
