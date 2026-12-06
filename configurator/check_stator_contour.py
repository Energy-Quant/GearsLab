"""Check G1 continuity on the actual cylindrical faces of a saved GearLab housing."""
import argparse
import cmath
import json
import math
import tempfile
from collections import defaultdict
from pathlib import Path

from check_mate import run, step


def inner_contour(faces, edges):
    cylinders = {f["name"]: f["cylinder"] for f in faces if f["surface_type"] == "cylinder"}
    outer = max(cylinders.values(), key=lambda c: math.hypot(*c["origin"][:2]) + c["radius"])
    z = max(e["start"][2] for e in edges)
    adjacency = defaultdict(list)
    arcs = []
    for edge in edges:
        start, end = edge["start"], edge["end"]
        if max(abs(start[2] - z), abs(end[2] - z)) > 1e-6:
            continue
        # The top rim is trimmed exact cylinders. Edge "mid" in the host can be
        # a chord midpoint rather than a point on the circle; use the support face.
        cylinder, = (cylinders[k] for k in edge["name"].split("|") if k in cylinders)
        if cylinder is outer:
            continue
        center = complex(*cylinder["origin"][:2])
        radius = cylinder["radius"]
        a, b = complex(*start[:2]), complex(*end[:2])
        u, v = a - center, b - center
        assert abs(abs(u) - radius) < 1e-6 and abs(abs(v) - radius) < 1e-6
        ccw = cmath.phase(v / u) % math.tau
        sweep = min((ccw, ccw - math.tau), key=lambda t: abs(abs(t) * radius - edge["length"]))
        assert 1e-8 < abs(sweep) < math.tau - 1e-8
        direction = math.copysign(1, sweep)
        first, last = ((round(w.real, 6), round(w.imag, 6)) for w in (a, b))
        adjacency[first].append((last, 1j * direction * u / abs(u)))
        adjacency[last].append((first, -1j * direction * v / abs(v)))
        arcs.append({"center": [center.real, center.imag], "radius": radius,
                     "start": cmath.phase(u), "sweep": sweep})

    assert adjacency and all(len(pair) == 2 for pair in adjacency.values()), "open/branched inner rim"
    seen, todo = set(), [next(iter(adjacency))]
    while todo:
        point = todo.pop()
        if point not in seen:
            seen.add(point)
            todo.extend(neighbor for neighbor, _ in adjacency[point])
    assert len(seen) == len(adjacency), "multiple inner loops"
    # Vectors point away from the common vertex. A smooth join has opposite
    # vectors; simply comparing the two unoriented normals would miss a cusp.
    errors = [abs(math.degrees(cmath.phase(-u / v))) for (_, u), (_, v) in adjacency.values()]
    return {"arcs": arcs, "join_count": len(errors), "max_tangent_jump_deg": max(errors)}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("model", type=Path)
    parser.add_argument("--report", type=Path, help="new JSON file, including trimmed arc geometry")
    args = parser.parse_args()
    if not __debug__:
        parser.error("this check requires assertions")
    with tempfile.TemporaryDirectory(prefix="gearlab-rim-") as folder:
        faces, edges = run(Path(folder), "stator-rim", [
            step("model.faces", body="Stator"), step("model.edges", body="Stator"),
        ], "--in", args.model.resolve(strict=True))
    result = inner_contour(faces["faces"], edges["edges"])
    print(f"{result['join_count']} joins, max tangent jump {result['max_tangent_jump_deg']:.8g} deg")
    assert result["max_tangent_jump_deg"] < 1e-5, "sharp corner on the stator bore"
    if args.report:
        with args.report.open("x", encoding="utf-8") as output:
            json.dump(result, output, allow_nan=False, indent=2)
            output.write("\n")
