//! Seating adds a signed planar contact to an already resolved shaft line.
use super::*;
use std::collections::BTreeMap;

const PICK_FACE: Message = (
    "Выберите плоский торец, буртик или круглую кромку на выбранном валу.",
    "Pick a planar end, shoulder or round rim on a selected shaft.",
);
const PICK_RIM: Message = (
    "Цилиндрическая грань задаёт ось. Для упора выберите её круглую кромку, торец или буртик.",
    "The cylindrical face defines the axis. For the seat, pick its round rim, end face or shoulder.",
);
const FOREIGN: Message = (
    "Упор должен принадлежать цилиндрической базе выбранного вала.",
    "The seat must belong to a selected shaft's cylindrical reference.",
);
const NOT_INCIDENT: Message = (
    "Упор не соединён с выбранным цилиндром через соосные кромки. Выберите торец или буртик этого вала.",
    "The seat is not connected to the selected cylinder through coaxial rims. Pick an end or shoulder of that shaft.",
);
const NORMAL: Message = (
    "Для упора нужна точная плоскость с наружной нормалью вдоль оси выбранного вала.",
    "The seat needs an exact plane with an outward normal along the selected shaft axis.",
);
const AMBIGUOUS: Message = (
    "Упор неоднозначен. Выберите одну круглую кромку, принадлежащую только нужному валу.",
    "The seat is ambiguous. Pick one round rim belonging only to the intended shaft.",
);
const REPEATED: Message = (
    "На один вал можно выбрать только один упор. Выберите торец или буртик отдельно от базы оси.",
    "Each shaft can have one seat. Pick an end or shoulder separate from the axis reference.",
);
const NO_CONTACT: Message = (
    "У этой детали нет подходящей плоской контактной грани. Уберите упор для этого вала.",
    "This member has no suitable planar contact face. Clear the seat for this shaft.",
);
const RANGE: Message = (
    "Не удалось определить две разные расчётные плоскости контакта детали.",
    "The two designed contact planes of the member could not be determined.",
);

pub(super) fn error(msg: Message) -> PluginError {
    field(invalid(
        "seat_picks",
        localized(crate::i18n::current(), msg),
    ))
}

pub(super) fn incompatible() -> PluginError {
    error((
        "Выбранные упоры или точки не совпадают с расчётным положением деталей. Измените выбор, чтобы сохранить зацепление.",
        "The selected seats or points do not fit the designed member positions. Change the picks to preserve the mesh.",
    ))
}

pub(super) fn is_pick(pick: &Value) -> bool {
    matches!(
        identity(pick),
        Some(PickIdentity::Face(body, _) | PickIdentity::Edge(body, _)) if !body.trim().is_empty()
    )
}

pub(super) fn picks(v: &Value) -> Result<&[Value]> {
    let Some(value) = v.get("seat_picks") else {
        return Ok(&[]);
    };
    let picks = value
        .as_array()
        .filter(|picks| picks.len() <= 2)
        .ok_or_else(|| error(("Выберите не более двух упоров.", "Pick up to two seats.")))?;
    if !picks.iter().all(is_pick) {
        return Err(error(PICK_FACE));
    }
    Ok(picks)
}

pub(super) struct Contact {
    pub(super) point: V,
    pub(super) normal: V,
    range: [f64; 2],
    pub(super) wall: String,
    pub(super) end: String,
}

impl Contact {
    pub(super) fn local_face(&self, shaft: Shaft, mapped_axis: V) -> V {
        let i = usize::from(dot(mapped_axis, self.normal) < 0.);
        add(shaft.point, scale(shaft.axis, self.range[i]))
    }
}

#[derive(Clone, Copy)]
struct Rim<'a> {
    edge: u64,
    wall: &'a str,
    end: &'a str,
    normal: V,
    shaft: Shaft,
}

impl Rim<'_> {
    fn coaxial(self, shaft: Shaft) -> bool {
        len(cross(self.shaft.axis, shaft.axis)) < ANG
            && len(perp(sub(self.shaft.point, shaft.point), shaft.axis)) < MM
    }
}

struct Topology<'a> {
    faces: &'a [Value],
    edges: &'a [Value],
    rims: Vec<Rim<'a>>,
}

