//! Stock added beneath the existing bevel trim. Coordinates are radius and
//! local axial station in mm, in the same frame as the tooth-generating blank.

use crate::bevel::backing::Requirement;
use crate::spur::{Invalid, invalid, tr, trf};
use crate::{PluginError, field, host};
use serde_json::{Value, json};

const MODEL_MARGIN_MM: f64 = 0.002;
const MEMBERS: [&str; 2] = ["Pinion", "Wheel"];

pub(crate) fn sizing(
    teeth: [u32; 2],
    mean_diameters: [f64; 2],
    beta: Option<f64>,
) -> Result<Requirement, Invalid> {
    Requirement::for_pair(teeth, mean_diameters, beta).ok_or_else(|| {
        invalid(
            "outer_module_mm",
            tr(
                "Не удалось рассчитать минимальную толщину под впадиной зуба.",
                "Could not size the minimum backing beneath the tooth root.",
            ),
        )
    })
}

pub(crate) struct Stock {
    meridian: [[f64; 2]; 5],
    old_back: [f64; 2],
    pub seats: [f64; 2],
}

impl Stock {
    pub fn new(
        member: usize,
        trim: &[[f64; 2]],
        delta: f64,
        requirement: Requirement,
    ) -> Result<Self, Invalid> {
        let [front_axis, front_rim, .., heel_tip, heel, back_axis] = trim else {
            unreachable!("bevel trim meridians have at least six vertices");
        };
        let [radius, rear] = *heel;
        let front = front_axis[1];
        let depth = requirement.minimum_mm + MODEL_MARGIN_MM;
        let available_radius = front_rim[0].min(radius);
        if available_radius.is_finite() && available_radius < depth {
            let member = member_name(member);
            let minimum = requirement.minimum_mm;
            return Err(invalid(
                "face_width_mm",
                trf!(
                    "{member}: не удаётся обеспечить {minimum:.3} мм сплошного материала под впадиной зуба. Доступный радиус сердцевины у ограничивающего торца — {available_radius:.3} мм. С припуском требуется {depth:.3} мм. Уменьшите ширину венца или увеличьте заготовку.",
                    "{member}: cannot provide {minimum:.3} mm of continuous stock beneath the tooth root. Available core radius at the limiting end: {available_radius:.3} mm. The construction needs {depth:.3} mm including allowance. Reduce face width or increase blank size.",
                ),
            ));
        }
        let overlap = (0.25 * (rear - front)).min(0.1);
        // Keep a full disk for normal rays even if they cross the axis. Taper
        // no faster than the least inward radial motion per unit axial motion:
        // cot(delta) for the cone, and at least cot(delta) for the hyperboloid.
        let max_taper = 1. / delta.tan();
        let taper = max_taper.min((radius - depth) / depth);
        let back_radius = radius - depth * taper;
        if !(front_rim[0] >= depth
            && front_rim[1] == front
            && back_axis == &[0., rear]
            && heel_tip[1] < rear
            && overlap > MODEL_MARGIN_MM
            && taper >= 0.
            && back_radius >= requirement.minimum_mm
            && trim_contains_inward_rays(trim))
        {
            return Err(too_thin(member, requirement.minimum_mm));
        }
        let back = rear + depth;
        Ok(Self {
            meridian: [
                [0., rear - overlap],
                [radius - 2. * overlap, rear - overlap],
                [radius, rear],
                [back_radius, back],
                [0., back],
            ],
            old_back: *heel,
            seats: [front, back],
        })
    }

