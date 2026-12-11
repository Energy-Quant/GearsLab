//! Registration of a mechanism's local shafts to native, re-solvable joint origins.
//! The user's parts never get moved or grounded by GearLab.
use crate::i18n::Lang;
use crate::{PluginError, axes::Matrix, design_token, field, host, invalid, require_clean_joint};
use serde_json::{Value, json};
use std::{borrow::Cow, collections::BTreeSet};

mod seat;

type V = [f64; 3];
type Result<T> = std::result::Result<T, PluginError>;
pub const IDENTITY: Matrix = [[1., 0., 0., 0.], [0., 1., 0., 0.], [0., 0., 1., 0.]];
pub(super) const MM: f64 = 1e-5;
const ANG: f64 = 1e-7;

#[derive(Clone, Copy, Debug)]
pub struct Shaft {
    pub point: V,
    pub axis: V,
}

struct Datum {
    shaft: Shaft,
    station: bool,
    owner: u64,
    snap: Value,
}

pub struct Attachment {
    frame: Matrix,
    datums: Vec<Datum>,
}

type Message = (&'static str, &'static str);

fn localized<'a>(lang: Lang, (ru, en): (&'a str, &'a str)) -> &'a str {
    match lang {
        Lang::Ru => ru,
        Lang::En => en,
    }
}

fn bad(ru: &str, en: &str) -> PluginError {
    field(invalid(
        "attachment_picks",
        localized(crate::i18n::current(), (ru, en)),
    ))
}
fn sub(a: V, b: V) -> V {
    std::array::from_fn(|i| a[i] - b[i])
}
fn add(a: V, b: V) -> V {
    std::array::from_fn(|i| a[i] + b[i])
}
fn scale(a: V, s: f64) -> V {
    a.map(|n| n * s)
}
fn dot(a: V, b: V) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}
fn len(a: V) -> f64 {
    a[0].hypot(a[1]).hypot(a[2])
}
fn cross(a: V, b: V) -> V {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn unit(a: V) -> Result<V> {
    let n = len(a);
    if n.is_finite() && n > 1e-12 {
        Ok(scale(a, 1. / n))
    } else {
        Err(bad(
            "Не удалось определить направление базы.",
            "Could not determine the direction of a reference.",
        ))
    }
}
fn perp(v: V, z: V) -> V {
    sub(v, scale(z, dot(v, z)))
}
fn vec3(v: &Value) -> Result<V> {
    let raw = v.as_array().filter(|a| a.len() == 3);
    let get = |i: usize| {
        raw.and_then(|a| a[i].as_f64())
            .filter(|n| n.is_finite())
            .ok_or_else(|| {
                bad(
                    "Хост не вернул конечную трёхмерную геометрию базы.",
                    "The host returned no finite 3D geometry for a reference.",
                )
            })
    };
    Ok([get(0)?, get(1)?, get(2)?])
}
fn list<'a>(v: &'a Value, key: &str) -> Result<&'a [Value]> {
    v[key].as_array().map(Vec::as_slice).ok_or_else(|| {
        bad(
            "Ответ хоста не содержит требуемый список.",
            "The host reply lacks a required list.",
        )
    })
}
fn text<'a>(v: &'a Value, key: &str) -> Result<&'a str> {
    v[key].as_str().filter(|s| !s.is_empty()).ok_or_else(|| {
        bad(
            "Нет идентификатора выбранной геометрии.",
            "The selected geometry has no identifier.",
        )
    })
}
fn only<'a>(mut iter: impl Iterator<Item = &'a Value>) -> Result<&'a Value> {
    iter.next().filter(|_| iter.next().is_none())
        .ok_or_else(|| bad(
            "База отсутствует или неоднозначна. Выберите геометрию единственного экземпляра в корне сборки.",
            "A reference is missing or ambiguous. Pick geometry of a single instance at the assembly root.",
        ))
}

fn transform(m: Matrix, p: V, offset: bool) -> V {
    m.map(|r| dot([r[0], r[1], r[2]], p) + if offset { r[3] } else { 0. })
}
fn basis(z: V, x_hint: V) -> Result<[V; 3]> {
    let x = unit(perp(x_hint, z))?;
    Ok([x, cross(z, x), z])
}
fn square(z: V) -> V {
    if z[0].abs() < 0.85 {
        [1., 0., 0.]
    } else {
        [0., 1., 0.]
    }
}
fn rigid(a: [V; 3], b: [V; 3], from: V, to: V) -> Matrix {
    std::array::from_fn(|i| {
        let r: V = std::array::from_fn(|j| (0..3).map(|k| b[k][i] * a[k][j]).sum());
        [r[0], r[1], r[2], to[i] - dot(r, from)]
    })
}
fn nearest_first(p: V, u: V, q: V, v: V) -> V {
    let d = sub(q, p);
    add(
        p,
        scale(
            u,
            (dot(u, d) - dot(u, v) * dot(v, d)) / dot(cross(u, v), cross(u, v)),
        ),
    )
}

// One *proper* rigid map preserves all local poses, tooth phase and shaft conventions.
// A line is unoriented and may slide along itself. A point (or rim) additionally fixes
// the axial station; the closest points fix it already for nonparallel lines.
fn register(local: &[Shaft], targets: &[Datum]) -> Result<Matrix> {
    register_with_seats(local, targets, &[])
}