fn indexed(rows: &[Value], index: u64) -> Result<&Value> {
    let mut found = rows
        .iter()
        .filter(|item| item["index"].as_u64() == Some(index));
    found
        .next()
        .filter(|_| found.next().is_none())
        .ok_or_else(|| error(PICK_FACE))
}

fn edge_faces(name: &str) -> Option<(&str, &str)> {
    // The host appends ~1, ~2, … when several edges share an incident face pair.
    let pair = name
        .rsplit_once('~')
        .filter(|(_, suffix)| suffix.parse::<usize>().is_ok())
        .map_or(name, |(pair, _)| pair);
    let (a, b) = pair.split_once('|')?;
    (!a.is_empty() && !b.is_empty() && a != b && !b.contains('|')).then_some((a, b))
}

fn rim<'a>(edge: &Value, wall: &'a Value, end: &'a Value) -> Option<Rim<'a>> {
    let cyl = &wall["cylinder"];
    let origin = vec3(&cyl["origin"]).ok()?;
    let axis = unit(vec3(&cyl["axis"]).ok()?).ok()?;
    // model.faces calls this the outward unit normal. A native circle snap instead
    // uses the direction away from its cylinder, which can disagree at a shoulder.
    let normal = unit(vec3(&end["plane_normal"]).ok()?).ok()?;
    if len(cross(axis, normal)) >= ANG {
        return None;
    }
    let surface_point = vec3(&end["point"]).ok()?;
    let point = add(
        origin,
        scale(
            axis,
            dot(sub(surface_point, origin), normal) / dot(axis, normal),
        ),
    );
    let radius = cyl["radius"]
        .as_f64()
        .filter(|r| r.is_finite() && *r > MM)?;
    // The intersection of these analytic faces is a coaxial circle. Check that
    // the edge samples actually lie on it, including at the selected axial station.
    if edge["length"]
        .as_f64()
        .is_none_or(|length| !length.is_finite() || length <= MM)
        || ["start", "mid", "end"].iter().any(|key| {
            vec3(&edge[*key]).map_or(true, |p| {
                let d = sub(p, point);
                dot(d, axis).abs() >= MM || (len(perp(d, axis)) - radius).abs() >= MM
            })
        })
    {
        return None;
    }
    Some(Rim {
        edge: edge["index"].as_u64()?,
        wall: wall["name"].as_str()?,
        end: end["name"].as_str()?,
        normal,
        shaft: Shaft { point, axis },
    })
}

impl<'a> Topology<'a> {
    fn new(faces: &'a [Value], edges: &'a [Value]) -> Self {
        let mut named = BTreeMap::new();
        for face in faces {
            if let Some(name) = pick_text(face, "name") {
                named
                    .entry(name)
                    .and_modify(|f| *f = None)
                    .or_insert(Some(face));
            }
        }
        let rims = edges
            .iter()
            .filter_map(|edge| {
                let (a, b) = edge_faces(pick_text(edge, "name")?)?;
                let a = named.get(a).copied().flatten()?;
                let b = named.get(b).copied().flatten()?;
                if a["exact"] != true || b["exact"] != true {
                    return None;
                }
                match (a["surface_type"].as_str()?, b["surface_type"].as_str()?) {
                    ("cylinder", "plane") => rim(edge, a, b),
                    ("plane", "cylinder") => rim(edge, b, a),
                    _ => None,
                }
            })
            .collect();
        Self { faces, edges, rims }
    }

