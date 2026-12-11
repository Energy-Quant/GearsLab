//! Straight rack and involute pinion: analytical draft, native solids and rack-pinion kinematics.
use crate::spur::{Gear, Invalid, invalid, tr, trf};
use crate::tooth_catalog::module_and_profile;
use crate::{PluginError, Progress, field, host, outline, preview, reference};
use serde_json::{Value, json};
use std::f64::consts::{FRAC_PI_2, PI};

pub(crate) const ENTRY: &str = "rack-pinion";
pub(crate) const PINION: &str = "Pinion";
pub(crate) const RACK: &str = "Rack";
pub(crate) const DRIVER: &str = "Pinion shaft";
pub(crate) const SLIDER: &str = "Rack slide";
const METHOD: &str = "involute_pinion_x0_straight_rack_v1";

pub(crate) fn handles(entry: &str) -> bool {
    entry == ENTRY
}

/// Solved pair in the local frame: pinion axis +Z through the origin, rack pitch line
/// y = -r, rack travel +X, rack teeth towards +Y, a rack space centred on x = 0 and a pinion
/// tooth centred on -90°. Both members span z = 0..width.
#[derive(Clone, Debug)]
pub(crate) struct Rack {
    pub module: f64,
    pub alpha: f64,
    pub addendum: f64,
    pub clearance: f64,
    pub width: f64,
    pub backlash: f64,
    pub pinion: Gear,
    pub bore: f64,
    pub teeth: u32,
    pub back: f64,
    pub x0: f64,
    pub x1: f64,
    pub tip_half: f64,
    pub root_half: f64,
    pub contact_ratio: f64,
    pub stroke: [f64; 2],
}

