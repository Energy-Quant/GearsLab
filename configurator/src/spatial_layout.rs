//! Legacy installation studies and native, generated spatial pairs.
use crate::{
    Invalid, PluginError, Progress, attachment, bevel, closed_pair_valid, field, host, invalid,
    model_kinematics, move_placed_occurrence, preview, reference, workflow,
};
use serde_json::{Value, json};

#[path = "skew_crown.rs"]
mod skew_crown;

#[path = "hypoid_envelope.rs"]
mod hypoid_envelope;

#[derive(Clone, Copy, PartialEq)]
enum Family {
    Oblique,
    Circular,
    Hypoid,
}

pub(super) struct Layout {
    family: Family,
    spec: bevel::Input,
    reference: bevel::Reference,
    beta: f64,
    radius: f64,
    offset: f64,
}

impl Layout {
    pub fn solve(v: &Value) -> Result<Self, Invalid> {
        let family = match v.get("family").map_or(Some("circular"), Value::as_str) {
            Some("oblique") => Family::Oblique,
            Some("circular") => Family::Circular,
            Some("hypoid") => Family::Hypoid,
            _ => return Err(invalid("family", "Неизвестная компоновка.")),
        };
        let spec = reference::bevel_input(v)?;
        let reference = bevel::solve(spec)?;
        let beta = reference::number(v, "trace_angle_deg", 30.)?;
        if !(5.0..=45.).contains(&beta.abs()) {
            return Err(invalid(
                "trace_angle_deg",
                "Задайте угол от 5° до 45° по модулю; знак задаёт руку.",
            ));
        }
        let radius = if family == Family::Oblique {
            0.
        } else {
            reference::number(v, "trace_radius_mm", 80.)?
        };
        if family != Family::Oblique && !(2.0..=2000.).contains(&radius) {
            return Err(invalid(
                "trace_radius_mm",
                "Допустимый радиус линии на развёртке: 2–2000 мм.",
            ));
        }
        let offset = if family == Family::Hypoid {
            reference::number(v, "axis_offset_mm", 8.)?
        } else {
            0.
        };
        if family == Family::Hypoid && !(0.1..=100.).contains(&offset.abs()) {
            return Err(invalid(
                "axis_offset_mm",
                "Для скрещивающихся осей задайте ненулевое смещение 0,1–100 мм по модулю.",
            ));
        }
        let layout = Self {
            family,
            spec,
            reference,
            beta: beta.to_radians(),
            radius,
            offset,
        };
        for u in [
            layout.reference.outer_distance - spec.face_width,
            layout.reference.outer_distance,
        ] {
            layout.angle(u)?;
        }
        Ok(layout)
    }

    // Azimuth in the developed cone. The mean point is (Rm,0); the reference
    // tangent there is (cos beta, sin beta). Revolution angles divide by sin(delta).
    fn angle(&self, u: f64) -> Result<f64, Invalid> {
        let mean = self.reference.outer_distance - 0.5 * self.spec.face_width;
        let b = self.beta.abs();
        let arg = if self.family == Family::Oblique {
            mean * b.sin() / u
        } else {
            let cx = mean - self.radius * b.sin();
            let cy = self.radius * b.cos();
            let d = cx.hypot(cy);
            let c = (u * u + d * d - self.radius * self.radius) / (2. * u * d);
            if c.abs() >= 1. {
                return Err(invalid(
                    "trace_radius_mm",
                    "Дуга не покрывает всю ширину венца. Увеличьте радиус линии или уменьшите ширину.",
                ));
            }
            return Ok(self.beta.signum() * (cy.atan2(cx) - c.acos()));
        };
        if arg.abs() >= 1. {
            return Err(invalid(
                "trace_angle_deg",
                "Косая линия не достигает малого торца при таком угле и ширине.",
            ));
        }
        Ok(self.beta.signum() * (b - arg.asin()))
    }

    pub(super) fn screw_offsets(&self) -> [f64; 2] {
        if self.family != Family::Hypoid {
            return [0.0, 0.0];
        }
        let k = f64::from(self.spec.teeth[0]) / f64::from(self.spec.teeth[1]);
        let sigma = self.spec.shaft_angle_deg.to_radians();
        let y = k * self.offset * (sigma.cos() + k) / (1.0 + 2.0 * k * sigma.cos() + k * k);
        [y, self.offset - y]
    }