    fn selected_rims(&self, pick: PickIdentity<'_>) -> Result<Vec<Rim<'a>>> {
        let candidates: Vec<_> = match pick {
            PickIdentity::Face(_, index) => {
                let face = indexed(self.faces, index)?;
                if face["surface_type"] == "cylinder" {
                    return Err(error(PICK_RIM));
                }
                if face["exact"] != true
                    || face["surface_type"] != "plane"
                    || vec3(&face["plane_normal"]).and_then(unit).is_err()
                {
                    return Err(error(NORMAL));
                }
                let end = pick_text(face, "name").ok_or_else(|| error(PICK_FACE))?;
                if self.faces.iter().filter(|f| f["name"] == end).count() != 1 {
                    return Err(error(AMBIGUOUS));
                }
                self.rims.iter().copied().filter(|r| r.end == end).collect()
            }
            PickIdentity::Edge(_, index) => {
                let edge = indexed(self.edges, index)?;
                let name = pick_text(edge, "name").ok_or_else(|| error(PICK_FACE))?;
                if self.edges.iter().filter(|e| e["name"] == name).count() != 1 {
                    return Err(error(AMBIGUOUS));
                }
                self.rims
                    .iter()
                    .copied()
                    .filter(|r| r.edge == index)
                    .collect()
            }
            _ => return Err(error(PICK_FACE)),
        };
        if candidates.is_empty() {
            return Err(error(NOT_INCIDENT));
        }
        Ok(candidates)
    }

    fn for_shaft(&self, candidates: &[Rim<'a>], datum: &Datum) -> Result<Option<Rim<'a>>> {
        let Some(wall) = datum.snap["circle"].as_str() else {
            return Ok(None);
        };
        let mut walls = BTreeSet::from([wall]);
        let mut ends = BTreeSet::new();
        loop {
            let size = walls.len() + ends.len();
            for r in self.rims.iter().filter(|r| r.coaxial(datum.shaft)) {
                if walls.contains(r.wall) || ends.contains(r.end) {
                    walls.insert(r.wall);
                    ends.insert(r.end);
                }
            }
            if walls.len() + ends.len() == size {
                break;
            }
        }
        let connected = candidates
            .iter()
            .copied()
            .filter(|r| walls.contains(r.wall) && r.coaxial(datum.shaft));
        if let Some(direct) = connected.clone().find(|r| r.wall == wall) {
            return Ok(Some(direct));
        }
        let mut connected = connected;
        let found = connected.next();
        if let Some(first) = found
            && connected.any(|r| {
                r.wall != first.wall
                    || r.end != first.end
                    || len(sub(r.shaft.point, first.shaft.point)) >= MM
            })
        {
            return Err(error(AMBIGUOUS));
        }
        Ok(found)
    }
}

fn assign<'a>(
    graph: &Topology<'a>,
    selected: PickIdentity<'_>,
    body: &str,
    pick: &Value,
    datums: &[Datum],
) -> Result<(usize, Rim<'a>)> {
    let candidates = graph.selected_rims(selected)?;
    let mut found = None;
    for (i, datum) in datums
        .iter()
        .enumerate()
        .filter(|(_, d)| d.snap["body"] == body)
    {
        if let Some(rim) = graph.for_shaft(&candidates, datum)? {
            if found.replace((i, rim)).is_some() {
                return Err(error(AMBIGUOUS));
            }
        }
    }
    let (i, rim) = found.ok_or_else(|| error(NOT_INCIDENT))?;
    let datum = &datums[i];
    let path = if datum.owner == 0 {
        json!([])
    } else {
        json!([datum.owner])
    };
    if pick.get("path").is_some_and(|p| *p != path)
        || pick
            .get("occurrence")
            .is_some_and(|id| id.as_u64() != Some(datum.owner))
    {
        return Err(error(FOREIGN));
    }
    if datum.snap["end"] == rim.end {
        return Err(error(REPEATED));
    }
    Ok((i, rim))
}

pub(super) fn resolve(
    picks: &[Value],
    datums: &[Datum],
    ranges: &[Option<[f64; 2]>],
) -> Result<Vec<Option<Contact>>> {
    if ranges.len() != datums.len() {
        return Err(error(RANGE));
    }
    let mut selected = BTreeSet::new();
    let mut contacts: Vec<_> = datums.iter().map(|_| None).collect();
    let mut geometry = BTreeMap::new();
    for pick in picks {
        let id = identity(pick).ok_or_else(|| error(PICK_FACE))?;
        let (PickIdentity::Face(body, _) | PickIdentity::Edge(body, _)) = id else {
            return Err(error(PICK_FACE));
        };
        if !selected.insert(id) {
            return Err(error(REPEATED));
        }
        if !datums.iter().any(|d| d.snap["body"] == body) {
            return Err(error(FOREIGN));
        }
        if !geometry.contains_key(body) {
            let face_reply = host("model.faces", json!({"body":body}))?;
            let edge_reply = host("model.edges", json!({"body":body}))?;
            geometry.insert(body, (face_reply, edge_reply));
        }
        let (faces, edges) = &geometry[body];
        let graph = Topology::new(
            list(faces, "faces").map_err(|_| error(PICK_FACE))?,
            list(edges, "edges").map_err(|_| error(PICK_FACE))?,
        );
        let (i, rim) = assign(&graph, id, body, pick, datums)?;
        if contacts[i].is_some() {
            return Err(error(REPEATED));
        }
        let range = ranges[i].ok_or_else(|| error(NO_CONTACT))?;
        if !range.iter().all(|n| n.is_finite()) || range[1] - range[0] <= MM {
            return Err(error(RANGE));
        }
        // Project the station onto the original datum line so seating never moves that line.
        let shaft = datums[i].shaft;
        let point = add(
            shaft.point,
            scale(
                shaft.axis,
                dot(sub(rim.shaft.point, shaft.point), rim.normal) / dot(shaft.axis, rim.normal),
            ),
        );
        contacts[i] = Some(Contact {
            point,
            normal: rim.normal,
            range,
            wall: rim.wall.to_owned(),
            end: rim.end.to_owned(),
        });
    }
    Ok(contacts)
}

#[cfg(test)]
mod tests {
    use super::*;

    const Z: V = [0., 0., 1.];

    fn shaft(point: V, axis: V) -> Shaft {
        Shaft { point, axis }
    }

    fn datum(point: V, axis: V, body: &str, wall: &str) -> Datum {
        Datum {
            shaft: shaft(point, axis),
            station: false,
            owner: 0,
            snap: json!({"body":body,"circle":wall,"occurrence":0}),
        }
    }

    fn contact(point: V, normal: V, range: [f64; 2]) -> Contact {
        Contact {
            point,
            normal,
            range,
            wall: "wall".into(),
            end: "end".into(),
        }
    }

    fn close(a: V, b: V) {
        assert!(len(sub(a, b)) < MM, "{a:?} != {b:?}");
    }

    #[test]
    fn reversed_face_on_tilted_single_axis_seats_the_gear_outward() {
        let tilt = unit([1., 2., -3.]).unwrap();
        let outward = scale(tilt, -1.);
        let at = [5., 7., 8.];
        let axis_base = add(at, scale(tilt, 19.));
        let local = [shaft([2., 3., 5.], scale(Z, 4.))];
        let target = [datum(axis_base, tilt, "Shaft", "wall")];
        let seats = [Some(contact(at, outward, [-2., 5.]))];
        let frame = register_with_seats(&local, &target, &seats).unwrap();
        let mapped_z = transform(frame, Z, false);
        close(mapped_z, outward);
        close(transform(frame, [2., 3., 3.], true), at);
        close(
            transform(frame, [2., 3., 10.], true),
            add(at, scale(outward, 7.)),
        );
        close(
            cross(
                transform(frame, [1., 0., 0.], false),
                transform(frame, [0., 1., 0.], false),
            ),
            mapped_z,
        );
    }

    #[test]
    fn parallel_secondary_seat_can_anchor_the_entire_pair_and_conflicts_are_rejected() {
        let local = [shaft([0.; 3], Z), shaft([40., 0., 0.], Z)];
        let tilt = unit([0., 3., 4.]).unwrap();
        let start = [8., 2., 5.];
        let next = add(start, [40., 0., 0.]);
        let at = add(next, scale(tilt, 12.));
        let target = [
            datum(start, tilt, "A", "wall"),
            datum(next, scale(tilt, -1.), "B", "wall"),
        ];
        let mut seats = [None, Some(contact(at, scale(tilt, -1.), [0., 7.]))];
        let frame = register_with_seats(&local, &target, &seats).unwrap();
        close(transform(frame, [40., 0., 7.], true), at);
        close(transform(frame, [0., 0., 7.], true), sub(at, [40., 0., 0.]));
        close(
            transform(frame, [40., 0., 0.], true),
            add(at, scale(tilt, -7.)),
        );
        seats[0] = Some(contact(start, tilt, [0., 7.]));
        assert!(register_with_seats(&local, &target, &seats).is_err());
    }

    #[test]
    fn nonparallel_seat_can_validate_the_unique_position_but_cannot_slide_it() {
        let x = [1., 0., 0.];
        let local = [shaft([0.; 3], Z), shaft([0.; 3], x)];
        let meet = [6., 7., 8.];
        let target = [datum(meet, x, "A", "wall"), datum(meet, Z, "B", "wall")];
        let mut seats = [None, Some(contact(add(meet, scale(Z, 5.)), Z, [5., 11.]))];
        let m = register_with_seats(&local, &target, &seats).unwrap();
        close(transform(m, [0.; 3], true), meet);
        seats[1].as_mut().unwrap().point = add(meet, scale(Z, 6.));
        assert!(register_with_seats(&local, &target, &seats).is_err());
    }

    // One annular shoulder has a rim on each diameter. A second shaft shares
    // the compound body but has its own wall, cap and axis.
    #[test]
    fn face_and_either_rim_of_annular_shoulder_resolve_only_the_connected_role() {
        let faces = [
            cylinder(0, "F3:side", [0.; 3], 8.),
            plane(1, "F3:top", [7., 0., 4.]),
            cylinder(3, "F4:side", [0., 0., 4.], 5.),
            plane(4, "F4:top", [0., 0., 13.]),
            cylinder(5, "F5:side", [40., 0., 0.], 2.),
            plane(6, "F5:top", [40., 0., 4.]),
        ];
        let edges = [
            edge(2, "F3:side|F3:top", 0., 4., 8.),
            edge(3, "F3:top|F4:side", 0., 4., 5.),
            edge(5, "F4:side|F4:top", 0., 13., 5.),
            edge(6, "F5:side|F5:top", 40., 4., 2.),
        ];
        let graph = Topology::new(&faces, &edges);
        let mut datums = [
            datum([40., 0., 0.], Z, "Compound", "F5:side"),
            datum([0.; 3], Z, "Compound", "F3:side"),
        ];
        for (pick, wall) in [
            (
                json!({"type":"face","body":"Compound","index":1}),
                "F3:side",
            ),
            (
                json!({"type":"edge","body":"Compound","index":2}),
                "F3:side",
            ),
            (
                json!({"type":"edge","body":"Compound","index":3}),
                "F4:side",
            ),
        ] {
            let (role, rim) =
                assign(&graph, identity(&pick).unwrap(), "Compound", &pick, &datums).unwrap();
            assert_eq!(role, 1);
            assert_eq!(rim.end, "F3:top");
            assert_eq!(rim.wall, wall);
            assert_eq!(rim.normal, Z);
            close(rim.shaft.point, [0., 0., 4.]);
        }
        let pick = json!({"type":"face","body":"Compound","index":4});
        assert!(assign(&graph, identity(&pick).unwrap(), "Compound", &pick, &datums).is_ok());
        datums[1].snap["circle"] = json!("disconnected");
        assert!(assign(&graph, identity(&pick).unwrap(), "Compound", &pick, &datums).is_err());
        let attachment = Attachment {
            frame: IDENTITY,
            datums: datums.into(),
        };
        assert_eq!(attachment.role_bodies(), vec![Some("Compound".into()); 2]);
    }

    fn cylinder(index: u64, name: &str, origin: V, radius: f64) -> Value {
        json!({"index": index,"name": name,"exact":true,"surface_type":"cylinder",
               "cylinder":{"origin":origin,"axis":Z,"radius":radius}})
    }

    fn plane(index: u64, name: &str, point: V) -> Value {
        json!({"index":index,"name":name,"exact":true,"surface_type":"plane",
               "plane_normal":Z,"point":point})
    }

    fn edge(index: u64, name: &str, x: f64, z: f64, r: f64) -> Value {
        json!({"index":index,"name":name,"length":std::f64::consts::TAU*r,
               "start":[x+r,0.,z],"mid":[x-r,0.,z],"end":[x+r,0.,z]})
    }
}
