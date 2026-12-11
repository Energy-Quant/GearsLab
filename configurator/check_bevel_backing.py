#!/usr/bin/env python3
"""Measure root-normal material in reopened GearLab solids.

Uses native SolidCraft poses, shell counts and point classification. For
independent line/B-rep intersections, exports the reopened design to STEP
and uses OCP (the cadquery-ocp package). Results are sampled.
"""

import argparse
import json
import math
import os
from pathlib import Path
import tempfile
import zipfile

from OCP.BRepGProp import BRepGProp
from OCP.GProp import GProp_GProps
from OCP.IntCurvesFace import IntCurvesFace_ShapeIntersector
from OCP.STEPControl import STEPControl_Reader
from OCP.TopAbs import TopAbs_SOLID
from OCP.TopExp import TopExp_Explorer
from OCP.gp import gp_Dir, gp_Lin, gp_Pnt

from check_host import isolated_env
from check_mate import run, step


MEMBERS = ("Pinion", "Wheel")


def world(pose, local, vector=False):
    return tuple(
        sum(pose[i][j] * local[i] for i in range(3)) + (0 if vector else pose[3][j])
        for j in range(3)
    )


def dot(a, b):
    return sum(x * y for x, y in zip(a, b))


def cross(a, b):
    return tuple(a[(i + 1) % 3] * b[(i + 2) % 3] - a[(i + 2) % 3] * b[(i + 1) % 3]
                 for i in range(3))


def model_report(source):
    with zipfile.ZipFile(source) as archive:
        data = json.loads(archive.read("plugins/gearlab-configurator/data.json"))
    return data.get("document", data)


def reference(inp):
    teeth = inp["teeth"]
    sigma = math.radians(inp["shaft_angle_deg"])
    delta1 = math.atan2(math.sin(sigma), teeth[1] / teeth[0] + math.cos(sigma))
    angles = (delta1, sigma - delta1)
    re = teeth[0] * inp["outer_module_mm"] / (2 * math.sin(delta1))
    mean = re - inp["face_width_mm"] / 2
    offset = inp.get("axis_offset_mm", 0)
    k = teeth[0] / teeth[1]
    d1 = k * offset * (math.cos(sigma) + k) / (1 + 2 * k * math.cos(sigma) + k * k)
    offsets = (d1, offset - d1)
    mt = max(
        2 * math.hypot(mean * math.sin(d), e) / z
        for d, e, z in zip(angles, offsets, teeth)
    )
    module = mt if offset else mt * math.cos(math.radians(inp.get("trace_angle_deg", 0)))
    return re, angles, offsets, max(3, 3.5 * module)


def read_step(scratch, source, tag):
    output = scratch / f"{tag}.step"
    tree, measured, *faces = run(
        scratch, tag, [step("component.list"), step("inspect.measure", bodies=list(MEMBERS)),
                       *(step("model.faces", body=member) for member in MEMBERS)],
        "--in", source, "--out", output,
    )
    bodies = {body["name"]: body for body in measured["bodies"]}
    poses = {
        comp["name"]: comp["occurrences"][0]["transform"] for comp in tree["components"]
        if comp["name"] in MEMBERS and len(comp["occurrences"]) == 1
    }
    reader = STEPControl_Reader()
    assert reader.ReadFile(str(output)).name == "IFSelect_RetDone", output
    assert reader.TransferRoots() > 0, output
    solids = {}
    explorer = TopExp_Explorer(reader.OneShape(), TopAbs_SOLID)
    while explorer.More():
        solid = explorer.Current()
        props = GProp_GProps()
        BRepGProp.VolumeProperties_s(solid, props)
        center = props.CentreOfMass().Coord()
        # Attached assemblies can contain fixture and shaft solids as well.
        matches = [
            member for member in MEMBERS
            if math.isclose(props.Mass(), bodies[member]["volume_mm3"], rel_tol=1e-3)
            and math.dist(center, bodies[member]["center_of_mass"]) < 0.02
        ]
        if not matches:
            explorer.Next()
            continue
        member, = matches
        assert member not in solids, (member, "multiple STEP solids")
        native = bodies[member]
        assert native["closed"] and native["kernel"]["shells"] == 1, native
        solid_query = IntCurvesFace_ShapeIntersector()
        solid_query.Load(solid, 1e-7)
        solids[member] = solid_query
        explorer.Next()
    assert set(solids) == set(poses) == set(MEMBERS)
    return solids, poses, dict(zip(MEMBERS, faces))