    /// One indexed full outline at cone distance `u`.  For zero hypoid offset
    /// the hyperboloidal map is algebraically the ordinary scaled rim.
    pub(super) fn toothed_section(
        &self,
        member: usize,
        rim: &bevel::Rim,
        u: f64,
        backlash: f64,
    ) -> Result<Vec<[f64; 2]>, Invalid> {
        if self.family != Family::Oblique && member == 1 {
            return hypoid_envelope::wheel_section(self, u, backlash);
        }
        let delta = self.reference.pitch_angle_deg[member].to_radians();
        let sin_delta = delta.sin();
        if sin_delta <= 1e-12 {
            return Err(invalid("shaft_angle_deg", "Вырожденный делительный конус."));
        }
        let hand = if member == 0 { 1.0 } else { -1.0 };
        let trace = hand * self.angle(u)? / sin_delta;
        let scale = u / self.reference.outer_distance;
        let screw_d = self.screw_offsets()[member];
        let r0 = u * sin_delta;
        let hyperbolic_r = r0.hypot(screw_d);
        let screw_phase = screw_d.atan2(r0);
        let mut out = Vec::with_capacity(rim.outline.len());
        for &[x, y] in &rim.outline {
            let radius = x.hypot(y) * scale;
            let base_angle = y.atan2(x);
            let mapped_radius = if self.family == Family::Hypoid {
                // Preserve the scaled tooth height radially while moving the
                // pitch radius onto the signed instantaneous-screw hyperboloid.
                hyperbolic_r + radius - r0
            } else {
                radius
            };
            if !(mapped_radius.is_finite() && mapped_radius > 0.0) {
                return Err(invalid(
                    "axis_offset_mm",
                    "Смещение делает гиперболоидное сечение сингулярным. Уменьшите смещение или измените передачу.",
                ));
            }
            let angle = base_angle + screw_phase + trace;
            out.push([mapped_radius * angle.cos(), mapped_radius * angle.sin()]);
        }
        Ok(out)
    }

    fn validate_hypoid_offsets(&self) -> Result<(), Invalid> {
        if self.family != Family::Hypoid {
            return Ok(());
        }
        let toe = self.reference.outer_distance - self.spec.face_width;
        for (i, &d) in self.screw_offsets().iter().enumerate() {
            let r0 = toe * self.reference.pitch_angle_deg[i].to_radians().sin();
            if !(r0 > 0.0 && d.abs() < 0.75 * r0) {
                return Err(invalid(
                    "axis_offset_mm",
                    "Смещение слишком велико для малого торца знаковой гиперболоидной ссылки. Уменьшите E, ширину или измените угол осей.",
                ));
            }
        }
        Ok(())
    }