impl Rack {
    pub(crate) fn solve(v: &Value) -> Result<Self, Invalid> {
        let number = |key: &'static str, default: f64, min: f64, max: f64| {
            v.get(key)
                .map_or(Some(default), Value::as_f64)
                .filter(|x| (min..=max).contains(x))
                .ok_or_else(|| {
                    invalid(
                        key,
                        trf!("Допустимый диапазон: {min}–{max}.", "Allowed range: {min}–{max}."),
                    )
                })
        };
        let whole = |key: &'static str, default: f64, min: f64, max: f64| {
            let x = number(key, default, min, max)?;
            if x.fract() == 0.0 {
                Ok(x as u32)
            } else {
                Err(invalid(
                    key,
                    tr("Введите целое число зубьев.", "Enter a whole number of teeth."),
                ))
            }
        };
        let (m, angle_deg, ha, c) = module_and_profile(v)?;
        let alpha = angle_deg.to_radians();
        let z = whole("pinion_teeth", 20.0, 6.0, 100.0)?;
        // Zero shift: the rack tip line must not pass the interference point of the pinion.
        if f64::from(z) * alpha.sin().powi(2) < 2.0 * ha {
            return Err(invalid(
                "pinion_teeth",
                trf!(
                    "Подрезание шестерни без смещения: нужно не меньше {} зубьев при этом угле и высоте головки.",
                    "Pinion undercut without profile shift: needs at least {} teeth at this angle and addendum.",
                    (2.0 * ha / alpha.sin().powi(2)).ceil()
                ),
            ));
        }
        let teeth = whole("rack_teeth", 24.0, 4.0, 400.0)?;
        let width = number("width_mm", 10.0, 1.0, crate::MAX_FACE_WIDTH_MM)?;
        let backlash = number("backlash_mm", 0.0, 0.0, 2.0)?;
        let back = match number("rack_back_mm", 0.0, 0.0, 200.0)? {
            0.0 => 2.5 * m,
            b if b >= 1.0 => b,
            _ => {
                return Err(invalid(
                    "rack_back_mm",
                    tr(
                        "Оставьте 0 (авто 2,5·m) или задайте от 1 мм.",
                        "Leave 0 (auto 2.5·m) or enter at least 1 mm.",
                    ),
                ));
            }
        };
        let r = 0.5 * m * f64::from(z);
        let pinion = Gear {
            z,
            pitch: r,
            base: r * alpha.cos(),
            tip: r + ha * m,
            root: r - (ha + c) * m,
            half_tooth: PI / (2.0 * f64::from(z)),
        };
        if pinion.half_angle(pinion.tip, alpha) <= 0.0 {
            return Err(invalid(
                "profile",
                tr(
                    "Заострение вершины зуба шестерни: уменьшите высоту головки или угол.",
                    "Pinion tooth tip is pointed: reduce the addendum or the angle.",
                ),
            ));
        }
        let bore = number("bore_mm", 0.0, 0.0, 1000.0)?;
        if bore > 0.0 && 0.5 * bore > pinion.root - m {
            return Err(invalid(
                "bore_mm",
                trf!(
                    "Отверстие не больше {:.3} мм: под впадиной нужен обод не тоньше модуля.",
                    "Bore no larger than {:.3} mm: a rim no thinner than the module is needed under the root.",
                    2.0 * (pinion.root - m)
                ),
            ));
        }
        let p = PI * m;
        let thickness = 0.5 * p - backlash;
        let tip_half = 0.5 * thickness - ha * m * alpha.tan();
        let root_half = 0.5 * thickness + (ha + c) * m * alpha.tan();
        if tip_half < 0.05 * m {
            return Err(invalid(
                "backlash_mm",
                tr(
                    "Вершина зуба рейки заостряется: уменьшите зазор, угол или высоту головки.",
                    "The rack tooth tip becomes pointed: reduce the backlash, angle, or addendum.",
                ),
            ));
        }
        if p - 2.0 * root_half < 0.05 * m {
            return Err(invalid(
                "clearance_coeff",
                tr(
                    "Впадина рейки смыкается у корня: уменьшите угол или радиальный зазор.",
                    "The rack root closes up: reduce the angle or the clearance.",
                ),
            ));
        }
        let x0 = -f64::from(teeth / 2) * p;
        let x1 = x0 + f64::from(teeth) * p;
        // Pinion tip circle crosses the rack tip line at ±reach; keep half a pitch more of teeth.
        let reach = (pinion.tip.powi(2) - (r - ha * m).powi(2)).sqrt() + 0.5 * p;
        let stroke = [reach - x1, -reach - x0];
        if stroke[1] - stroke[0] < p {
            return Err(invalid(
                "rack_teeth",
                trf!(
                    "Рейка слишком коротка для хода: нужно не меньше {} зубьев.",
                    "The rack is too short for the stroke: at least {} teeth are needed.",
                    ((2.0 * reach + p) / p).ceil()
                ),
            ));
        }
        let contact_ratio = ((pinion.tip.powi(2) - pinion.base.powi(2)).sqrt() - r * alpha.sin()
            + ha * m / alpha.sin())
            / (p * alpha.cos());
        Ok(Self {
            module: m,
            alpha,
            addendum: ha,
            clearance: c,
            width,
            backlash,
            pinion,
            bore,
            teeth,
            back,
            x0,
            x1,
            tip_half,
            root_half,
            contact_ratio,
            stroke,
        })
    }

    pub(crate) fn pitch_line(&self) -> f64 {
        -self.pinion.pitch
    }

    pub(crate) fn rack_tip(&self) -> f64 {
        self.pitch_line() + self.addendum * self.module
    }

    pub(crate) fn rack_root(&self) -> f64 {
        self.pitch_line() - (self.addendum + self.clearance) * self.module
    }

    pub(crate) fn rack_bottom(&self) -> f64 {
        self.rack_root() - self.back
    }

    /// Pinion turn per rack travel, degrees per mm (rack +X for +θ about +Z).
    pub(crate) fn deg_per_mm(&self) -> f64 {
        1.0 / self.pinion.pitch.to_radians()
    }

    pub(crate) fn stroke_deg(&self) -> [f64; 2] {
        self.stroke.map(|s| s * self.deg_per_mm())
    }

    pub(crate) fn pinion_outline(&self) -> Vec<[f64; 2]> {
        outline(self.pinion, self.alpha, 0.0, -FRAC_PI_2)
    }

    pub(crate) fn rack_outline(&self) -> Vec<[f64; 2]> {
        let p = PI * self.module;
        let (yt, yr, yb) = (self.rack_tip(), self.rack_root(), self.rack_bottom());
        let mut points = vec![[self.x0, yb], [self.x0, yr]];
        for k in 0..self.teeth {
            let c = self.x0 + (f64::from(k) + 0.5) * p;
            points.extend([
                [c - self.root_half, yr],
                [c - self.tip_half, yt],
                [c + self.tip_half, yt],
                [c + self.root_half, yr],
            ]);
        }
        points.extend([[self.x1, yr], [self.x1, yb]]);
        points
    }

    pub(crate) fn report(&self, v: &Value) -> Value {
        let g = self.pinion;
        let m = self.module;
        let r = g.pitch;
        let [lo, hi] = self.stroke_deg();
        json!({
            "format":1, "type":"rack_and_pinion", "status":"geometry_draft_not_rated", "rated":false,
            "method":METHOD, "profile":v["profile"].as_str().unwrap_or("iso53"), "module_source":v["series"].as_str().unwrap_or("iso"), "module_mm":m, "pressure_angle_deg":self.alpha.to_degrees(),
            "addendum_coeff":self.addendum, "clearance_coeff":self.clearance, "profile_shift":0.0,
            "width_mm":self.width, "nominal_backlash_mm":self.backlash, "contact_ratio":self.contact_ratio,
            "travel_per_rev_mm":2.0*PI*r, "mm_per_rad":r,
            "pinion":{"teeth":g.z,"pitch_diameter_mm":2.0*r,"tip_diameter_mm":2.0*g.tip,
                "root_diameter_mm":2.0*g.root,"base_diameter_mm":2.0*g.base,"bore_mm":self.bore,
                "tooth_thickness_pitch_mm":0.5*PI*m},
            "rack":{"teeth":self.teeth,"pitch_mm":PI*m,"length_mm":self.x1-self.x0,"x_range_mm":[self.x0,self.x1],
                "pitch_line_y_mm":self.pitch_line(),"tip_y_mm":self.rack_tip(),"root_y_mm":self.rack_root(),
                "bottom_y_mm":self.rack_bottom(),"back_mm":self.back,"height_mm":self.rack_tip()-self.rack_bottom(),
                "tooth_thickness_pitch_mm":0.5*PI*m-self.backlash,"tip_land_mm":2.0*self.tip_half,
                "root_space_mm":PI*m-2.0*self.root_half},
            "clearance_mm":self.clearance*m,
            "frame":{"pinion_axis":{"point":[0.0,0.0,0.0],"axis":[0.0,0.0,1.0]},
                "rack_guide":{"point":[0.0,-r,0.0],"axis":[1.0,0.0,0.0]},"z_range_mm":[0.0,self.width]},
            "phase":{"pinion_tooth_deg":-90.0,"rack_space_x_mm":0.0},
            "stroke_mm":self.stroke, "stroke_deg":[lo,hi], "study_end_deg":hi,
            "kinematics":{"driver":DRIVER,"slider":SLIDER,"link":"rack_pinion","radius_mm":r,
                "sign":"+angle about +Z (CCW) moves the rack +X","mm_per_deg":1.0/self.deg_per_mm()},
            "objects":{"pinion":{"component":PINION,"body":PINION,"joint":DRIVER},
                "rack":{"component":RACK,"body":RACK,"joint":SLIDER}}
        })
    }

    fn summary(&self) -> (String, String) {
        let [lo, hi] = self.stroke;
        (
            trf!(
                "z={} · m={} · рейка {} зубьев",
                "z={} · m={} · {} rack teeth",
                self.pinion.z, self.module, self.teeth
            ),
            trf!(
                "d={:.3} мм; оборот = {:.3} мм хода; εα={:.3}. Ось шестерни Z, рейка ходит по X, делительная прямая на {:.3} мм от оси. Рабочий ход {lo:.2} … {hi:.2} мм.",
                "d={:.3} mm; one turn = {:.3} mm of stroke; εα={:.3}. Pinion axis Z, rack travels along X, pitch line at {:.3} mm from the axis. Working stroke {lo:.2} … {hi:.2} mm.",
                2.0 * self.pinion.pitch,
                2.0 * PI * self.pinion.pitch,
                self.contact_ratio,
                self.pinion.pitch
            ),
        )
    }
}

