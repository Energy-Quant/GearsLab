//! Registration of a mechanism's local shafts to native, re-solvable joint origins.
//! The user's parts never get moved or grounded by GearLab.
use crate::{PluginError, axes::Matrix, design_token, field, host, invalid, require_clean_joint};
use serde_json::{Value, json};
use std::collections::BTreeSet;

type V = [f64; 3];
type Result<T> = std::result::Result<T, PluginError>;
pub const IDENTITY: Matrix = [[1., 0., 0., 0.], [0., 1., 0., 0.], [0., 0., 1., 0.]];
const MM: f64 = 1e-5;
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

fn bad(message: &str) -> PluginError {
    field(invalid("attachment_picks", message))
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
        Err(bad("Не удалось определить направление базы."))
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
            .ok_or_else(|| bad("Хост не вернул конечную трёхмерную геометрию базы."))
    };
    Ok([get(0)?, get(1)?, get(2)?])
}
fn list<'a>(v: &'a Value, key: &str) -> Result<&'a [Value]> {
    v[key]
        .as_array()
        .map(Vec::as_slice)
        .ok_or_else(|| bad("Ответ хоста не содержит требуемый список."))
}
fn text<'a>(v: &'a Value, key: &str) -> Result<&'a str> {
    v[key]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| bad("Нет идентификатора выбранной геометрии."))
}
fn only<'a>(mut iter: impl Iterator<Item = &'a Value>) -> Result<&'a Value> {
    iter.next().filter(|_| iter.next().is_none())
        .ok_or_else(|| bad("База отсутствует или неоднозначна. Выберите геометрию единственного экземпляра в корне сборки."))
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
    if local.len() != targets.len() || !(1..=2).contains(&local.len()) {
        return Err(bad(
            "Число выбранных баз не соответствует числу осей этого механизма.",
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
    if lines.len() == 1 {
        return Ok(rigid(
            basis(a.axis, square(a.axis))?,
            basis(b.shaft.axis, square(b.shaft.axis))?,
            a.point,
            b.shaft.point,
        ));
    }
    let c = lines[1];
    let d = &targets[1];
    let parallel = len(cross(a.axis, c.axis)) < ANG;
    if parallel != (len(cross(b.shaft.axis, d.shaft.axis)) < ANG) {
        return Err(bad(
            "Угол между выбранными базами не соответствует осям передачи.",
        ));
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
                let sb = basis(u, sub(d.shaft.point, b.shaft.point))?;
                if d.station && !b.station {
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
            if lines.iter().zip(targets).all(|(s, t)| {
                let delta = sub(transform(m, s.point, true), t.shaft.point);
                let off = if t.station {
                    delta
                } else {
                    perp(delta, t.shaft.axis)
                };
                len(off) < MM && len(cross(transform(m, s.axis, false), t.shaft.axis)) < ANG
            }) {
                return Ok(m);
            }
        }
    }
    Err(bad(
        "Межосевое, угол или положение выбранной точки вдоль оси не совпадает с расчётной компоновкой.",
    ))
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
        ));
    }
    occ["id"]
        .as_u64()
        .ok_or_else(|| bad("Нет экземпляра-владельца базы."))
}
fn at_index<'a>(reply: &'a Value, key: &str, pick: &Value) -> Result<&'a Value> {
    let i = pick["index"]
        .as_u64()
        .ok_or_else(|| bad("Нет индекса выбранной грани или кромки."))?;
    only(
        list(reply, key)?
            .iter()
            .filter(|row| row["index"].as_u64() == Some(i)),
    )
}
fn resolve(pick: &Value, tree: &Value) -> Result<Datum> {
    let kind = text(pick, "type")?;
    let (p, z, station, occ, snap) = match kind {
        "axis" => {
            let name = text(pick, "name")?;
            let occ = if matches!(name, "X" | "Y" | "Z") {
                0
            } else {
                owner(tree, "features", name)?
            };
            let r = host(
                "inspect.measure",
                json!({"items":[{"type":"axis","name":name}]}),
            )?;
            let line = &r["items"][0];
            (
                vec3(&line["origin"])?,
                vec3(&line["direction"])?,
                false,
                occ,
                json!({"axis":name}),
            )
        }
        "face" | "edge" => {
            let body = text(pick, "body")?;
            let occ = owner(tree, "bodies", body)?;
            let faces = host("model.faces", json!({"body":body}))?;
            if kind == "face" {
                let f = at_index(&faces, "faces", pick)?;
                if f["exact"] != true || f["surface_type"] != "cylinder" {
                    return Err(bad("Выберите цилиндрическую грань с устойчивым именем."));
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
                let edge = at_index(&edges, "edges", pick)?;
                let parts = text(edge, "name")?.split('|').collect::<Vec<_>>();
                if parts.len() != 2 {
                    return Err(bad("Нужна круглая кромка между цилиндром и его торцом."));
                }
                let adjacent = list(&faces, "faces")?.iter().filter(|f| {
                    f["exact"] == true && f["name"].as_str().is_some_and(|n| parts.contains(&n))
                });
                let wall = only(adjacent.clone().filter(|f| f["surface_type"] == "cylinder"))?;
                let end = only(adjacent.filter(|f| f["surface_type"] == "plane"))?;
                let cyl = &wall["cylinder"];
                let z = unit(vec3(&cyl["axis"])?)?;
                if len(cross(z, unit(vec3(&end["plane_normal"])?)?)) > ANG {
                    return Err(bad("Кромка не является круглым торцом цилиндра."));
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
        "external_sketch_point" | "sketch_point" | "placed_sketch_point" => {
            let id = text(pick, "id")?;
            let (sketch, id) = if let Some(sk) = pick["sketch"].as_u64() {
                (sk, id)
            } else {
                id.split_once(':')
                    .and_then(|(sk, id)| Some((sk.parse().ok()?, id)))
                    .ok_or_else(|| bad("Выберите точку завершённого плоского эскиза."))?
            };
            let sk = host("sketch.inspect", json!({"sketch":sketch}))?;
            let occ = owner(tree, "sketches", text(&sk, "name")?)?;
            if let Some(path) = pick.get("path")
                && path != &json!([occ])
            {
                return Err(bad("Экземпляр точки эскиза не совпадает с владельцем."));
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
        _ => {
            return Err(bad(
                "Нужны ось, цилиндр, круглая торцевая кромка или точка плоского эскиза (ось — его нормаль).",
            ));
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

pub fn capture() -> Result<String> {
    let selection = host("selection.get", json!({"detail":false}))?;
    let picks = list(&selection, "items")?;
    if !(1..=2).contains(&picks.len()) {
        return Err(bad(
            "Выберите одну центральную базу или две базы в порядке валов.",
        ));
    }
    Ok(json!({"picks":picks,"token":design_token()?}).to_string())
}

pub fn prepare(v: &Value, shafts: &[Shaft]) -> Result<Attachment> {
    let token = design_token()?;
    let stored: Value;
    let (picks, expected) = if let Some(raw) = v
        .get("attachment_picks")
        .filter(|x| !x.as_array().is_some_and(Vec::is_empty))
    {
        let rev = v["attachment_revision"]
            .as_str()
            .ok_or_else(|| bad("Откройте форму заново: нет ревизии баз."))?;
        stored = serde_json::from_str(rev).map_err(|_| bad("Повреждена ревизия выбранных баз."))?;
        (raw, &stored)
    } else {
        let raw = v["attachment_binding"]
            .as_str()
            .ok_or_else(|| bad("Выберите базы привязки."))?;
        stored = serde_json::from_str(raw).map_err(|_| bad("Повреждена сохранённая привязка."))?;
        (&stored["picks"], &stored["token"])
    };
    if *expected != token {
        return Err(bad(
            "Документ изменился после выбора баз. Откройте форму и выберите их заново.",
        ));
    }
    let picks = picks
        .as_array()
        .filter(|p| p.len() == shafts.len() && (1..=2).contains(&p.len()))
        .ok_or_else(|| bad("Число выбранных баз не соответствует механизму."))?;
    let tree = host("component.list", json!({}))?;
    if tree["active"].as_u64() != Some(0) || !list(&tree, "pending_moves")?.is_empty() {
        return Err(bad(
            "Активируйте корень и завершите перемещения перед привязкой.",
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
            return Err(bad("В документе уже есть одноимённая опора GearLab."));
        }
        let datum = resolve(pick, &tree)?;
        if !connected.contains(&datum.owner) {
            return Err(bad(
                "Владелец базы плавает. Сначала соедините его с неподвижной частью сборки.",
            ));
        }
        datums.push(datum);
    }
    Ok(Attachment {
        frame: register(shafts, &datums)?,
        datums,
    })
}

fn mount_name(i: usize) -> String {
    format!("GearLab mount {}", i + 1)
}
impl Attachment {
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
                let id = component["occurrence"]
                    .as_u64()
                    .ok_or_else(|| bad("Нет экземпляра новой опоры."))?;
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
        return Err(PluginError::Trap("Motion Study недоступен в предварительном просмотре.".into()));
    }
    if crate::craft::plugin::control::cancelled() { return Err(PluginError::Cancelled); }
    if !end_degrees.is_finite() || end_degrees.abs() < 1e-8 {
        return Err(bad("Нет диапазона угла для анимации."));
    }
    let mut result = host(
        "motion.study",
        json!({"name":"GearLab motion","steps":120,
        "keys":[{"joint":driver,"index":0,"points":[[0,0.0],[120,end_degrees]]}]}),
    )?;
    if result["study"].as_u64().is_none() || result["steps"] != 120 || result["keys"] != 1 {
        return Err(PluginError::Trap(format!("motion.study: {result}")));
    }
    if crate::craft::plugin::control::cancelled() { return Err(PluginError::Cancelled); }
    let seq = crate::playback::request(result["study"].as_u64().unwrap(), "attached")?;
    result["request_seq"] = json!(seq);
    result["name"] = json!("GearLab motion");
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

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