fn register_with_seats(
    local: &[Shaft],
    targets: &[Datum],
    contacts: &[Option<seat::Contact>],
) -> Result<Matrix> {
    if local.len() != targets.len() || !(1..=2).contains(&local.len()) {
        return Err(bad(
            "Число выбранных баз не соответствует числу осей этого механизма.",
            "The number of references does not match this mechanism's shafts.",
        ));
    }
    let lines = local
        .iter()
        .map(|s| {
            Ok(Shaft {
                axis: unit(s.axis)?,
                point: s.point,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    let a = lines[0];
    let b = &targets[0];
    let contact = |i: usize| contacts.get(i).and_then(Option::as_ref);
    let fits = |m| {
        lines.iter().zip(targets).enumerate().all(|(i, (s, t))| {
            let delta = sub(transform(m, s.point, true), t.shaft.point);
            let off = if t.station {
                delta
            } else {
                perp(delta, t.shaft.axis)
            };
            let axis = transform(m, s.axis, false);
            len(off) < MM
                && len(cross(axis, t.shaft.axis)) < ANG
                && contact(i).is_none_or(|seat| {
                    let face = seat.local_face(*s, axis);
                    len(cross(axis, seat.normal)) < ANG
                        && len(sub(transform(m, face, true), seat.point)) < MM
                })
        })
    };
    if lines.len() == 1 {
        let local_basis = basis(a.axis, square(a.axis))?;
        if let Some(seat) = contact(0) {
            // Prefer the local low face when both orientations fit a single line.
            let outward = scale(b.shaft.axis, dot(b.shaft.axis, seat.normal).signum());
            for axis in [outward, scale(outward, -1.)] {
                let m = rigid(
                    local_basis,
                    basis(axis, square(axis))?,
                    seat.local_face(a, axis),
                    seat.point,
                );
                if fits(m) {
                    return Ok(m);
                }
            }
            return Err(seat::incompatible());
        }
        return Ok(rigid(
            local_basis,
            basis(b.shaft.axis, square(b.shaft.axis))?,
            a.point,
            b.shaft.point,
        ));
    }
    let c = lines[1];
    let d = &targets[1];
    let parallel = len(cross(a.axis, c.axis)) < ANG;
    if parallel != (len(cross(b.shaft.axis, d.shaft.axis)) < ANG) {
        return Err(mismatch(&lines, targets));
    }
    for sign_a in [1., -1.] {
        let u = scale(b.shaft.axis, sign_a);
        for sign_c in [1., -1.] {
            let v = scale(d.shaft.axis, sign_c);
            if (dot(a.axis, c.axis) - dot(u, v)).abs() > ANG {
                continue;
            }
            let (ba, bb, from, to) = if parallel {
                let sa = basis(a.axis, sub(c.point, a.point))?;
                let sb = basis(u, sub(d.shaft.point, b.shaft.point))
                    .map_err(|_| mismatch(&lines, targets))?;
                if let Some(seat) = contact(0) {
                    (sa, sb, seat.local_face(a, u), seat.point)
                } else if let Some(seat) = contact(1) {
                    (sa, sb, seat.local_face(c, v), seat.point)
                } else if d.station && !b.station {
                    (sa, sb, c.point, d.shaft.point)
                } else {
                    (sa, sb, a.point, b.shaft.point)
                }
            } else {
                (
                    basis(a.axis, c.axis)?,
                    basis(u, v)?,
                    nearest_first(a.point, a.axis, c.point, c.axis),
                    nearest_first(b.shaft.point, u, d.shaft.point, v),
                )
            };
            let m = rigid(ba, bb, from, to);
            if fits(m) {
                return Ok(m);
            }
        }
    }
    let (ea, ed) = metrics(a, c);
    let (sa, sd) = metrics(b.shaft, d.shaft);
    if contacts.iter().any(Option::is_some)
        && (ea - sa).abs() <= ANG.to_degrees()
        && (ed - sd).abs() <= MM
    {
        return Err(seat::incompatible());
    }
    Err(mismatch(&lines, targets))
}

// Unoriented angle and the shortest distance between two shaft lines.
fn metrics(a: Shaft, b: Shaft) -> (f64, f64) {
    let c = cross(a.axis, b.axis);
    let s = len(c);
    let d = sub(b.point, a.point);
    let angle = s.atan2(dot(a.axis, b.axis).abs()).to_degrees();
    (
        angle,
        if s < ANG {
            len(perp(d, a.axis))
        } else {
            dot(d, c).abs() / s
        },
    )
}

fn mismatch(lines: &[Shaft], targets: &[Datum]) -> PluginError {
    let (ea, ed) = metrics(lines[0], lines[1]);
    let (sa, sd) = metrics(targets[0].shaft, targets[1].shaft);
    if (ea - sa).abs() > ANG.to_degrees() || (ed - sd).abs() > MM {
        bad(
            &format!(
                "Базы не совпадают с расчётной компоновкой: нужен угол {ea:.3}° и расстояние между осями {ed:.3} мм, выбрано {sa:.3}° и {sd:.3} мм. Выберите базы под эту компоновку или измените параметры передачи."
            ),
            &format!(
                "The references do not match the designed layout: expected an angle of {ea:.3}° and a distance between the shafts of {ed:.3} mm, selected {sa:.3}° and {sd:.3} mm. Pick references for this layout or change the gear parameters."
            ),
        )
    } else {
        bad(
            "Угол и расстояние между осями совпадают, но выбранная точка или торец стоит на оси не там, где нужно по расчёту. Выберите ось или цилиндр либо точку в расчётном положении.",
            "The angle and the distance between the shafts match, but the selected point or end lies elsewhere along the shaft than designed. Pick an axis or a cylinder, or a point at the designed position.",
        )
    }
}

// Definition names do not identify an occurrence in repeated or nested assemblies.
// Until the family builders can work in such contexts, reject them, never guess the first.
fn owner(tree: &Value, category: &str, name: &str) -> Result<u64> {
    let comp = only(list(tree, "components")?.iter().filter(|c| {
        c[category]
            .as_array()
            .is_some_and(|xs| xs.iter().any(|x| x.as_str() == Some(name)))
    }))?;
    if comp["id"].as_u64() == Some(0) {
        return Ok(0);
    }
    let occ = only(list(comp, "occurrences")?.iter())?;
    if occ["parent"].as_u64() != Some(0) || occ["component"] != comp["id"] {
        return Err(bad(
            "Выберите базу в корне или в единственном компоненте первого уровня.",
            "Pick a reference at the root or in a single first-level component.",
        ));
    }
    occ["id"].as_u64().ok_or_else(|| {
        bad(
            "Нет экземпляра-владельца базы.",
            "The reference has no owning instance.",
        )
    })
}
fn at_index<'a>(reply: &'a Value, key: &str, index: u64) -> Result<&'a Value> {
    only(
        list(reply, key)?
            .iter()
            .filter(|row| row["index"].as_u64() == Some(index)),
    )
}
fn kind(pick: &Value) -> &str {
    pick["type"]
        .as_str()
        .or_else(|| pick["kind"].as_str())
        .unwrap_or_default()
}

fn pick_text<'a>(pick: &'a Value, key: &str) -> Option<&'a str> {
    pick[key].as_str().filter(|s| !s.is_empty())
}