pub(crate) fn area(points: &[[f64; 2]]) -> f64 {
    let n = points.len();
    0.5 * (0..n)
        .map(|i| {
            let [a, b] = [points[i], points[(i + 1) % n]];
            a[0] * b[1] - b[0] * a[1]
        })
        .sum::<f64>()
        .abs()
}

pub(crate) fn fields(_entry: &str, params: &str) -> Result<String, PluginError> {
    let v = reference::input(params)?;
    let patch = match Rack::solve(&v) {
        Ok(rack) => {
            let (value, hint) = rack.summary();
            let [lo, hi] = rack.stroke;
            let [dlo, dhi] = rack.stroke_deg();
            json!({"rack_result":{"value":value,"hint":hint},
                "stroke_result":{"value":trf!("{lo:.2} … {hi:.2} мм", "{lo:.2} … {hi:.2} mm"),
                    "hint":trf!("Шестерня {dlo:.1}° … {dhi:.1}°. В пределах хода зуб шестерни остаётся над зубчатой частью рейки.", "Pinion {dlo:.1}° … {dhi:.1}°. Within the stroke the pinion tooth stays over the toothed part of the rack.")}})
        }
        Err(error) => json!({"rack_result":{"value":tr("Проверьте ввод", "Check the input"),"hint":error.message},
            "stroke_result":{"value":"—"}}),
    };
    Ok(patch.to_string())
}