    pub(super) fn toothed_report(&self, backlash: f64) -> (Value, String, String) {
        let (id, label) = match self.family {
            Family::Oblique => ("oblique_bevel_flat_crown_sectional_draft", "Тангенциальная коническая"),
            Family::Circular => (
                "circular_bevel_sectional_draft",
                "Коническая с круговой линией",
            ),
            Family::Hypoid => ("hypoid_sectional_draft", "Гипоидная"),
        };
        let spec = &self.spec;
        let screw = self.screw_offsets();
        let method = match self.family {
            Family::Oblique => "flat_sided_crown_meshing_equation_indexed_sections_planar_caps_v1",
            Family::Circular => "pinion_form_hob_rounded_tip_intersecting_axes_v3",
            Family::Hypoid => "pinion_form_hob_rounded_tip_offset_axes_v3",
        };
        (
            json!({"format":1,"type":id,"geometry_generated":false,"tooth_contact_validated":false,"rated":false,
            "input":{"teeth":spec.teeth,"outer_module_mm":spec.outer_module,"shaft_angle_deg":spec.shaft_angle_deg,"face_width_mm":spec.face_width,
            "pressure_angle_deg":spec.pressure_angle_deg,"backlash_mm":backlash,"trace_angle_deg":self.beta.to_degrees(),
            "trace_radius_mm":(self.family!=Family::Oblique).then_some(self.radius),"axis_offset_mm":self.offset},
            "nominal_outer_pitch_diameters_mm":self.reference.outer_diameter,"tooth_ratio":self.reference.ratio,
            "pitch_surface_reference_diameters_mm":if self.family==Family::Hypoid { self.reference.pitch_angle_deg.iter().zip(screw).map(|(delta,d)|2.0*(self.reference.outer_distance*delta.to_radians().sin()).hypot(d)).collect::<Vec<_>>() } else { self.reference.outer_diameter.to_vec() },
            "geometry_meaning":if self.family==Family::Oblique { "Огибающие плоских сторон общего производящего коронного колеса; без продольной модификации и расчёта погрешности передачи." } else { "Впадины колеса вычислены по огибающей шестерни-инструмента при относительном движении валов; это не настройки станка Gleason." },
            "method":method,"sectional_loft":{"stations":9,"spacing":"equal_in_outer_cone_distance","vertex_indexing":"identical_full_outline_order","end_caps":"planar"},"sampled_flanks":true,
            "oblique_crown":(self.family==Family::Oblique).then_some(json!({"generating_surface":"unmodified_flat_sided_complementary_crown","meshing_residual":"normal_dot_relative_velocity_zero","active_flank_points_per_side":16,"root":"continuous_branch_then_explicit_radial_relief_not_conjugate","crowning":"none","transmission_error_certification":"none"})),
            "hypoid_reference":(self.family==Family::Hypoid).then_some(json!({"instantaneous_screw_offsets_mm":screw,"signed_wheel_axis_origin_mm":[0.0,self.offset,0.0],"e_zero_limit":"ordinary_scaled_rim"})),
            "wheel_generation":(self.family!=Family::Oblique).then_some(json!({"method":"pinion_form_hob","extra_tool_addendum_mm":0.25*spec.outer_module,"extra_tool_tip":"tangent_rounded_relief","axes_offset_mm":self.offset,"root_extension":"nonworking_relief","machine_settings":false})),
            "contact_analysis":"none","rating":"none"}),
            format!("{label} · z = {}/{}", spec.teeth[0], spec.teeth[1]),
            "Секционные зубья с плоскими торцами. Настройка станка, TCA, пятно контакта и несущая способность не рассчитываются.".into(),
        )
    }

    fn draw_toothed(
        &self,
        rims: Option<&[bevel::Rim; 2]>,
        backlash: f64,
    ) -> Result<[u64; 2], PluginError> {
        const STATIONS: usize = 9;
        let heel = self.reference.outer_distance;
        let toe = heel - self.spec.face_width;
        let mut occurrences = [0; 2];
        for i in 0..2 {
            let name = ["Pinion", "Wheel"][i];
            occurrences[i] = host(
                "component.create",
                json!({"name":name,"parent":0,"activate":true,"grounded":false}),
            )?["occurrence"]
                .as_u64()
                .ok_or_else(|| PluginError::Trap(format!("{name} has no occurrence")))?;
            let delta_cos = self.reference.pitch_angle_deg[i].to_radians().cos();
            let mut sections = Vec::new();
            let mut count = None;
            for station in 0..STATIONS {
                let u = toe + (heel - toe) * station as f64 / (STATIONS - 1) as f64;
                let points = if self.family == Family::Oblique {
                    skew_crown::section(self, i, u, backlash).map_err(field)?
                } else {
                    self.toothed_section(i, &rims.expect("circular and hypoid rims")[i], u, backlash)
                        .map_err(field)?
                };
                if let Some(count) = count {
                    if points.len() != count {
                        return Err(PluginError::Trap(
                            "spatial sectional outline reindexed its vertex count".into(),
                        ));
                    }
                } else {
                    count = Some(points.len());
                }
                let sketch = format!("{name} full tooth section {:02}", station + 1);
                preview::section(&sketch, u * delta_cos, &points, &[])?;
                sections.push(json!({"sketch":sketch}));
            }
            host(
                "solid.loft",
                json!({"sections":sections,"operation":"new","name":format!("{name} indexed tooth sections"),"body_name":name}),
            )?;
            host("component.activate", json!({"component":0}))?;
        }
        Ok(occurrences)
    }