    pub fn add(&self, name: &str) -> Result<u64, PluginError> {
        let index = usize::from(name == MEMBERS[1]);
        // A full planar disk is the interface between original trim and stock.
        // Match it by area, axis and station before using it as a support bound.
        let [radius, old_rear] = self.old_back;
        if !has_back_disk(name, radius, old_rear)? {
            return Err(field(too_thin(
                index,
                self.seats[1] - old_rear - MODEL_MARGIN_MM,
            )));
        }
        let before = volume(name)?;
        let sketch = format!("{name} root backing meridian");
        let id = host(
            "sketch.create",
            json!({"plane":{"origin":[0,0,0],"x_dir":[1,0,0],"y_dir":[0,0,1]},"frame":"component","name":sketch}),
        )?["sketch"].as_u64().ok_or_else(|| PluginError::Trap("sketch.create missing sketch id".into()))?;
        host(
            "sketch.line",
            json!({"points":self.meridian,"closed":true,"connect":false}),
        )?;
        host("sketch.finish", json!({}))?;
        host(
            "solid.revolve",
            json!({"sketch":id,"axis":"y","angle":360,"operation":"join","targets":[name],"name":format!("{name} root backing")}),
        ).map_err(|_| field(too_thin(index, self.seats[1] - old_rear - MODEL_MARGIN_MM)))?;
        let [back_radius, back] = self.meridian[3];
        let added = std::f64::consts::PI / 3.
            * (back - old_rear)
            * (radius * radius + radius * back_radius + back_radius * back_radius);
        let after = volume(name)?;
        if (after - before - added).abs() > 5e-7 * added || !has_back_disk(name, back_radius, back)?
        {
            return Err(field(invalid(
                "face_width_mm",
                tr(
                    "Не удалось подтвердить объединение подложки с венцом и её наружную плоскую опору.",
                    "Could not verify the backing union and its external planar seat.",
                ),
            )));
        }
        Ok(id)
    }

    fn envelope(&self) -> [[f64; 2]; 4] {
        [
            [0., self.old_back[1]],
            self.meridian[2],
            self.meridian[3],
            self.meridian[4],
        ]
    }
}

fn member_name(member: usize) -> &'static str {
    if member == 0 {
        tr("Шестерня", "Pinion")
    } else {
        tr("Колесо", "Wheel")
    }
}

fn too_thin(member: usize, minimum: f64) -> Invalid {
    let member = member_name(member);
    invalid(
        "face_width_mm",
        trf!(
            "{member}: не удаётся обеспечить {minimum:.3} мм сплошного материала под впадиной зуба. Измените геометрию пары.",
            "{member}: cannot provide {minimum:.3} mm of continuous stock beneath the tooth root. Change the pair geometry.",
        ),
    )
}

fn volume(name: &str) -> Result<f64, PluginError> {
    let reply = host("inspect.measure", json!({"bodies":[name]}))?;
    if let Some(bodies) = reply["bodies"].as_array()
        && let [body] = bodies.as_slice()
        && body["name"] == name
        && body["closed"] == true
        && body["kernel"]["shells"] == 1
        && let Some(volume) = body["volume_mm3"].as_f64()
        && volume.is_finite()
        && volume > 0.
    {
        return Ok(volume);
    }
    Err(field(invalid(
        "face_width_mm",
        trf!(
            "{name}: заготовка венца должна быть одним замкнутым телом.",
            "{name}: the gear blank must be one closed solid.",
        ),
    )))
}

fn has_back_disk(name: &str, radius: f64, station: f64) -> Result<bool, PluginError> {
    let reply = host("model.faces", json!({"body":name}))?;
    let area = std::f64::consts::PI * radius * radius;
    Ok(reply["faces"].as_array().is_some_and(|faces| {
        let planar_area: f64 = faces
            .iter()
            .filter(|face| {
                face["surface_type"] == "plane"
                    && face["exact"] == true
                    && face["plane_normal"][2]
                        .as_f64()
                        .is_some_and(|nz| nz > 1. - 1e-8)
                    && face["point"][2]
                        .as_f64()
                        .is_some_and(|z| (z - station).abs() < 1e-5)
            })
            .filter_map(|face| face["area"].as_f64())
            .sum();
        (planar_area - area).abs() < 2e-6 * area
    }))
}