fn member(name: &str) -> Result<u64, PluginError> {
    host(
        "component.create",
        json!({"name":name,"parent":0,"activate":true,"grounded":false}),
    )?["occurrence"]
        .as_u64()
        .ok_or_else(|| PluginError::Trap(format!("{name} has no occurrence")))
}

fn extrude(
    name: &str,
    points: &[[f64; 2]],
    circles: &[([f64; 2], f64)],
    width: f64,
) -> Result<(), PluginError> {
    let sketch = format!("{name} outline");
    preview::section(&sketch, 0.0, points, circles)?;
    host(
        "solid.extrude",
        json!({"sketch":sketch,"distance":width,"operation":"new","name":format!("{name} draft"),"body_name":name}),
    )?;
    Ok(())
}

enum Frame<'a> {
    Local,
    Attached(&'a crate::attachment::Attachment),
}

impl Frame<'_> {
    fn point(&self, p: [f64; 3]) -> [f64; 3] {
        match self {
            Self::Local => p,
            Self::Attached(att) => att.point(p),
        }
    }

    fn direction(&self, d: [f64; 3]) -> [f64; 3] {
        match self {
            Self::Local => d,
            Self::Attached(att) => att.direction(d),
        }
    }
}

fn joint(
    kind: &str,
    name: &str,
    parent: u64,
    occurrence: u64,
    point: [f64; 3],
    z: [f64; 3],
    limits: [f64; 2],
) -> Result<(), PluginError> {
    let reply = host(
        "joint.as_built",
        json!({"type":kind,"name":name,"a":parent,"b":occurrence,
            "at":{"occurrence":occurrence,"point":point,"z":z},"limits":[limits],"quiet":true}),
    )?;
    crate::require_clean_joint(&reply, &format!("{name} joint"))
}

fn require_free_joint_names() -> Result<(), PluginError> {
    let list = host("joint.list", json!({}))?;
    let taken = list["joints"].as_array().is_some_and(|joints| {
        joints
            .iter()
            .any(|j| matches!(j["name"].as_str(), Some(DRIVER | SLIDER)))
    });
    if taken {
        return Err(field(invalid(
            "document",
            trf!(
                "В документе уже есть сопряжение {DRIVER} или {SLIDER}. GearLab не создаёт второе с тем же именем: привод был бы неоднозначен.",
                "The document already has a {DRIVER} or {SLIDER} joint. GearLab does not create a second one with the same name: the drive would be ambiguous."
            ),
        )));
    }
    Ok(())
}