def normal_ray(pose, delta, screw, u, angle):
    s, c = math.sin(delta), math.cos(delta)
    r = math.hypot(u * s, screw)
    slope = u * s * s / (r * c)
    length = math.hypot(1, slope)
    cos, sin = math.cos(angle), math.sin(angle)
    return (
        world(pose, (r * cos, r * sin, u * c)),
        world(pose, (-cos / length, -sin / length, slope / length), vector=True),
    )


def intersections(query, ray, low, high):
    point, inward = ray
    query.Perform(gp_Lin(gp_Pnt(*point), gp_Dir(*inward)), low, high)
    assert query.IsDone()
    hits = []
    for value in sorted(query.WParameter(i) for i in range(1, query.NbPnt() + 1)):
        if not hits or abs(hits[-1] - value) > 2e-5:
            hits.append(value)
    return hits


def on_ray(ray, depth):
    point, direction = ray
    return tuple(x + depth * d for x, d in zip(point, direction))


def check(source, baseline, stations, rays_per_pitch):
    stored = model_report(source)
    inp = stored["input"]
    module = inp["outer_module_mm"]
    span = inp["face_width_mm"]
    re, deltas, offsets, required = reference(inp)
    report = {"model": str(source), "required_mm": required, "members": {}}
    with tempfile.TemporaryDirectory(prefix="gearlab-bevel-backing-") as work:
        scratch = Path(work)
        os.environ.update(isolated_env(scratch))
        shapes, poses, faces = read_step(scratch, source, "candidate")
        a, b = (poses[member] for member in MEMBERS)
        common = cross(a[2][:3], b[2][:3])
        axis_offset = dot(tuple(v - u for u, v in zip(a[3], b[3])), common) / math.hypot(*common)
        assert math.isclose(axis_offset, inp.get("axis_offset_mm", 0), abs_tol=1e-7), axis_offset
        report["signed_axis_offset_mm"] = axis_offset
        if baseline:
            old_shapes, old_poses, _ = read_step(scratch, baseline, "baseline")
        probes = []
        for i, member in enumerate(MEMBERS):
            member_report = {
                "stations": [],
                "max_active_surface_delta_mm": 0. if baseline else None,
                "step_seam_retries": 0,
            }
            report["members"][member] = member_report
            pose = poses[member]
            # The external, coaxial back face is obtained from the reopened B-rep.
            axis = pose[2][:3]
            rear_faces = [
                dot(tuple(x - y for x, y in zip(face["point"], pose[3])), axis)
                for face in faces[member]["faces"]
                if face["surface_type"] == "plane" and face["exact"]
                and dot(face["plane_normal"], axis) > 1 - 1e-8
            ]
            rear = max(rear_faces)
            member_report["native_back_face_z_mm"] = rear
            computed = stored["root_backing"]["members"][i]
            assert computed["member"] == member
            assert math.isclose(computed["minimum_required_mm"], required, abs_tol=1e-9)
            assert math.isclose(computed["back_seat_z_mm"], rear, abs_tol=1e-5)
            tooth_count = inp["teeth"][i]
            pitch = 2 * math.pi / tooth_count
            fraction_groups = (0, tooth_count // 3, 2 * tooth_count // 3)
            minimum = math.inf
            worst_ray = None
            worst_root = None
            min_axial = math.inf
            # The end intersectors themselves are free surfaces. At each end
            # use two closely spaced inboard cuts as well as the interior grid.
            inset = min(0.005, span / 100)
            us = [re - span + inset, re - span + 4 * inset]
            us.extend(re - span + span * j / (stations - 1) for j in range(1, stations - 1))
            us.extend((re - 4 * inset, re - inset))
            for u in us:
                row = []
                for group in fraction_groups:
                    hits = []
                    for j in range(rays_per_pitch):
                        seed = pitch * (group + (j + 0.37) / rays_per_pitch)
                        # The STEP kernel can miss an intersection on a spline
                        # seam at an exact angle. Retry on either side while
                        # keeping the same meridian and azimuth neighborhood.
                        for delta_angle in (0., -0.0001, 0.0001):
                            angle = seed + delta_angle
                            ray = normal_ray(pose, deltas[i], offsets[i], u, angle)
                            values = intersections(shapes[member], ray, -2 * module, 2 * re + required)
                            if len(values) < 2:
                                continue
                            if baseline:
                                old_ray = normal_ray(old_poses[member], deltas[i], offsets[i], u, angle)
                                old_values = intersections(old_shapes[member], old_ray, -2 * module, 2 * re)
                                if len(old_values) < 2:
                                    continue
                            break
                        else:
                            raise AssertionError((member, u, seed, "could not intersect the reconstructed STEP shell"))
                        member_report["step_seam_retries"] += int(delta_angle != 0.)
                        if baseline:
                            diff = abs(values[0] - old_values[0])
                            member_report["max_active_surface_delta_mm"] = max(
                                member_report["max_active_surface_delta_mm"], diff
                            )
                            assert diff <= 5e-5, (member, "active surface changed", u, angle, diff)
                        hits.append((values[0], values[1] - values[0], ray))
                    deepest = max(hit[0] for hit in hits)
                    assert deepest > 0.55 * module, (member, "gap floor not found", u, deepest)
                    roots = [hit for hit in hits if deepest - hit[0] < 0.12 * module]
                    floor, ligament, ray = min(roots, key=lambda hit: hit[1])
                    assert ligament >= required - 2e-5, (member, u, floor, ligament, required)
                    row.append(ligament)
                    if ligament < minimum:
                        minimum, worst_root, worst_ray = ligament, floor, ray
                    for root, _, root_ray in roots:
                        z = dot(tuple(x - y for x, y in zip(on_ray(root_ray, root), pose[3])), axis)
                        min_axial = min(min_axial, rear - z)
                member_report["stations"].append({"cone_distance_mm": u, "ray_lengths_mm": row})
            assert min_axial >= required - 2e-5, (member, "back plane too close", min_axial)
            member_report["minimum_sampled_ligament_mm"] = minimum
            member_report["minimum_sampled_axial_back_distance_mm"] = min_axial
            native_depths = [-0.002, 0.002, *(required * i / 16 for i in range(1, 17)), minimum + 0.002]
            probes.append(step("inspect.classify_points", body=member,
                               points=[on_ray(worst_ray, worst_root + d) for d in native_depths]))
        for member, native in zip(MEMBERS, run(scratch, "native_witnesses", probes, "--in", source)):
            classes = [result["class"] for result in native["results"]]
            assert classes == ["outside", *["inside"] * 17, "outside"], (member, classes)
            report["members"][member]["minimum_ray_native_check"] = classes
    return report


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("model", type=Path)
    parser.add_argument("--baseline", type=Path,
                        help="Saved original solid for a pointwise active-flank comparison.")
    parser.add_argument("--stations", type=int, default=17)
    parser.add_argument("--rays-per-pitch", type=int, default=18)
    args = parser.parse_args()
    if args.stations < 3 or args.rays_per_pitch < 8:
        parser.error("Use at least three stations and eight rays per pitch.")
    print(json.dumps(check(args.model.resolve(strict=True),
                           args.baseline.resolve(strict=True) if args.baseline else None,
                           args.stations, args.rays_per_pitch), indent=2))