/// In the trim frame, hypoid reference slopes increase monotonically with cone
/// distance. The conical case has a constant slope. Every inward ray in that
/// interval points into the toe, the outer stock boundary and the heel, so
/// no edge of the trim can interrupt its path to the rear interface.
fn trim_contains_inward_rays(trim: &[[f64; 2]]) -> bool {
    let slope = |deep: [f64; 2], tip: [f64; 2]| (deep[1] - tip[1]) / (tip[0] - deep[0]);
    let toe = slope(trim[1], trim[2]);
    let heel = slope(trim[trim.len() - 2], trim[trim.len() - 3]);
    toe.is_finite()
        && heel.is_finite()
        && toe > 0.
        && heel + 1e-10 >= toe
        && trim[2..trim.len() - 2]
            .windows(2)
            .all(|p| p[1][0] >= p[0][0] && p[1][1] > p[0][1])
}

/// Bounding exterior half-planes of a meridian hull. Retain the enclosing
/// planes only, so a nonconvex trim meridian cannot understate mate stock.
struct Envelope {
    planes: Vec<[f64; 3]>,
    bounds: [[f64; 2]; 3],
    axis: [f64; 2],
    offset: f64,
}

impl Envelope {
    fn new(vertices: &[[f64; 2]], axis: [f64; 2], offset: f64, tip_cone: Option<f64>) -> Self {
        let [s, c] = axis;
        let r = vertices.iter().map(|p| p[0]).fold(0., f64::max);
        let z0 = vertices.iter().map(|p| p[1]).fold(f64::INFINITY, f64::min);
        let z1 = vertices
            .iter()
            .map(|p| p[1])
            .fold(f64::NEG_INFINITY, f64::max);
        let spread = |axial: f64, radial: f64| {
            let (lo, hi) = if axial >= 0. { (z0, z1) } else { (z1, z0) };
            [lo * axial - r * radial.abs(), hi * axial + r * radial.abs()]
        };
        let mut planes = Vec::new();
        for (i, &[ra, za]) in vertices.iter().enumerate() {
            for &[rb, zb] in &vertices[i + 1..] {
                let dr = rb - ra;
                let dz = zb - za;
                let len = dr.hypot(dz);
                if len == 0. {
                    continue;
                }
                for sign in [-1., 1.] {
                    let a = sign * dz / len;
                    let b = -sign * dr / len;
                    let limit = a * ra + b * za;
                    if vertices.iter().all(|[r, z]| a * r + b * z <= limit + 1e-8) {
                        planes.push([a, b, limit]);
                    }
                }
            }
        }
        if let Some(cone) = tip_cone {
            planes.push([1., -cone, 0.]);
        }
        Self {
            planes,
            bounds: [spread(s, c), [offset - r, offset + r], spread(c, s)],
            axis,
            offset,
        }
    }

    fn excludes(&self, bounds: [[f64; 2]; 3]) -> bool {
        let [x, [y0, y1], z] = bounds;
        let [s, c] = self.axis;
        let linear = |a: f64, b: f64| {
            let end = |v, sign: f64| usize::from((v == 1) == (sign >= 0.));
            [
                a * x[end(0, a)] + b * z[end(0, b)],
                a * x[end(1, a)] + b * z[end(1, b)],
            ]
        };
        let [z0, z1] = linear(s, c);
        let distance = |[lo, hi]: [f64; 2]| [(lo.max(0.)).max(-hi), lo.abs().max(hi.abs())];
        let [r00, r01] = distance(linear(c, -s));
        let [r10, r11] = distance([y0 - self.offset, y1 - self.offset]);
        let r0 = r00.hypot(r10);
        let r1 = r01.hypot(r11);
        self.planes.iter().any(|&[a, b, d]| {
            a * if a >= 0. { r0 } else { r1 } + b * if b >= 0. { z0 } else { z1 } > d + 1e-5
        })
    }
}