fn kinematics(
    rack: &Rack,
    frame: &Frame<'_>,
    occurrences: [u64; 2],
    mounts: [u64; 2],
) -> Result<Value, PluginError> {
    let r = rack.pinion.pitch;
    let [dlo, dhi] = rack.stroke_deg();
    let [lo, hi] = rack.stroke;
    let slack = 1e-6 * rack.module;
    joint(
        "revolute",
        DRIVER,
        mounts[0],
        occurrences[0],
        frame.point([0.0, 0.0, 0.0]),
        frame.direction([0.0, 0.0, 1.0]),
        [dlo, dhi],
    )?;
    joint(
        "slider",
        SLIDER,
        mounts[1],
        occurrences[1],
        frame.point([0.0, -r, 0.0]),
        frame.direction([1.0, 0.0, 0.0]),
        [lo - slack, hi + slack],
    )?;
    let link = host(
        "joint.rack_pinion",
        json!({"a":DRIVER,"b":SLIDER,"radius":r,"quiet":true}),
    )?;
    crate::require_clean_joint(&link, "rack-pinion motion link")?;
    let expected = 1.0 / rack.deg_per_mm();
    if !link["ratio"]
        .as_f64()
        .is_some_and(|ratio| (ratio - expected).abs() <= 1e-9 * expected.max(1.0))
    {
        return Err(PluginError::Trap(format!(
            "rack-pinion link ratio differs from +r mm/rad: {link}"
        )));
    }
    Ok(json!({"link":link["link"],"ratio_mm_per_deg":link["ratio"]}))
}

fn verify(rack: &Rack, measured: &Value) -> Result<Value, PluginError> {
    let hole = if rack.bore > 0.0 {
        PI * (0.5 * rack.bore).powi(2)
    } else {
        0.0
    };
    let expected = [
        (PINION, (area(&rack.pinion_outline()) - hole) * rack.width),
        (RACK, area(&rack.rack_outline()) * rack.width),
    ];
    let bodies = measured["bodies"].as_array();
    let mut volumes = serde_json::Map::new();
    for (name, volume) in expected {
        let found = bodies.and_then(|bodies| {
            let mut named = bodies.iter().filter(|b| b["name"].as_str() == Some(name));
            let body = named.next()?;
            named.next().is_none().then_some(body)
        });
        let ok = found.is_some_and(|b| {
            b["closed"].as_bool() == Some(true)
                && b["volume_mm3"]
                    .as_f64()
                    .is_some_and(|v| (v - volume).abs() <= 1e-4 * volume)
        });
        if !ok {
            return Err(PluginError::Trap(format!(
                "{name} is not one closed solid of {volume:.3} mm3: {measured}"
            )));
        }
        volumes.insert(name.into(), json!(volume));
    }
    Ok(Value::Object(volumes))
}