fn sketch_ref(pick: &Value) -> Option<(u64, &str)> {
    let id = pick_text(pick, "id")?;
    if let Some(sketch) = pick["sketch"].as_u64() {
        return Some((sketch, id));
    }
    let (sketch, point) = id.split_once(':')?;
    (!point.is_empty()).then_some((sketch.parse().ok()?, point))
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum PickIdentity<'a> {
    Axis(&'a str),
    OriginAxis(&'a str),
    Face(&'a str, u64),
    Edge(&'a str, u64),
    SketchPoint(u64, &'a str),
}

fn identity(pick: &Value) -> Option<PickIdentity<'_>> {
    Some(match kind(pick) {
        "axis" => {
            let name = pick_text(pick, "name")?;
            if pick["feature"].is_null() && matches!(name, "X" | "Y" | "Z") {
                PickIdentity::OriginAxis(name)
            } else {
                if !pick["feature"].is_null() {
                    pick["feature"].as_u64()?;
                }
                PickIdentity::Axis(name)
            }
        }
        "face" => PickIdentity::Face(pick_text(pick, "body")?, pick["index"].as_u64()?),
        "edge" => PickIdentity::Edge(pick_text(pick, "body")?, pick["index"].as_u64()?),
        "external_sketch_point" | "sketch_point" | "placed_sketch_point" => {
            let (sketch, point) = sketch_ref(pick)?;
            PickIdentity::SketchPoint(sketch, point)
        }
        _ => return None,
    })
}

fn axis_feature(doc: &Value, name: &str, picked: Option<u64>) -> Result<Option<u64>> {
    if picked.is_none() && matches!(name, "X" | "Y" | "Z") {
        return Ok(None);
    }
    let feature = only(list(doc, "timeline")?.iter().filter(|row| {
        row["name"] == name
            && row["type"] == "ConstructionAxis"
            && row["suppressed"] == false
            && row["rolled_back"] == false
    }))?;
    let id = feature["id"]
        .as_u64()
        .filter(|id| picked.is_none_or(|pick| pick == *id));
    id.map(Some).ok_or_else(|| {
        bad(
            "Ось не совпадает с выбранным конструкционным элементом. Выберите её заново.",
            "The axis does not match the selected construction feature. Pick it again.",
        )
    })
}

fn resolve(pick: &Value, tree: &Value, doc: &Value) -> Result<Datum> {
    let selected = identity(pick).ok_or_else(|| bad(BAD_PICKS.0, BAD_PICKS.1))?;
    // SolidCraft returns world geometry from inspect.measure (construction axes),
    // model.faces and sketch.inspect. The owner is used for joint references.
    let (p, z, station, occ, snap) = match selected {
        PickIdentity::Axis(name) | PickIdentity::OriginAxis(name) => {
            let feature = axis_feature(doc, name, pick["feature"].as_u64())?;
            let (occ, axis) = match feature {
                Some(id) => (
                    owner(tree, "features", name)?,
                    json!({"type":"construction","feature":id}),
                ),
                None => (0, json!({"type":"origin","axis":name})),
            };
            let mut item = json!({"type":"axis","name":name});
            if let Some(id) = feature {
                item["feature"] = json!(id);
            }
            let r = host("inspect.measure", json!({"items":[item]}))?;
            let line = &r["items"][0];
            (
                vec3(&line["origin"])?,
                vec3(&line["direction"])?,
                false,
                occ,
                json!({"axis":axis}),
            )
        }
        PickIdentity::Face(body, index) | PickIdentity::Edge(body, index) => {
            let occ = owner(tree, "bodies", body)?;
            let faces = host("model.faces", json!({"body":body}))?;
            if matches!(selected, PickIdentity::Face(..)) {
                let f = at_index(&faces, "faces", index)?;
                if f["exact"] != true || f["surface_type"] != "cylinder" {
                    return Err(bad(
                        "Выберите цилиндрическую грань с устойчивым именем.",
                        "Pick a cylindrical face with a stable name.",
                    ));
                }
                let cyl = &f["cylinder"];
                (
                    vec3(&cyl["origin"])?,
                    vec3(&cyl["axis"])?,
                    false,
                    occ,
                    json!({"circle":text(f,"name")?,"body":body}),
                )
            } else {
                let edges = host("model.edges", json!({"body":body}))?;
                let edge = at_index(&edges, "edges", index)?;
                let parts = text(edge, "name")?.split('|').collect::<Vec<_>>();
                if parts.len() != 2 {
                    return Err(bad(
                        "Нужна круглая кромка между цилиндром и его торцом.",
                        "Pick a round edge between a cylinder and its end face.",
                    ));
                }
                let adjacent = list(&faces, "faces")?.iter().filter(|f| {
                    f["exact"] == true && f["name"].as_str().is_some_and(|n| parts.contains(&n))
                });
                let wall = only(adjacent.clone().filter(|f| f["surface_type"] == "cylinder"))?;
                let end = only(adjacent.filter(|f| f["surface_type"] == "plane"))?;
                let cyl = &wall["cylinder"];
                let z = unit(vec3(&cyl["axis"])?)?;
                if len(cross(z, unit(vec3(&end["plane_normal"])?)?)) > ANG {
                    return Err(bad(
                        "Кромка не является круглым торцом цилиндра.",
                        "The edge is not the round end of a cylinder.",
                    ));
                }
                let o = vec3(&cyl["origin"])?;
                let p = add(o, scale(z, dot(z, sub(vec3(&end["point"])?, o))));
                (
                    p,
                    z,
                    true,
                    occ,
                    json!({"circle":text(wall,"name")?,"end":text(end,"name")?,"body":body}),
                )
            }
        }
        PickIdentity::SketchPoint(sketch, id) => {
            let sk = host("sketch.inspect", json!({"sketch":sketch}))?;
            let occ = owner(tree, "sketches", text(&sk, "name")?)?;
            let expected_path = if occ == 0 { json!([]) } else { json!([occ]) };
            if let Some(path) = pick.get("path")
                && path != &expected_path
            {
                return Err(bad(
                    "Экземпляр точки эскиза не совпадает с владельцем.",
                    "The sketch point's instance does not match its owner.",
                ));
            }
            let pt = only(
                list(&sk, "points")?
                    .iter()
                    .filter(|p| p["id"].as_str() == Some(id)),
            )?;
            let plane = &sk["world_plane"];
            let normal = cross(vec3(&plane["x_dir"])?, vec3(&plane["y_dir"])?);
            (
                vec3(&pt["world"])?,
                normal,
                true,
                occ,
                json!({"sketch":sketch,"point":id}),
            )
        }
    };
    let mut snap = snap;
    snap["occurrence"] = json!(occ);
    Ok(Datum {
        shaft: Shaft {
            point: p,
            axis: unit(z)?,
        },
        owner: occ,
        snap,
        station,
    })
}

const STALE: Message = (
    "Документ изменился. Откройте форму заново и выберите базы.",
    "The document changed. Reopen the form and pick the references again.",
);
const MISSING_TOKEN: Message = (
    "Нет действующей ревизии документа. Откройте форму заново.",
    "The document token is missing or invalid. Reopen the form.",
);
const BAD_PICKS: Message = (
    "Замените выбор: нужны оси, цилиндрические грани, круглые торцы или точки завершённых эскизов.",
    "Replace the selection with axes, cylindrical faces, round end edges or finished sketch points.",
);
const DUPLICATE: Message = (
    "Одна база выбрана дважды. Выберите разные базы в порядке валов.",
    "A reference was picked twice. Pick distinct references in shaft order.",
);
const COUNT: Message = (
    "Выберите нужное число баз в порядке валов.",
    "Pick the required number of references in shaft order.",
);
const PRESELECTION_ORDER: Message = (
    "Для предвыбора сначала укажите все базы по порядку, затем добавьте допустимое число плоских торцов, буртиков или круглых кромок.",
    "For preselection, pick all shaft or guide references in order, then add the allowed number of planar ends, shoulders or round rims.",
);

fn roles(entry: &str) -> Option<&'static [Message]> {
    const PINION: Message = ("вал шестерни", "pinion shaft");
    const WHEEL: Message = ("вал колеса", "wheel shaft");
    Some(match entry {
        "spur" | "bevel-family" => &[PINION, WHEEL],
        "worm-family" => &[("вал червяка", "worm shaft"), WHEEL],
        "rack-pinion" => &[PINION, ("направляющая рейки", "rack travel guide")],
        "planetary-draft" => &[("общая ось солнца и короны", "common sun and ring axis")],
        "cycloidal-draft" => &[("общая ось входа и выхода", "common input and output axis")],
        _ => return None,
    })
}

fn capture_snapshot() -> Result<(Value, Value)> {
    let token = design_token()?;
    let selection = host("selection.get", json!({"detail":false}))?;
    let picks = list(&selection, "items")?;
    if design_token()? != token {
        return Err(bad(STALE.0, STALE.1));
    }
    Ok((json!({"picks":picks,"token":token}), token))
}

pub(super) fn capture_context() -> Result<Value> {
    let (snapshot, token) = capture_snapshot()?;
    if !(1..=2).contains(&list(&snapshot, "picks")?.len()) {
        return Err(bad(COUNT.0, COUNT.1));
    }
    Ok(json!({
        "build_mode":"attached",
        "attachment_binding":snapshot.to_string(),
        "attachment_revision":token.to_string()
    }))
}

pub(super) fn seed_context(seed: &mut Value, entry: &str) -> Result<()> {
    let (snapshot, token) = capture_snapshot()?;
    seed_snapshot(seed, entry, list(&snapshot, "picks")?, &token);
    Ok(())
}

fn seed_snapshot(seed: &mut Value, entry: &str, picks: &[Value], token: &Value) {
    let mut axes = picks;
    if let Some((roles, limit)) = roles(entry).zip(crate::workflow::seat_limit(entry))
        && picks.len() > roles.len()
    {
        let (prefix, tail) = picks.split_at(roles.len());
        if tail.len() <= limit && tail.iter().all(seat::is_pick) {
            axes = prefix;
            seed["seat_picks"] = json!(tail);
        }
    }
    seed["attachment_binding"] = json!(json!({"picks":axes,"token":token}).to_string());
    seed["attachment_revision"] = json!(token.to_string());
}

#[derive(PartialEq)]
enum Source {
    Manual,
    Preselection,
    Empty,
}

struct Selection<'a> {
    source: Source,
    picks: Cow<'a, Value>,
    token: Value,
    snapshot_token: Option<Value>,
    manual_token: Option<Value>,
}

impl<'a> Selection<'a> {
    fn from_params(v: &'a Value) -> Self {
        let snapshot = v.get("attachment_binding").filter(|b| *b != "").map(decode);
        let snapshot_token = snapshot.as_ref().map(|s| s["token"].clone());
        let manual_token = v.get("attachment_revision").map(decode);
        if let Some(picks) = v
            .get("attachment_picks")
            .filter(|picks| !picks.as_array().is_some_and(Vec::is_empty))
        {
            return Selection {
                source: Source::Manual,
                picks: Cow::Borrowed(picks),
                token: manual_token.clone().unwrap_or_default(),
                snapshot_token,
                manual_token,
            };
        }
        if let Some(mut snapshot) = snapshot {
            return Selection {
                source: Source::Preselection,
                token: snapshot
                    .get_mut("token")
                    .map(Value::take)
                    .unwrap_or_default(),
                picks: Cow::Owned(
                    snapshot
                        .get_mut("picks")
                        .map(Value::take)
                        .unwrap_or_default(),
                ),
                snapshot_token,
                manual_token,
            };
        }
        Selection {
            source: Source::Empty,
            picks: Cow::Owned(json!([])),
            token: Value::Null,
            snapshot_token,
            manual_token,
        }
    }

    fn items(&self) -> Option<&[Value]> {
        self.picks.as_array().map(Vec::as_slice)
    }

    fn check(
        &self,
        count: usize,
        current: impl FnOnce() -> Option<Value>,
    ) -> std::result::Result<&[Value], Message> {
        let picks = self.items().ok_or(BAD_PICKS)?;
        if self.source != Source::Empty {
            self.check_tokens()?;
            if current().as_ref() != Some(&self.token) {
                return Err(STALE);
            }
        }
        if picks.len() > count || !(1..=2).contains(&count) {
            return Err(COUNT);
        }
        let mut identities = BTreeSet::new();
        for pick in picks {
            if !identities.insert(identity(pick).ok_or(BAD_PICKS)?) {
                return Err(DUPLICATE);
            }
        }
        if picks.len() < count {
            return Err(COUNT);
        }
        Ok(picks)
    }

    fn check_tokens(&self) -> std::result::Result<(), Message> {
        for token in std::iter::once(&self.token)
            .chain(self.snapshot_token.iter())
            .chain(self.manual_token.iter())
        {
            if !token["document_id"].is_string() || !token["revision"].is_string() {
                return Err(MISSING_TOKEN);
            }
            if token != &self.token {
                return Err(STALE);
            }
        }
        Ok(())
    }
}

fn decode(value: &Value) -> Value {
    value
        .as_str()
        .and_then(|raw| serde_json::from_str(raw).ok())
        .unwrap_or(Value::Null)
}

pub(super) fn binding_feedback(entry: &str, v: &Value, lang: Lang) -> Option<String> {
    feedback_with_status(entry, v, lang, || design_token().ok(), None)
}

pub(super) fn cylindrical_feedback(v: &Value, result: &Result<f64>) -> Option<String> {
    let lang = crate::i18n::current();
    let status = match result {
        Ok(mm) => crate::spur::trf!(
            "Измеренное межосевое {mm:.3} мм.",
            "Measured shaft centre distance {mm:.3} mm."
        ),
        Err(PluginError::InvalidInput(failure)) => failure.reason.clone(),
        Err(error) => format!("{error:?}"),
    };
    feedback_with_status("spur", v, lang, || design_token().ok(), Some(&status))
}

#[cfg(test)]
fn feedback(
    entry: &str,
    v: &Value,
    lang: Lang,
    current: impl FnOnce() -> Option<Value>,
) -> Option<String> {
    feedback_with_status(entry, v, lang, current, None)
}

fn feedback_with_status(
    entry: &str,
    v: &Value,
    lang: Lang,
    current: impl FnOnce() -> Option<Value>,
    status: Option<&str>,
) -> Option<String> {
    if !crate::workflow::attached(v) {
        return None;
    }
    let roles = roles(entry)?;
    let selection = Selection::from_params(v);
    let count = selection.items().map(<[Value]>::len);
    let source = localized(
        lang,
        match selection.source {
            Source::Manual => ("Выбор в форме", "Form selection"),
            Source::Preselection if count != Some(0) => ("Предвыбор", "Preselection"),
            _ => ("Базы не выбраны", "No selection"),
        },
    );
    let count_text = count.map_or_else(|| "?".into(), |n| n.to_string());
    let needed = roles.len();
    let role = |i| localized(lang, roles[i]);
    let order = || {
        if needed == 1 {
            role(0).to_owned()
        } else {
            format!("{} → {}", role(0), role(1))
        }
    };
    let advice = match selection.check(needed, current) {
        Ok(picks) => {
            let chosen = picks
                .iter()
                .enumerate()
                .map(|(i, pick)| {
                    let item = localized(
                        lang,
                        match kind(pick) {
                            "axis" => ("ось", "axis"),
                            "face" => ("грань", "face"),
                            "edge" => ("кромка", "edge"),
                            _ => ("точка эскиза", "sketch point"),
                        },
                    );
                    format!("{} ({item})", role(i))
                })
                .collect::<Vec<_>>()
                .join(" → ");
            format!(
                "{chosen}. {}",
                status.unwrap_or_else(|| localized(
                    lang,
                    (
                        "Выбор полон. Посадка проверяется при построении. Чтобы заменить базы, выберите их заново.",
                        "Selection complete. Fit is checked during the build. Re-pick the references to replace them.",
                    )
                ))
            )
        }
        Err(COUNT) => match count {
            Some(n) if n > needed && selection.source == Source::Preselection => format!(
                "{} {} {}.",
                localized(lang, PRESELECTION_ORDER),
                localized(lang, ("Выберите заново", "Re-pick")),
                order()
            ),
            Some(0) => format!("{} {}.", localized(lang, ("Выберите", "Pick")), role(0)),
            Some(n) if n < needed && selection.source == Source::Manual => format!(
                "{} {}.",
                localized(lang, ("Следующая база", "Next reference")),
                role(n)
            ),
            _ => format!(
                "{} {}.",
                localized(lang, ("Выберите заново по порядку", "Re-pick in order")),
                order()
            ),
        },
        Err(issue) => localized(lang, issue).to_owned(),
    };
    Some(format!("{source} · {count_text}/{needed}. {advice}"))
}

pub(super) struct ResolvedDatums {
    datums: Vec<Datum>,
    token: Value,
    picks: Vec<Value>,
}

pub(super) fn resolve_datums(v: &Value, count: usize) -> Result<ResolvedDatums> {
    let selection = Selection::from_params(v);
    let has_seats = v["seat_picks"].as_array().is_some_and(|p| !p.is_empty());
    let picks = selection
        .check(count, || design_token().ok())
        .map_err(|issue| {
            if has_seats && (issue == STALE || issue == MISSING_TOKEN) {
                seat::error(issue)
            } else if issue == COUNT
                && selection.source == Source::Preselection
                && selection.items().is_some_and(|picks| picks.len() > count)
            {
                bad(PRESELECTION_ORDER.0, PRESELECTION_ORDER.1)
            } else {
                bad(issue.0, issue.1)
            }
        })?;
    let tree = host("component.list", json!({}))?;
    if tree["active"].as_u64() != Some(0) || !list(&tree, "pending_moves")?.is_empty() {
        return Err(bad(
            "Активируйте корень и завершите перемещения перед привязкой.",
            "Activate the assembly root and finish pending moves before attaching.",
        ));
    }
    let has_axes = picks.iter().any(|pick| kind(pick) == "axis");
    let doc = host(
        "document.inspect",
        json!({"bodies":false,"timeline":has_axes}),
    )?;
    if !doc["active_sketch"].is_null() {
        return Err(bad(
            "Завершите редактирование эскиза перед привязкой.",
            "Finish editing the sketch before attaching.",
        ));
    }
    let joints = host("joint.list", json!({}))?;
    require_clean_joint(&joints, "attachment preflight")?;
    // joint.list.fixed can also include the first side of a wholly floating chain:
    // an implicit solver seed, not a part the user has actually grounded.
    let mut connected = BTreeSet::from([0]);
    for component in list(&tree, "components")? {
        for occurrence in list(component, "occurrences")? {
            if occurrence["grounded"] == true
                && let Some(id) = occurrence["id"].as_u64()
            {
                connected.insert(id);
            }
        }
    }
    let links = list(&joints, "joints")?;
    loop {
        let size = connected.len();
        for j in links {
            if j["suppressed"] == true {
                continue;
            }
            if let (Some(a), Some(b)) = (j["a"].as_u64(), j["b"].as_u64())
                && (connected.contains(&a) || connected.contains(&b))
            {
                connected.extend([a, b]);
            }
        }
        if size == connected.len() {
            break;
        }
    }
    let mut datums = Vec::new();
    for (i, pick) in picks.iter().enumerate() {
        let name = mount_name(i);
        if list(&tree, "components")?.iter().any(|c| {
            c["name"]
                .as_str()
                .is_some_and(|n| n.eq_ignore_ascii_case(&name))
        }) || links.iter().any(|j| {
            j["name"]
                .as_str()
                .is_some_and(|n| n.eq_ignore_ascii_case(&name))
        }) {
            return Err(bad(
                "В документе уже есть одноимённая опора GearLab.",
                "A GearLab mount with the same name already exists.",
            ));
        }
        let datum = resolve(pick, &tree, &doc)?;
        if !connected.contains(&datum.owner) {
            return Err(bad(
                "Владелец базы плавает. Сначала соедините его с неподвижной частью сборки.",
                "The reference owner is floating. Connect it to a fixed part of the assembly first.",
            ));
        }
        datums.push(datum);
    }
    if design_token()? != selection.token {
        return Err(bad(STALE.0, STALE.1));
    }
    Ok(ResolvedDatums {
        datums,
        token: selection.token.clone(),
        picks: picks.to_vec(),
    })
}

impl ResolvedDatums {
    pub(super) fn shaft_center(&self) -> Result<f64> {
        let [a, b] = self.datums.as_slice() else {
            return Err(bad(COUNT.0, COUNT.1));
        };
        if len(cross(a.shaft.axis, b.shaft.axis)) >= ANG {
            return Err(bad(
                "Оси валов не параллельны. Выберите две параллельные базы.",
                "Shaft axes are not parallel. Pick two parallel references.",
            ));
        }
        let offset = sub(b.shaft.point, a.shaft.point);
        let mm = len(perp(offset, a.shaft.axis));
        if !mm.is_finite() || mm <= MM {
            return Err(bad(
                "Для цилиндрической пары нужны две разнесённые параллельные оси. Замените одну базу.",
                "A cylindrical pair needs two spaced parallel axes. Replace one reference.",
            ));
        }
        if a.station && b.station && dot(offset, a.shaft.axis).abs() >= MM {
            return Err(bad(
                "Торцы или точки смещены друг относительно друга вдоль валов. Выберите базы в одной плоскости или замените одну базу осью или цилиндром.",
                "The picked ends or points sit at different axial stations. Pick references in the same plane or replace one with an axis or cylindrical face.",
            ));
        }
        Ok(mm)
    }

    pub(super) fn bind(self, shafts: &[Shaft]) -> Result<Attachment> {
        if design_token()? != self.token {
            return Err(bad(STALE.0, STALE.1));
        }
        Ok(Attachment {
            frame: register(shafts, &self.datums)?,
            datums: self.datums,
        })
    }

    /// Each range gives the two usable local contact stations measured from its
    /// shaft point along the directed unit axis. None means that role has no seat.
    pub(super) fn bind_seated(
        mut self,
        v: &Value,
        shafts: &[Shaft],
        ranges: &[Option<[f64; 2]>],
    ) -> Result<Attachment> {
        let picks = seat::picks(v)?;
        let selection = Selection::from_params(v);
        let current = design_token()?;
        let check = selection.check(shafts.len(), || Some(current.clone()));
        let issue = |(ru, en)| {
            if picks.is_empty() {
                bad(ru, en)
            } else {
                seat::error((ru, en))
            }
        };
        if check.map_err(issue)? != self.picks || current != self.token {
            return Err(issue(STALE));
        }
        if picks.is_empty() {
            return self.bind(shafts);
        }
        if selection.manual_token.is_none() {
            return Err(seat::error(MISSING_TOKEN));
        }
        let seats = seat::resolve(picks, &self.datums, ranges)?;
        let frame = register_with_seats(shafts, &self.datums, &seats)?;
        if design_token()? != self.token {
            return Err(seat::error(STALE));
        }
        for (datum, seat) in self.datums.iter_mut().zip(seats) {
            if let Some(seat) = seat {
                datum.snap["circle"] = json!(seat.wall);
                datum.snap["end"] = json!(seat.end);
            }
        }
        Ok(Attachment {
            frame,
            datums: self.datums,
        })
    }
}

#[allow(dead_code)] // Compatibility for family builders that only register shaft datums.
pub fn prepare(v: &Value, shafts: &[Shaft]) -> Result<Attachment> {
    resolve_datums(v, shafts.len())?.bind(shafts)
}

pub(super) fn prepare_seated(
    v: &Value,
    shafts: &[Shaft],
    ranges: &[Option<[f64; 2]>],
) -> Result<Attachment> {
    resolve_datums(v, shafts.len())?.bind_seated(v, shafts, ranges)
}

fn mount_name(i: usize) -> String {
    format!("GearLab mount {}", i + 1)
}
impl Attachment {
    pub(super) fn role_bodies(&self) -> Vec<Option<String>> {
        self.datums
            .iter()
            .map(|datum| datum.snap["body"].as_str().map(str::to_owned))
            .collect()
    }
    pub fn point(&self, p: V) -> V {
        transform(self.frame, p, true)
    }
    pub fn direction(&self, d: V) -> V {
        transform(self.frame, d, false)
    }
    pub fn pose(&self, local: Matrix) -> Matrix {
        std::array::from_fn(|i| {
            std::array::from_fn(|j| {
                (0..3).map(|k| self.frame[i][k] * local[k][j]).sum::<f64>()
                    + if j == 3 { self.frame[i][3] } else { 0. }
            })
        })
    }
    pub fn mounts(&self) -> Result<Vec<u64>> {
        self.datums
            .iter()
            .enumerate()
            .map(|(i, d)| {
                let name = mount_name(i);
                let component = host(
                    "component.create",
                    json!({"name":name,"parent":0,"grounded":false,"activate":false}),
                )?;
                let id = component["occurrence"].as_u64().ok_or_else(|| {
                    bad(
                        "Нет экземпляра новой опоры.",
                        "The new support has no instance.",
                    )
                })?;
                // Keep the actual native snap on side A. Side B captures this placement. The
                // family can now build its own (possibly offset, differently oriented) joints.
                let r = host(
                    "joint.as_built",
                    json!({"name":name,"type":"rigid","a":d.owner,"b":id,"at":d.snap,"quiet":true}),
                )?;
                require_clean_joint(&r, "persistent support")?;
                Ok(id)
            })
            .collect()
    }
}

pub fn study(driver: &str, end_degrees: f64) -> Result<Value> {
    if crate::preview::active()? {
        return Err(PluginError::Trap(
            "Motion Study недоступен в предварительном просмотре.".into(),
        ));
    }
    if crate::craft::plugin::control::cancelled() {
        return Err(PluginError::Cancelled);
    }
    if !end_degrees.is_finite() || end_degrees.abs() < 1e-8 {
        return Err(bad(
            "Нет диапазона угла для анимации.",
            "No angle range to animate.",
        ));
    }
    let mut result = host(
        "motion.study",
        json!({"name":"GearLab motion","steps":120,
        "keys":[{"joint":driver,"index":0,"points":[[0,0.0],[120,end_degrees]]}]}),
    )?;
    if result["study"].as_u64().is_none() || result["steps"] != 120 || result["keys"] != 1 {
        return Err(PluginError::Trap(format!("motion.study: {result}")));
    }
    if crate::craft::plugin::control::cancelled() {
        return Err(PluginError::Cancelled);
    }
    let seq = crate::playback::request(result["study"].as_u64().unwrap(), "attached")?;
    result["request_seq"] = json!(seq);
    result["name"] = json!("GearLab motion");
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn token(revision: &str) -> Value {
        json!({"document_id":"fixture","revision":revision})
    }

    fn binding(picks: Value, revision: &str) -> Value {
        json!({
            "build_mode":"attached",
            "attachment_binding":json!({"picks":picks,"token":token(revision)}).to_string(),
            "attachment_revision":token(revision).to_string(),
        })
    }

    fn with_current() -> Option<Value> {
        Some(token("current"))
    }

    #[test]
    fn launcher_splits_only_ordered_surplus_seat_picks() {
        let axis = json!({"type":"face","body":"Pinion","index":1,"point":[3,4,0]});
        let other = json!({"type":"axis","name":"Second","feature":42});
        let guide = json!({"type":"placed_sketch_point","sketch":7,"id":"l1.start","path":[9]});
        let second_seat =
            json!({"type":"face","body":"Wheel","index":3,"point":[2,1,7],"path":[9]});
        let first_seat = json!({"type":"edge","body":"Pinion","index":2,"point":[0,1,3]});
        for (entry, axes, seats) in [
            ("spur", vec![&axis, &other], vec![&second_seat]),
            ("spur", vec![&axis, &other], vec![&second_seat, &first_seat]),
            ("spur", vec![&axis, &other], vec![&first_seat, &second_seat]),
            ("planetary-draft", vec![&axis], vec![&first_seat]),
            ("cycloidal-draft", vec![&axis], vec![&first_seat]),
            ("rack-pinion", vec![&axis, &guide], vec![&first_seat]),
        ] {
            let picks: Vec<_> = axes.iter().chain(&seats).map(|p| (*p).clone()).collect();
            let mut v = json!({"build_mode":"attached"});
            seed_snapshot(&mut v, entry, &picks, &token("current"));
            assert_eq!(decode(&v["attachment_binding"])["picks"], json!(axes));
            assert_eq!(decode(&v["attachment_binding"])["token"], token("current"));
            assert_eq!(decode(&v["attachment_revision"]), token("current"));
            assert_eq!(v["seat_picks"], json!(seats));
            assert!(v.get("join_selected").is_none() && v.get("join_target").is_none());
            assert!(
                Selection::from_params(&v)
                    .check(axes.len(), with_current)
                    .is_ok()
            );
        }
    }

    #[test]
    fn launcher_retains_incomplete_invalid_and_overfull_reference_lists() {
        let first = json!({"type":"axis","name":"First"});
        let second = json!({"type":"axis","name":"Second"});
        let third = json!({"type":"axis","name":"Third"});
        let invalid = json!({"type":"body","body":"Wrong"});
        let seat = json!({"type":"face","body":"Pinion","index":2});
        for (entry, picks, expected) in [
            ("spur", vec![], Err(COUNT)),
            ("spur", vec![first.clone()], Err(COUNT)),
            ("planetary-draft", vec![seat.clone()], Ok(())),
            ("spur", vec![first.clone(), invalid], Err(BAD_PICKS)),
            ("spur", vec![first.clone(), second.clone()], Ok(())),
            (
                "spur",
                vec![first.clone(), second.clone(), third],
                Err(COUNT),
            ),
            (
                "spur",
                vec![
                    first.clone(),
                    second.clone(),
                    json!({"type":"face","body":"Wheel"}),
                ],
                Err(COUNT),
            ),
            (
                "rack-pinion",
                vec![first, second, seat.clone(), seat],
                Err(COUNT),
            ),
        ] {
            let mut v = json!({"build_mode":"attached"});
            seed_snapshot(&mut v, entry, &picks, &token("current"));
            assert_eq!(decode(&v["attachment_binding"])["picks"], json!(picks));
            assert!(v.get("seat_picks").is_none());
            assert_eq!(
                Selection::from_params(&v)
                    .check(roles(entry).unwrap().len(), with_current)
                    .map(|_| ()),
                expected
            );
        }
    }

    #[test]
    fn seeded_seats_keep_axis_replacement_and_revision_validation() {
        let first = json!({"type":"face","body":"Pinion","index":1});
        let second = json!({"type":"face","body":"Wheel","index":1});
        let seat = json!({"type":"face","body":"Wheel","index":2});
        let mut v = json!({"build_mode":"attached"});
        seed_snapshot(
            &mut v,
            "spur",
            &[first.clone(), second.clone(), seat],
            &token("current"),
        );
        v["attachment_picks"] = json!([first, first]);
        assert_eq!(
            Selection::from_params(&v).check(2, with_current),
            Err(DUPLICATE)
        );
        v["attachment_picks"] = json!([second, first]);
        v["attachment_revision"] = json!(token("stale").to_string());
        assert_eq!(
            Selection::from_params(&v).check(2, with_current),
            Err(STALE)
        );
        v["attachment_revision"] = json!(token("current").to_string());
        v["seat_picks"] = json!([]);
        v["attachment_picks"] = json!([]);
        assert_eq!(
            Selection::from_params(&v).check(2, with_current).unwrap(),
            &[first, second]
        );
    }

    #[test]
    fn shaft_spacing_projects_antiparallel_axes_and_checks_fixed_stations() {
        let datum = |point, axis, station| Datum {
            shaft: Shaft { point, axis },
            station,
            owner: 0,
            snap: Value::Null,
        };
        let mut datums = ResolvedDatums {
            datums: vec![
                datum([4., 7., 13.], [0., 0., 1.], true),
                datum([54., 7., -3.], [0., 0., -1.], false),
            ],
            token: Value::Null,
            picks: Vec::new(),
        };
        assert_eq!(datums.shaft_center().unwrap(), 50.);
        datums.datums[1].station = true;
        assert!(datums.shaft_center().is_err());
        datums.datums[1].shaft.point = [4., 7., 13.];
        assert!(datums.shaft_center().is_err());
        datums.datums[1].shaft = Shaft {
            point: [54., 7., 13.],
            axis: [1., 0., 0.],
        };
        assert!(datums.shaft_center().is_err());
    }

    #[test]
    fn manual_picks_replace_the_entire_ordered_preselection() {
        let default = json!([{"type":"axis","name":"First"}, {"type":"axis","name":"Second"}]);
        let mut v = binding(default.clone(), "current");
        v["attachment_picks"] = json!([]);
        assert_eq!(
            Selection::from_params(&v).check(2, with_current).unwrap(),
            default.as_array().unwrap()
        );

        let station = json!({"type":"placed_sketch_point","sketch":7,"id":"l1.start","path":[9]});
        let rim = json!({"type":"edge","body":"Bearing","index":3});
        v["attachment_picks"] = json!([rim]);
        assert_eq!(
            Selection::from_params(&v).check(2, with_current),
            Err(COUNT)
        );
        let hint = feedback("rack-pinion", &v, Lang::En, with_current).unwrap();
        assert_eq!(
            hint,
            "Form selection · 1/2. Next reference rack travel guide."
        );

        v["attachment_picks"] = json!([rim, station]);
        assert_eq!(
            Selection::from_params(&v).check(2, with_current).unwrap(),
            &[rim, station]
        );
        v["attachment_picks"] = Value::Null;
        assert_eq!(
            Selection::from_params(&v).check(2, with_current),
            Err(BAD_PICKS)
        );
    }

    #[test]
    fn duplicate_geometry_identity_ignores_hit_position_and_sketch_encoding() {
        for picks in [
            json!([{"type":"face","body":"Bearing","index":3,"point":[1,2,3]},
                   {"kind":"face","body":"Bearing","index":3,"point":[4,5,6]}]),
            json!([{"type":"edge","body":"Bearing","index":2,"point":[1,2,3]},
                   {"type":"edge","body":"Bearing","index":2,"point":[4,5,6]}]),
            json!([{"type":"axis","name":"Shaft"},{"type":"axis","name":"Shaft","feature":42}]),
            json!([{"type":"external_sketch_point","sketch":7,"id":"l1.start"},
                   {"type":"sketch_point","id":"7:l1.start"}]),
        ] {
            let v = binding(picks, "current");
            assert_eq!(
                Selection::from_params(&v).check(2, with_current),
                Err(DUPLICATE)
            );
            let hint = feedback("spur", &v, Lang::En, with_current).unwrap();
            assert!(hint.starts_with("Preselection · 2/2."));
            assert!(hint.contains("picked twice"));
        }
    }

    #[test]
    fn feedback_counts_invalid_preselection_and_guides_recovery() {
        let first = json!({"type":"axis","name":"Worm"});
        let second = json!({"type":"face","body":"Bearing","index":2});
        let extra = json!({"type":"body","body":"Housing"});
        let v = binding(json!([first, second, extra]), "current");
        assert_eq!(
            Selection::from_params(&v).check(2, with_current),
            Err(COUNT)
        );
        let hint = feedback("worm-family", &v, Lang::En, with_current).unwrap();
        assert_eq!(
            hint,
            "Preselection · 3/2. For preselection, pick all shaft or guide references in order, then add the allowed number of planar ends, shoulders or round rims. Re-pick worm shaft → wheel shaft."
        );

        let mut v = binding(json!([first, extra]), "current");
        assert_eq!(
            Selection::from_params(&v).check(2, with_current),
            Err(BAD_PICKS)
        );
        assert!(
            feedback("worm-family", &v, Lang::Ru, with_current)
                .unwrap()
                .contains("Замените выбор")
        );

        v["attachment_picks"] = json!([first, second]);
        let hint = feedback("worm-family", &v, Lang::En, with_current).unwrap();
        assert!(hint.starts_with("Form selection · 2/2. worm shaft (axis) → wheel shaft (face)."));
        assert!(hint.contains("Selection complete. Fit is checked during the build."));

        let v = binding(json!([first]), "current");
        assert_eq!(
            Selection::from_params(&v).check(2, with_current),
            Err(COUNT)
        );
        assert!(
            feedback("worm-family", &v, Lang::En, with_current)
                .unwrap()
                .contains("worm shaft → wheel shaft")
        );
    }

    #[test]
    fn stale_manual_or_preselected_picks_require_reopening() {
        let picks = json!([{"type":"axis","name":"Common"}]);
        let mut v = binding(picks.clone(), "stale");
        for manual in [false, true] {
            if manual {
                v["attachment_picks"] = picks.clone();
            }
            assert_eq!(
                Selection::from_params(&v).check(1, with_current),
                Err(STALE)
            );
            assert!(
                feedback("planetary-draft", &v, Lang::En, with_current)
                    .unwrap()
                    .contains("Reopen the form")
            );
        }
        v["attachment_revision"] = json!("broken");
        assert_eq!(
            Selection::from_params(&v).check(1, with_current),
            Err(MISSING_TOKEN)
        );
        v["attachment_revision"] = json!(token("current").to_string());
        assert_eq!(
            Selection::from_params(&v).check(1, with_current),
            Err(STALE)
        );
        v["attachment_binding"] =
            json!(json!({"picks":picks,"token":token("current")}).to_string());
        assert!(Selection::from_params(&v).check(1, with_current).is_ok());
        v["attachment_revision"] = json!(token("stale").to_string());
        v["attachment_picks"] = json!([]);
        assert_eq!(
            Selection::from_params(&v).check(1, with_current),
            Err(STALE)
        );
        v["attachment_binding"] = json!("[]");
        assert_eq!(
            Selection::from_params(&v).check(1, with_current),
            Err(BAD_PICKS)
        );
    }

    #[test]
    fn feedback_is_scoped_to_attached_canonical_families() {
        let no_picks = json!({"build_mode":"attached"});
        for (entry, expected) in [
            ("spur", "0/2. Pick pinion shaft."),
            ("bevel-family", "0/2. Pick pinion shaft."),
            ("worm-family", "0/2. Pick worm shaft."),
            ("rack-pinion", "0/2. Pick pinion shaft."),
            ("planetary-draft", "0/1. Pick common sun and ring axis."),
            ("cycloidal-draft", "0/1. Pick common input and output axis."),
        ] {
            assert!(
                binding_feedback(entry, &no_picks, Lang::En)
                    .unwrap()
                    .ends_with(expected)
            );
            assert!(binding_feedback(entry, &json!({"build_mode":"parts"}), Lang::Ru).is_none());
        }
        for entry in ["new-cylindrical", "en-spur", "axis-tools"] {
            assert!(binding_feedback(entry, &no_picks, Lang::En).is_none());
        }
    }

    fn datum(point: V, axis: V, station: bool) -> Datum {
        Datum {
            shaft: Shaft { point, axis },
            station,
            owner: 0,
            snap: Value::Null,
        }
    }

    #[test]
    fn rack_registers_the_pitch_line_not_the_rack_body_origin() {
        let local = [
            Shaft {
                point: [0.; 3],
                axis: [0., 0., 1.],
            },
            Shaft {
                point: [0., -20., 0.],
                axis: [1., 0., 0.],
            },
        ];
        let mut picks = [
            datum([17., 8., 9.], [1., 0., 0.], false),
            datum([7., 30., -11.], [0., -1., 0.], false),
        ];
        let m = register(&local, &picks).unwrap();
        assert_eq!(transform(m, local[0].point, true), [7., 8., 9.]);
        assert_eq!(transform(m, local[1].point, true), [7., 8., -11.]);
        assert_eq!(transform(m, local[1].axis, false), [0., 1., 0.]);
        picks[1].shaft.point[2] += 0.05;
        assert!(register(&local, &picks).is_err());
    }

    #[test]
    fn bevel_intersects_supporting_lines_but_does_not_slide_a_selected_point() {
        let local = [
            Shaft {
                point: [0.; 3],
                axis: [0., 0., 1.],
            },
            Shaft {
                point: [0.; 3],
                axis: [1., 0., 0.],
            },
        ];
        let mut picks = [
            datum([4., 11., 20.], [0., 1., 0.], false),
            datum([9., 3., 20.], [1., 0., 0.], false),
        ];
        let m = register(&local, &picks).unwrap();
        assert_eq!(transform(m, [0.; 3], true), [4., 3., 20.]);
        picks[1].station = true;
        assert!(register(&local, &picks).is_err());
    }

    #[test]
    fn native_construction_axis_id_must_match_an_unambiguous_name() {
        let axis = json!({"id":8,"name":"X","type":"ConstructionAxis","suppressed":false,"rolled_back":false});
        let mut doc = json!({"timeline":[axis]});
        assert_eq!(axis_feature(&doc, "X", None).unwrap(), None);
        assert_eq!(axis_feature(&doc, "X", Some(8)).unwrap(), Some(8));
        assert!(axis_feature(&doc, "X", Some(9)).is_err());
        doc["timeline"].as_array_mut().unwrap().push(axis);
        assert!(axis_feature(&doc, "X", Some(8)).is_err());
    }

    #[test]
    fn definition_id_is_never_used_as_occurrence_or_as_ground() {
        let mut tree = json!({"components":[
            {"id":0,"sketches":["Deck"]},
            {"id":1,"sketches":["Pilot"],"occurrences":[{"id":8,"component":1,"parent":0}]}
        ]});
        assert_eq!(owner(&tree, "sketches", "Deck").unwrap(), 0);
        assert_eq!(owner(&tree, "sketches", "Pilot").unwrap(), 8);
        tree["components"][1]["occurrences"][0]["parent"] = json!(3);
        assert!(owner(&tree, "sketches", "Pilot").is_err());
        tree["components"][1]["occurrences"] = json!([
            {"id":8,"component":1,"parent":0}, {"id":18,"component":1,"parent":0}
        ]);
        assert!(owner(&tree, "sketches", "Pilot").is_err());
    }
}