/// Prove clearance of the added volume against the rotating trim envelopes.
/// A conservative Cartesian subdivision retains every possible intersection.
fn separated(first: &Envelope, second: &Envelope) -> bool {
    let bounds = std::array::from_fn(|i| {
        [
            first.bounds[i][0].max(second.bounds[i][0]),
            first.bounds[i][1].min(second.bounds[i][1]),
        ]
    });
    if bounds.iter().any(|&[a, b]| a > b) {
        return true;
    }
    let mut pending = vec![bounds];
    for _ in 0..50_000 {
        let Some(cell) = pending.pop() else {
            return true;
        };
        if first.excludes(cell) || second.excludes(cell) {
            continue;
        }
        let widths = cell.map(|[a, b]| b - a);
        let i = (0..3)
            .max_by(|&a, &b| widths[a].total_cmp(&widths[b]))
            .unwrap();
        if widths[i] < 0.001 {
            return false;
        }
        let mut lo = cell;
        let mut hi = cell;
        let mid = 0.5 * (cell[i][0] + cell[i][1]);
        lo[i][1] = mid;
        hi[i][0] = mid;
        pending.extend([lo, hi]);
    }
    false
}

pub(crate) fn check_pair(
    stock: &[Stock; 2],
    trims: [&[[f64; 2]]; 2],
    tip_cones: [Option<f64>; 2],
    sigma: f64,
    offset: f64,
) -> Result<(), Invalid> {
    let (s, c) = sigma.sin_cos();
    let axes = [[0., 1.], [s, c]];
    let origin = [0., offset];
    let blanks = [0, 1].map(|i| Envelope::new(trims[i], axes[i], origin[i], tip_cones[i]));
    let backs = [0, 1].map(|i| Envelope::new(&stock[i].envelope(), axes[i], origin[i], None));
    if separated(&backs[0], &blanks[1])
        && separated(&backs[1], &blanks[0])
        && separated(&backs[0], &backs[1])
    {
        return Ok(());
    }
    Err(invalid(
        "face_width_mm",
        tr(
            "Не удалось подтвердить зазор подложки венца при вращении пары. Измените геометрию пары.",
            "Could not establish running clearance for the root backing. Change the pair geometry.",
        ),
    ))
}

pub(crate) fn report(requirement: Requirement, stock: &[Stock; 2]) -> Value {
    json!({
        "basis": if requirement.uses_transverse_bound {"mean_transverse_module_upper_bound"} else {"mean_normal_module"},
        "sizing_module_mm": requirement.module_for_sizing_mm,
        "members": ([0, 1]).map(|i| json!({
            "member": MEMBERS[i],
            "minimum_required_mm": requirement.minimum_mm,
            "added_axial_stock_mm": stock[i].seats[1] - stock[i].old_back[1],
            "meridian_stock_envelope_lower_bound_mm": requirement.minimum_mm,
            "back_seat_z_mm": stock[i].seats[1],
            "toe_seat_z_mm": stock[i].seats[0],
            "under_root_brep_measured": false
        })),
        "bound_scope": "original_trim_and_reinforcement_envelopes",
        "stock_envelope_clearance_verified": true
    })
}

pub(crate) fn hide_sketch(created: &Value, id: u64) -> Result<(), PluginError> {
    let group = host(
        "browser.group",
        json!({
            "component": created["component"],
            "folder": "sketches",
            "name": tr("Подложка венца", "Root backing"),
            "items": [id.to_string()]
        }),
    )?["group"]
        .as_u64()
        .ok_or_else(|| PluginError::Trap("browser.group missing group id".into()))?;
    let occurrence = created["occurrence"]
        .as_u64()
        .ok_or_else(|| PluginError::Trap("component.create missing occurrence".into()))?;
    host(
        "browser.visibility",
        json!({"visible":false,"tree_folders":[format!("o:{occurrence}/g{group}")]}),
    )?;
    Ok(())
}