    pub fn report(&self) -> (Value, String, String) {
        let (id, label) = match self.family {
            Family::Oblique => ("oblique_bevel_layout", "Тангенциальная коническая"),
            Family::Circular => ("spiral_bevel_layout", "Коническая с круговой линией"),
            Family::Hypoid => ("hypoid_layout", "Гипоидная"),
        };
        let spec = &self.spec;
        let hint = if self.family == Family::Hypoid {
            "Конусы обозначают габариты, не рабочие аксоиды. Смещение измеряется по общей нормали осей."
        } else {
            "Линии показаны на развёртке конуса, не изображают боковые поверхности зубьев."
        };
        (
            json!({"format":1,"type":id,"geometry_generated":false,"tooth_contact_validated":false,"rated":false,
            "input":{"teeth":spec.teeth,"outer_module_mm":spec.outer_module,"shaft_angle_deg":spec.shaft_angle_deg,"face_width_mm":spec.face_width,
            "trace_angle_deg":self.beta.to_degrees(),"trace_radius_mm":(self.family!=Family::Oblique).then_some(self.radius),"axis_offset_mm":self.offset},
            "envelope_diameters_mm":self.reference.outer_diameter,"tooth_ratio":self.reference.ratio,
            "geometry_meaning":"габариты и линии, не рабочие зубья",
            "method":"developed_cone_installation_guides_only_v1"}),
            format!("{label} · E = {:.2} мм", self.offset),
            hint.into(),
        )
    }
}