pub(crate) fn run(_entry: &str, params: &str) -> Result<String, PluginError> {
    let v = reference::input(params)?;
    let is_preview = preview::active()?;
    let rack = Rack::solve(&v).map_err(field)?;
    crate::workflow::guard(&v, &[PINION, RACK], is_preview)?;
    if !is_preview && !crate::workflow::attached(&v)
        && !host("storage.get", json!({}))?["document"].is_null()
    {
        return Err(field(invalid(
            "document",
            tr(
                "В документе уже сохранена передача GearLab.",
                "A GearLab transmission is already saved in the document.",
            ),
        )));
    }
    let parts = crate::workflow::parts(&v);
    let attached = crate::workflow::attached(&v);
    let r = rack.pinion.pitch;
    let att = if attached {
        Some(crate::attachment::prepare_seated(
            &v,
            &[
                crate::attachment::Shaft {
                    point: [0.0, 0.0, 0.0],
                    axis: [0.0, 0.0, 1.0],
                },
                crate::attachment::Shaft {
                    point: [0.0, -r, 0.0],
                    axis: [1.0, 0.0, 0.0],
                },
            ],
            &[Some([0.0, rack.width]), None],
        )?)
    } else {
        None
    };
    let frame = att.as_ref().map_or(Frame::Local, Frame::Attached);
    let target = if let Some(att) = &att {
        crate::manufacture::target(&v, att, &[Some(PINION), None])?
    } else {
        None
    };
    let linked = !is_preview && !parts && target.is_none();
    if linked {
        require_free_joint_names()?;
    }
    let mut report = rack.report(&v);
    if let Some(mode) = v.get("build_mode") {
        report["build_mode"] = mode.clone();
    }
    report["preview"] = json!(is_preview);
    report["geometry_generated"] = json!(false);
    if is_preview && let Some(t) = target.as_ref() {
        return Ok(crate::manufacture::preview_report(t, report));
    }
    let mut progress = Progress::new(5, tr("шестерня", "pinion"));
    let pinion = member(PINION)?;
    let bore: Vec<_> = (rack.bore > 0.0)
        .then_some(([0.0, 0.0], 0.5 * rack.bore))
        .into_iter()
        .collect();
    extrude(PINION, &rack.pinion_outline(), &bore, rack.width)?;
    progress.complete(tr("рейка", "rack"));
    let body = member(RACK)?;
    extrude(RACK, &rack.rack_outline(), &[], rack.width)?;
    progress.complete(tr("компоновка", "layout"));
    host("component.activate", json!({"component":0}))?;
    if let Frame::Attached(att) = &frame {
        for occurrence in [pinion, body] {
            crate::move_placed_occurrence(occurrence, att.pose(crate::attachment::IDENTITY))?;
        }
    }
    progress.complete(if linked { tr("связи", "joints") } else { tr("проверка", "check") });
    if let Some(target) = target {
        return crate::manufacture::finish(&target, report, &mut progress, is_preview);
    }
    if is_preview {
        progress.complete(tr("проверка", "check"));
        return preview::finish(report, &mut progress);
    }
    if linked {
        let mounts = match &frame {
            Frame::Local => [0, 0],
            Frame::Attached(att) => {
                let mounts = att.mounts()?;
                match mounts.as_slice() {
                    [a, b, ..] => [*a, *b],
                    [a] => [*a, *a],
                    [] => return Err(PluginError::Trap("attachment returned no mounts".into())),
                }
            }
        };
        report["joints"] = kinematics(&rack, &frame, [pinion, body], mounts)?;
        if attached {
            report["motion_study"] = crate::attachment::study(DRIVER, rack.stroke_deg()[1])?;
        }
    }
    progress.complete(tr("проверка", "check"));
    let measured = host("inspect.measure", json!({"bodies":[PINION, RACK]}))?;
    report["volumes_mm3"] = verify(&rack, &measured)?;
    report["geometry_generated"] = json!(true);
    let mut data = report.clone();
    if let Some(object) = data.as_object_mut() {
        object.remove("preview");
    }
    host("storage.set", json!({"document":data}))?;
    host("view.fit", json!({}))?;
    progress.complete(tr("готово", "done"));
    Ok(report.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::TAU;

    fn inside(points: &[[f64; 2]], q: [f64; 2]) -> bool {
        let mut hit = false;
        for i in 0..points.len() {
            let [a, b] = [points[i], points[(i + 1) % points.len()]];
            if (a[1] > q[1]) != (b[1] > q[1])
                && q[0] < a[0] + (q[1] - a[1]) * (b[0] - a[0]) / (b[1] - a[1])
            {
                hit = !hit;
            }
        }
        hit
    }

    fn boundary_distance(points: &[[f64; 2]], q: [f64; 2]) -> f64 {
        (0..points.len())
            .map(|i| {
                let [a, b] = [points[i], points[(i + 1) % points.len()]];
                let d = [b[0] - a[0], b[1] - a[1]];
                let t = (((q[0] - a[0]) * d[0] + (q[1] - a[1]) * d[1]) / (d[0] * d[0] + d[1] * d[1]))
                    .clamp(0.0, 1.0);
                (q[0] - a[0] - t * d[0]).hypot(q[1] - a[1] - t * d[1])
            })
            .fold(f64::INFINITY, f64::min)
    }

    /// Deepest vertex penetration of either outline into the other at pinion turn `theta`,
    /// with the rack moved `sign`·r·θ along X.
    fn penetration_with(rack: &Rack, theta: f64, sign: f64) -> f64 {
        let (s, c) = theta.sin_cos();
        let pinion: Vec<_> = rack
            .pinion_outline()
            .iter()
            .map(|p| [c * p[0] - s * p[1], s * p[0] + c * p[1]])
            .collect();
        let shift = sign * rack.pinion.pitch * theta;
        let teeth: Vec<_> = rack
            .rack_outline()
            .iter()
            .map(|p| [p[0] + shift, p[1]])
            .collect();
        let depth = |a: &[[f64; 2]], b: &[[f64; 2]]| {
            a.iter()
                .filter(|q| inside(b, **q))
                .map(|q| boundary_distance(b, *q))
                .fold(0.0, f64::max)
        };
        depth(&pinion, &teeth).max(depth(&teeth, &pinion))
    }

    fn penetration(rack: &Rack, theta: f64) -> f64 {
        penetration_with(rack, theta, 1.0)
    }

    #[test]
    fn default_dimensions() {
        let rack = Rack::solve(&json!({})).unwrap();
        let m = 2.0;
        assert_eq!(rack.pinion.z, 20);
        assert!((rack.pinion.pitch - 20.0).abs() < 1e-12);
        assert!((rack.rack_tip() + 18.0).abs() < 1e-12);
        assert!((rack.rack_root() + 22.5).abs() < 1e-12);
        assert!((rack.rack_bottom() + 27.5).abs() < 1e-12);
        assert!((rack.x1 - rack.x0 - 24.0 * PI * m).abs() < 1e-9);
        assert!((rack.x0 + 12.0 * PI * m).abs() < 1e-9);
        let tan = 20f64.to_radians().tan();
        assert!((rack.tip_half - (0.25 * PI * m - m * tan)).abs() < 1e-12);
        assert!((rack.root_half - (0.25 * PI * m + 1.25 * m * tan)).abs() < 1e-12);
        let report = rack.report(&json!({}));
        assert!((report["mm_per_rad"].as_f64().unwrap() - 20.0).abs() < 1e-12);
        assert!((report["travel_per_rev_mm"].as_f64().unwrap() - 40.0 * PI).abs() < 1e-9);
        let [lo, hi] = rack.stroke;
        assert!(lo < 0.0 && hi > 0.0 && (lo + hi).abs() < 1e-9);
        let reach = (22f64.powi(2) - 18f64.powi(2)).sqrt() + PI;
        assert!((hi - (12.0 * PI * m - reach)).abs() < 1e-9);
        assert!(rack.contact_ratio > 1.4 && rack.contact_ratio < 1.8);
        assert!((rack.stroke_deg()[1] - hi.to_degrees() / 20.0).abs() < 1e-9);
    }

    #[test]
    fn project_profiles_change_geometry_and_are_reported() {
        let base = Rack::solve(&json!({})).unwrap();
        let full25 = Rack::solve(&json!({"profile":"project25full"})).unwrap();
        assert!(full25.pinion.base < base.pinion.base);
        assert!((full25.pinion.tip - base.pinion.tip).abs() < 1e-12);
        let stub = Rack::solve(&json!({"profile":"project20stub"})).unwrap();
        assert!(stub.pinion.tip < base.pinion.tip);
        assert!(stub.pinion.root > base.pinion.root);
        assert!(stub.rack_tip() < base.rack_tip());
        let params = json!({"series":"gost2","gost2_module":"2.75","profile":"project20stub"});
        let rack = Rack::solve(&params).unwrap();
        let report = rack.report(&params);
        assert_eq!(report["module_source"], "gost2");
        assert_eq!(report["profile"], "project20stub");
        assert!((report["module_mm"].as_f64().unwrap() - 2.75).abs() < 1e-12);
    }

    #[test]
    fn project_profiles_keep_undercut_limits() {
        assert_eq!(
            Rack::solve(&json!({"profile":"project25full","pinion_teeth":11})).unwrap_err().field,
            "pinion_teeth"
        );
        assert!(Rack::solve(&json!({"profile":"project25full","pinion_teeth":12})).is_ok());
        assert_eq!(
            Rack::solve(&json!({"profile":"project20stub","pinion_teeth":13})).unwrap_err().field,
            "pinion_teeth"
        );
        assert!(Rack::solve(&json!({"profile":"project20stub","pinion_teeth":14})).is_ok());
    }

    #[test]
    fn rack_pitch_and_space_phase() {
        let rack = Rack::solve(&json!({"rack_teeth":7})).unwrap();
        let p = PI * rack.module;
        let points = rack.rack_outline();
        assert_eq!(points.len(), 4 + 4 * 7);
        let tips: Vec<f64> = points
            .windows(2)
            .filter(|w| w[0][1] == rack.rack_tip() && w[1][1] == rack.rack_tip())
            .map(|w| 0.5 * (w[0][0] + w[1][0]))
            .collect();
        assert_eq!(tips.len(), 7);
        for w in tips.windows(2) {
            assert!((w[1] - w[0] - p).abs() < 1e-9);
        }
        assert!(tips.iter().all(|x| ((x / p).rem_euclid(1.0) - 0.5).abs() < 1e-9));
        // At the pitch line the tooth is half a pitch wide and the space is centred on x = 0.
        let depth = (rack.rack_tip() - rack.pitch_line()) / (rack.rack_tip() - rack.rack_root());
        let half = rack.tip_half + depth * (rack.root_half - rack.tip_half);
        assert!((2.0 * half - 0.5 * p).abs() < 1e-9 * p);
    }

    #[test]
    fn mesh_is_free_of_interference_over_the_stroke() {
        for (params, tolerance) in [
            (json!({}), 1e-6),
            (json!({"backlash_mm":0.1}), 0.0),
            (json!({"pinion_teeth":18,"standard_module":"1"}), 1e-6),
            (
                json!({"profile":"custom","pressure_angle_deg":25,"addendum_coeff":1.2,"clearance_coeff":0.4,"pinion_teeth":31,"series":"custom","custom_module_mm":2.7}),
                1e-6,
            ),
        ] {
            let rack = Rack::solve(&params).unwrap();
            let [lo, hi] = rack.stroke_deg();
            for i in 0..=240 {
                let theta = (lo + (hi - lo) * f64::from(i) / 240.0).to_radians();
                let depth = penetration(&rack, theta);
                assert!(
                    depth <= tolerance * rack.module,
                    "{params}: {depth} mm at {} deg",
                    theta.to_degrees()
                );
            }
        }
    }

    #[test]
    fn wrong_phase_or_sign_interferes() {
        let rack = Rack::solve(&json!({})).unwrap();
        let quarter = 0.25 * TAU / 20.0;
        assert!(penetration_with(&rack, quarter, -1.0) > 0.1 * rack.module);
        let mut shifted = rack.clone();
        shifted.x0 += 0.5 * PI * rack.module;
        shifted.x1 += 0.5 * PI * rack.module;
        assert!(penetration(&shifted, 0.0) > 0.1 * rack.module);
    }

    #[test]
    fn rejects_undercut_short_rack_and_root_closure() {
        assert_eq!(
            Rack::solve(&json!({"pinion_teeth":16})).unwrap_err().field,
            "pinion_teeth"
        );
        assert_eq!(
            Rack::solve(&json!({"rack_teeth":4})).unwrap_err().field,
            "rack_teeth"
        );
        assert_eq!(
            Rack::solve(&json!({"bore_mm":40})).unwrap_err().field,
            "bore_mm"
        );
        assert_eq!(
            Rack::solve(&json!({"rack_back_mm":0.5})).unwrap_err().field,
            "rack_back_mm"
        );
        assert!(Rack::solve(&json!({"bore_mm":10,"rack_back_mm":6})).is_ok());
    }

    #[test]
    fn outlines_have_positive_area() {
        let rack = Rack::solve(&json!({})).unwrap();
        let pinion = area(&rack.pinion_outline());
        let r = rack.pinion.pitch;
        assert!(pinion > PI * rack.pinion.root.powi(2) && pinion < PI * rack.pinion.tip.powi(2));
        assert!((pinion - PI * r * r).abs() < 0.05 * PI * r * r);
        let strip = (rack.x1 - rack.x0) * (rack.rack_root() - rack.rack_bottom());
        let teeth = f64::from(rack.teeth)
            * (rack.tip_half + rack.root_half)
            * (rack.rack_tip() - rack.rack_root());
        assert!((area(&rack.rack_outline()) - strip - teeth).abs() < 1e-9 * strip);
    }
}