pub(super) fn run(v: &Value, mut report: Value) -> Result<String, PluginError> {
    let layout = Layout::solve(v).map_err(field)?;
    layout.validate_hypoid_offsets().map_err(field)?;
    let backlash = reference::number(v, "backlash_mm", 0.15).map_err(field)?;
    if !(0.0..=1.0).contains(&backlash) {
        return Err(field(invalid(
            "backlash_mm",
            "Допустимый боковой зазор: 0–1 мм.",
        )));
    }
    let (generated, _, _) = layout.toothed_report(backlash);
    for (key, value) in generated.as_object().into_iter().flatten() {
        report[key] = value.clone();
    }
    report["input"]["bevel_style"] = v["bevel_style"].clone();
    let is_preview = preview::active()?;
    workflow::guard(v, &["Pinion", "Wheel"], is_preview)?;
    let spec = layout.spec;
    let rim = |i: usize| {
        bevel::rim(
            spec.teeth[i],
            layout.reference.pitch_angle_deg[i].to_radians(),
            spec.pressure_angle_deg.to_radians(),
            layout.reference.outer_distance,
            spec.face_width,
            spec.outer_module,
            backlash,
        )
        .map_err(field)
    };
    let rims = if layout.family == Family::Oblique {
        None
    } else {
        Some([rim(0)?, rim(1)?])
    };
    let mut wheel_pose = bevel::wheel_pose(spec.shaft_angle_deg, spec.teeth[1]);
    wheel_pose[1][3] = if layout.family == Family::Hypoid {
        layout.offset
    } else {
        0.0
    };
    let pinion_shaft = ([0.0; 3], [0.0, 0.0, 1.0]);
    let wheel_axis = wheel_pose.map(|row| row[2]);
    let wheel_shaft = (
        [
            0.0,
            if layout.family == Family::Hypoid {
                layout.offset
            } else {
                0.0
            },
            0.0,
        ],
        wheel_axis,
    );
    let att = if workflow::attached(v) {
        Some(attachment::prepare(
            v,
            &[
                attachment::Shaft {
                    point: pinion_shaft.0,
                    axis: pinion_shaft.1,
                },
                attachment::Shaft {
                    point: wheel_shaft.0,
                    axis: wheel_shaft.1,
                },
            ],
        )?)
    } else {
        None
    };
    if workflow::parts(v) || att.is_some() {
        report["build_mode"] = v["build_mode"].clone();
    }
    let mut progress = Progress::new(4, "секционные зубья");
    let [pinion, wheel] = layout.draw_toothed(rims.as_ref(), backlash)?;
    progress.complete("компоновка");
    if let Some(frame) = &att {
        move_placed_occurrence(pinion, frame.pose(attachment::IDENTITY))?;
    }
    move_placed_occurrence(
        wheel,
        att.as_ref()
            .map_or(wheel_pose, |frame| frame.pose(wheel_pose)),
    )?;
    progress.complete(if is_preview || workflow::parts(v) {
        "проверка"
    } else {
        "связи"
    });
    if is_preview {
        return preview::finish(report, &mut progress);
    }
    if !workflow::parts(v) {
        let map = |(p, a): ([f64; 3], [f64; 3])| {
            att.as_ref()
                .map_or((p, a), |f| (f.point(p), f.direction(a)))
        };
        let (pinion_center, pinion_axis) = map(pinion_shaft);
        let (wheel_center, wheel_axis) = map(wheel_shaft);
        model_kinematics(
            (pinion, pinion_center, pinion_axis),
            (wheel, wheel_center, wheel_axis),
            layout.reference.outer_diameter.map(|d| d / 2.0),
            workflow::parents(att.as_ref())?,
        )?;
        if att.is_some() {
            report["motion_study"] = attachment::study("Pinion shaft", 360.0)?;
        }
    }
    progress.complete("проверка");
    let measured = host("inspect.measure", json!({"bodies":["Pinion","Wheel"]}))?;
    if !closed_pair_valid(&measured) {
        return Err(PluginError::Trap(format!(
            "spatial sectional build did not produce two closed bodies: {measured}"
        )));
    }
    host("view.fit", json!({}))?;
    report["geometry_generated"] = json!(true);
    report["preview"] = json!(false);
    host("storage.set", json!({"document":report}))?;
    progress.complete("готово");
    Ok(report.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn developed_traces_have_the_requested_mean_tangent_and_hand() {
        for family in ["oblique", "circular", "hypoid"] {
            for beta in [-30., 30.] {
                let s = Layout::solve(
                    &json!({"family":family,"trace_angle_deg":beta,"axis_offset_mm":-8}),
                )
                .unwrap();
                let r = s.reference.outer_distance - 0.5 * s.spec.face_width;
                assert!(s.angle(r).unwrap().abs() < 1e-12);
                let h = r * 1e-5;
                let slope = r * (s.angle(r + h).unwrap() - s.angle(r - h).unwrap()) / (2. * h);
                assert!((slope.atan().to_degrees() - beta).abs() < 1e-6);
                assert_eq!(s.offset, if family == "hypoid" { -8. } else { 0. });
            }
        }
    }

    #[test]
    fn full_sections_are_finite_indexed_and_hypoid_sign_changes() {
        for family in ["circular", "hypoid"] {
            let layout = Layout::solve(&json!({"family":family,"axis_offset_mm":-8})).unwrap();
            for member in 0..2 {
                let rim = bevel::rim(
                    layout.spec.teeth[member],
                    layout.reference.pitch_angle_deg[member].to_radians(),
                    20f64.to_radians(),
                    layout.reference.outer_distance,
                    layout.spec.face_width,
                    layout.spec.outer_module,
                    0.15,
                )
                .unwrap();
                let section = layout
                    .toothed_section(member, &rim, layout.reference.outer_distance, 0.15)
                    .unwrap();
                assert_eq!(section.len() % layout.spec.teeth[member] as usize, 0);
                assert!(
                    section
                        .iter()
                        .all(|p| p[0].is_finite() && p[1].is_finite() && p[0].hypot(p[1]) > 0.0)
                );
            }
        }
        let plus = Layout::solve(&json!({"family":"hypoid","axis_offset_mm":8})).unwrap();
        let minus = Layout::solve(&json!({"family":"hypoid","axis_offset_mm":-8})).unwrap();
        assert_eq!(plus.screw_offsets()[0] + plus.screw_offsets()[1], 8.0);
        assert!((minus.screw_offsets()[0] + plus.screw_offsets()[0]).abs() < 1e-9);
        assert!((minus.screw_offsets()[1] + plus.screw_offsets()[1]).abs() < 1e-9);
        assert_eq!(
            Layout::solve(&json!({"family":"circular"}))
                .unwrap()
                .screw_offsets(),
            [0.0, 0.0]
        );
    }
}
