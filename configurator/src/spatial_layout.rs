//! Legacy installation studies and native, generated spatial pairs.
use crate::spur::{tr, trf};
use crate::bevel::stock::{self, Stock};
use crate::{
    Invalid, PluginError, Progress, attachment, bevel, closed_pair_valid, field, host, invalid,
    model_kinematics, move_placed_occurrence, preview, reference, workflow,
};
use serde_json::{Value, json};

#[path = "skew_crown.rs"]
mod skew_crown;

#[path = "hypoid_envelope.rs"]
mod hypoid_envelope;


/// Revolving stock limit used to finish a sectional tooth blank.
///
/// The sectional profiles are deliberately generous cutter/generator outlines.
/// This meridian is the physical stock boundary they are intersected with.
struct Blank {
    meridian: Vec<[f64; 2]>,
    z_min: f64,
    z_max: f64,
}

impl Blank {
    fn new(meridian: Vec<[f64; 2]>) -> Result<Self, Invalid> {
        if meridian.len() < 3
            || !meridian
                .iter()
                .all(|p| p.iter().all(|v| v.is_finite()) && p[0] >= 0.0)
        {
            return Err(invalid(
                "shaft_angle_deg",
                tr(
                    "Не удалось построить конечную заготовку секционной пары.",
                    "Could not build the finite blank of the sectional pair.",
                ),
            ));
        }
        let z_min = meridian.iter().map(|p| p[1]).fold(f64::INFINITY, f64::min);
        let z_max = meridian
            .iter()
            .map(|p| p[1])
            .fold(f64::NEG_INFINITY, f64::max);
        if !(z_min.is_finite() && z_max.is_finite() && z_min < z_max) {
            return Err(invalid(
                "face_width_mm",
                tr(
                    "Заготовка секционной пары имеет вырожденную осевую границу.",
                    "The sectional-pair blank has a degenerate axial bound.",
                ),
            ));
        }
        // Match the straight-bevel builder: a small allowance only, never a
        // shortened tooth section masquerading as full coverage.
        let margin = 0.1_f64.min(0.1 * z_min.abs());
        Ok(Self {
            meridian,
            z_min: z_min - margin,
            z_max: z_max + margin,
        })
    }
}

fn conical_blank(
    distance: f64,
    delta: f64,
    width: f64,
    module: f64,
) -> Result<Blank, Invalid> {
    Blank::new(
        bevel::FaceBlank::new(distance, delta, width, module, module, 1.25 * module)
            .meridian()
            .to_vec(),
    )
}

/// Hyperboloidal stock reference for a hypoid member in its own transverse
/// geometry.  At zero screw offset the equations reduce exactly to the cone:
/// rho = z tan(delta), slope = tan(delta), and the end line is
/// r sin(delta) + z cos(delta) = constant.
fn hypoid_blank(layout: &Layout, member: usize) -> Result<Blank, Invalid> {
    const MERIDIAN_SEGMENTS: usize = 12;
    let re = layout.reference.outer_distance;
    let toe = re - layout.spec.face_width;
    let delta = layout.reference.pitch_angle_deg[member].to_radians();
    let (sin_delta, cos_delta) = delta.sin_cos();
    if sin_delta <= 1e-12 || cos_delta <= 1e-12 {
        return Err(invalid("shaft_angle_deg", tr("Вырожденный делительный конус.", "Degenerate pitch cone.")));
    }
    let screw = layout.screw_offsets()[member].abs();
    let module = layout.spec.outer_module;
    let high = module + 0.25 * module;
    let deep = -(1.25 * module + 0.05 * module);
    let tan_delta = delta.tan();
    let point = |u: f64, h: f64| {
        let z = u * cos_delta;
        let rho = (u * sin_delta).hypot(screw);
        // dr/dz of rho(z) = sqrt((z tan delta)^2 + screw^2).
        let slope = z * tan_delta * tan_delta / rho;
        let normal_len = slope.hypot(1.0);
        [rho + h / normal_len, z - h * slope / normal_len]
    };
    let deep_toe = point(toe, deep);
    let high_toe = point(toe, high);
    let deep_heel = point(re, deep);
    let mut meridian = vec![[0.0, deep_toe[1]], deep_toe, high_toe];
    for index in 1..=MERIDIAN_SEGMENTS {
        let u = toe + (re - toe) * index as f64 / MERIDIAN_SEGMENTS as f64;
        meridian.push(point(u, high));
    }
    meridian.push(deep_heel);
    meridian.push([0.0, deep_heel[1]]);
    if meridian.iter().any(|p| p[0] < 0.0) {
        return Err(invalid(
            "axis_offset_mm",
            tr(
                "Гиперболоидная заготовка уходит за ось. Уменьшите смещение или измените передачу.",
                "The hyperboloid blank crosses the axis. Reduce the offset or change the pair.",
            ),
        ));
    }
    Blank::new(meridian)
}

fn sectional_blank(layout: &Layout, member: usize) -> Result<Blank, Invalid> {
    let delta = layout.reference.pitch_angle_deg[member].to_radians();
    if layout.family == Family::Hypoid {
        hypoid_blank(layout, member)
    } else {
        conical_blank(
            layout.reference.outer_distance,
            delta,
            layout.spec.face_width,
            layout.spec.outer_module,
        )
    }
}

/// Distances at which the loft is sampled.  The original nine stations cover
/// the nominal tooth part; additional stations continue the raw profiles until
/// they cover the sloping stock boundaries at both ends.
fn section_distances(layout: &Layout, member: usize, blank: &Blank) -> Result<Vec<f64>, Invalid> {
    const ACTIVE_STATIONS: usize = 9;
    let heel = layout.reference.outer_distance;
    let toe = heel - layout.spec.face_width;
    let cos_delta = layout.reference.pitch_angle_deg[member].to_radians().cos();
    if cos_delta <= 1e-12 {
        return Err(invalid("shaft_angle_deg", tr("Вырожденный делительный конус.", "Degenerate pitch cone.")));
    }
    let extended_toe = blank.z_min / cos_delta;
    let extended_heel = blank.z_max / cos_delta;
    if !(extended_toe > 0.0 && extended_toe < toe && extended_heel > heel) {
        return Err(invalid(
            "face_width_mm",
            tr(
                "Границы заготовки не требуют продления сечений за оба торца; построение остановлено, а не усечено молча.",
                "The blank bounds do not require extending sections past both faces; the build was stopped instead of silently truncated.",
            ),
        ));
    }
    let mut stations = Vec::with_capacity(ACTIVE_STATIONS + 8);
    stations.push(extended_toe);
    for station in 0..ACTIVE_STATIONS {
        stations.push(toe + (heel - toe) * station as f64 / (ACTIVE_STATIONS - 1) as f64);
    }
    stations.push(extended_heel);
    stations.sort_by(f64::total_cmp);
    stations.dedup_by(|a, b| (*a - *b).abs() < 1e-10);
    let active_step = (heel - toe) / (ACTIVE_STATIONS - 1) as f64;
    let mut index = 0;
    while index + 1 < stations.len() && stations.len() < 25 {
        if stations[index + 1] - stations[index] > 1.25 * active_step {
            stations.insert(index + 1, 0.5 * (stations[index] + stations[index + 1]));
        } else {
            index += 1;
        }
    }
    if stations.len() >= 25 {
        return Err(invalid(
            "face_width_mm",
            tr(
                "Слишком протяжённые торцевые границы для секционного построения. Уменьшите ширину венца или измените передачу.",
                "Face bounds too long for the sectional build. Reduce the face width or change the pair.",
            ),
        ));
    }
    Ok(stations)
}

fn trim_with_blank(name: &str, blank: &Blank) -> Result<u64, PluginError> {
    let sketch = format!("{name} sectional blank meridian");
    let sketch_id = host(
        "sketch.create",
        json!({"plane":{"origin":[0,0,0],"x_dir":[1,0,0],"y_dir":[0,0,1]},"frame":"component","name":sketch}),
    )?["sketch"]
        .as_u64()
        .ok_or_else(|| PluginError::Trap("sketch.create missing sketch id".into()))?;
    host(
        "sketch.line",
        json!({"points":blank.meridian,"closed":true,"connect":false}),
    )?;
    host("sketch.finish", json!({}))?;
    host(
        "solid.revolve",
        json!({"sketch":sketch_id,"axis":"y","angle":360,"operation":"intersect","targets":[name],"name":format!("{name} sectional face limits")}),
    )?;
    Ok(sketch_id)
}

struct SectionalSketches {
    component: u64,
    ids: Vec<u64>,
}

fn hide_sectional_sketches(
    occurrences: [u64; 2],
    sketches: [SectionalSketches; 2],
) -> Result<(), PluginError> {
    // SolidCraft 0.60.2 carries Browser group visibility across plugin commits.
    // Individual sketch visibility is lost when the host adopts the scratch session.
    let mut groups = Vec::new();
    for (occurrence, sketches) in occurrences.into_iter().zip(sketches) {
        let items: Vec<_> = sketches.ids.iter().map(u64::to_string).collect();
        let group = host(
            "browser.group",
            json!({
                "component": sketches.component,
                "folder": "sketches",
                "name": tr("Сечения зубьев и заготовка", "Tooth sections and blank"),
                "items": items,
            }),
        )?["group"]
            .as_u64()
            .ok_or_else(|| PluginError::Trap("browser.group missing group id".into()))?;
        groups.push(format!("o:{occurrence}/g{group}"));
    }
    host(
        "browser.visibility",
        json!({"visible":false,"tree_folders":groups}),
    )?;
    Ok(())
}

/// One angular pitch of a periodic full outline, closed through the axis.
///
/// The anchor is the midpoint of a gap.  Taking one pitch of ordered contour
/// points gives matching named end boundaries in every section; circular
/// patterning then joins those boundaries instead of asking the kernel to infer
/// a seam across a many-thousand-segment closed crown.
fn pitch_sector(
    points: &[[f64; 2]],
    teeth: u32,
    envelope_wheel: bool,
) -> Result<Vec<[f64; 2]>, PluginError> {
    let per_tooth = points.len() / teeth as usize;
    if per_tooth < 3 || points.len() % teeth as usize != 0 {
        return Err(PluginError::Trap(
            "spatial sectional outline is not periodic per tooth".into(),
        ));
    }
    // Use the same ordered position in every section.  An angle search is not
    // stable here: crown/envelope twist moves the angularly closest point from
    // one station to another, which would itself reindex the loft.  Crown and
    // involute outlines end with three root-arc points, whose middle one is the
    // gap centre.  The envelope wheel has one explicit root-centre point in
    // the middle of its ordered pitch.  Both seams sit in empty gap material;
    // exact conjugate flank content does not depend on this choice.
    let anchor = if envelope_wheel {
        (per_tooth - 2) / 2
    } else {
        per_tooth - 2
    };
    let start = points.len() + anchor - per_tooth;
    let mut sector = Vec::with_capacity(per_tooth + 2);
    sector.push([0.0, 0.0]);
    sector.extend((0..=per_tooth).map(|i| points[(start + i) % points.len()]));
    Ok(sector)
}

fn indexed_connectors(outline_len: usize, stations: usize) -> Value {
    const CONNECTORS: usize = 64;
    let anchors = CONNECTORS.min(outline_len);
    Value::Array(
        (0..anchors)
            .map(|anchor| {
                let curve = format!("l{}", anchor * outline_len / anchors + 1);
                Value::Array(
                    (0..stations)
                        .map(|_| json!({"curve":curve,"at":0.0}))
                        .collect(),
                )
            })
            .collect(),
    )
}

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
            _ => return Err(invalid("family", tr("Неизвестная компоновка.", "Unknown layout."))),
        };
        let spec = reference::bevel_input(v)?;
        let reference = bevel::solve(spec)?;
        let beta = reference::number(v, "trace_angle_deg", 30.)?;
        if !(5.0..=45.).contains(&beta.abs()) {
            return Err(invalid(
                "trace_angle_deg",
                tr(
                    "Задайте угол от 5° до 45° по модулю; знак задаёт руку.",
                    "Enter an angle from 5° to 45° in magnitude; the sign sets the hand.",
                ),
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
                tr(
                    "Допустимый радиус линии на развёртке: 2–2000 мм.",
                    "Allowed trace radius on the development: 2–2000 mm.",
                ),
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
                tr(
                    "Для скрещивающихся осей задайте ненулевое смещение 0,1–100 мм по модулю.",
                    "For crossed axes enter a nonzero offset of 0.1–100 mm in magnitude.",
                ),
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
                    tr(
                        "Дуга не покрывает всю ширину венца. Увеличьте радиус линии или уменьшите ширину.",
                        "The arc does not cover the full face width. Increase the trace radius or reduce the width.",
                    ),
                ));
            }
            return Ok(self.beta.signum() * (cy.atan2(cx) - c.acos()));
        };
        if arg.abs() >= 1. {
            return Err(invalid(
                "trace_angle_deg",
                tr(
                    "Косая линия не достигает малого торца при таком угле и ширине.",
                    "The oblique trace does not reach the small face at this angle and width.",
                ),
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
            return Err(invalid("shaft_angle_deg", tr("Вырожденный делительный конус.", "Degenerate pitch cone.")));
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
                    tr(
                        "Смещение делает гиперболоидное сечение сингулярным. Уменьшите смещение или измените передачу.",
                        "The offset makes the hyperboloid section singular. Reduce the offset or change the pair.",
                    ),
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
                    tr(
                        "Смещение слишком велико для малого торца знаковой гиперболоидной ссылки. Уменьшите E, ширину или измените угол осей.",
                        "The offset is too large for the small face of the sign-preserving hyperboloid reference. Reduce E, the width, or change the shaft angle.",
                    ),
                ));
            }
        }
        Ok(())
    }

    pub(super) fn toothed_report(&self, backlash: f64) -> (Value, String, String) {
        let (id, label) = match self.family {
            Family::Oblique => (
                "oblique_bevel_flat_crown_sectional_draft",
                tr("Тангенциальная коническая", "Tangential bevel"),
            ),
            Family::Circular => (
                "circular_bevel_sectional_draft",
                tr("Коническая с круговой линией", "Bevel with circular trace"),
            ),
            Family::Hypoid => ("hypoid_sectional_draft", tr("Гипоидная", "Hypoid")),
        };
        let spec = &self.spec;
        let screw = self.screw_offsets();
        let method = match self.family {
            Family::Oblique => "flat_sided_crown_meshing_equation_sector_sections_blank_limits_v2",
            Family::Circular => "pinion_form_hob_rounded_tip_intersecting_axes_sector_blank_v4",
            Family::Hypoid => "pinion_form_hob_rounded_tip_offset_axes_sector_blank_v4",
        };
        (
            json!({"format":1,"type":id,"geometry_generated":false,"tooth_contact_validated":false,"rated":false,
            "input":{"teeth":spec.teeth,"outer_module_mm":spec.outer_module,"shaft_angle_deg":spec.shaft_angle_deg,"face_width_mm":spec.face_width,
            "pressure_angle_deg":spec.pressure_angle_deg,"backlash_mm":backlash,"trace_angle_deg":self.beta.to_degrees(),
            "trace_radius_mm":(self.family!=Family::Oblique).then_some(self.radius),"axis_offset_mm":self.offset},
            "nominal_outer_pitch_diameters_mm":self.reference.outer_diameter,"tooth_ratio":self.reference.ratio,
            "pitch_surface_reference_diameters_mm":if self.family==Family::Hypoid { self.reference.pitch_angle_deg.iter().zip(screw).map(|(delta,d)|2.0*(self.reference.outer_distance*delta.to_radians().sin()).hypot(d)).collect::<Vec<_>>() } else { self.reference.outer_diameter.to_vec() },
            "geometry_meaning":if self.family==Family::Oblique { "Огибающие плоских сторон общего производящего коронного колеса; без продольной модификации и расчёта погрешности передачи." } else { "Впадины колеса вычислены по огибающей шестерни-инструмента при относительном движении валов; это не настройки станка Gleason." },
            "method":method,"sectional_loft":{"active_stations":9,"spacing":"nine_equal_active_stations_plus_blank_covering_extensions","sectorization":"one_ordered_pitch_per_loft_then_circular_pattern","vertex_indexing":"identical_sector_outline_order","correspondence":"up_to_64_indexed_connector_vertices","end_caps":"not_planar; revolved_blank_intersection"},"sampled_flanks":true,
            "oblique_crown":(self.family==Family::Oblique).then_some(json!({"generating_surface":"unmodified_flat_sided_complementary_crown","meshing_residual":"normal_dot_relative_velocity_zero","active_flank_points_per_side":16,"root":"continuous_branch_then_explicit_radial_relief_not_conjugate","crowning":"none","transmission_error_certification":"none"})),
            "hypoid_reference":(self.family==Family::Hypoid).then_some(json!({"instantaneous_screw_offsets_mm":screw,"signed_wheel_axis_origin_mm":[0.0,self.offset,0.0],"e_zero_limit":"ordinary_scaled_rim"})),
            "wheel_generation":(self.family!=Family::Oblique).then_some(json!({"method":"pinion_form_hob","extra_tool_addendum_mm":0.25*spec.outer_module,"extra_tool_tip":"tangent_rounded_relief","axes_offset_mm":self.offset,"root_extension":if self.family==Family::Hypoid {"sampled_rounded_hob_limit"}else{"nonworking_relief"},"machine_settings":false})),
            "contact_analysis":"none","rating":"none"}),
            format!("{label} · z = {}/{}", spec.teeth[0], spec.teeth[1]),
            tr(
                "Секционные зубья обрезаны заготовкой по границам венца. Настройка станка, TCA, пятно контакта и несущая способность не рассчитываются.",
                "Sectional teeth are trimmed by the blank at the rim bounds. Machine settings, TCA, contact pattern, and load rating are not computed.",
            ).into(),
        )
    }

    fn draw_toothed(
        &self,
        rims: Option<&[bevel::Rim; 2]>,
        backlash: f64,
        blanks: &[Blank; 2],
        backing: &[Stock; 2],
    ) -> Result<([u64; 2], [SectionalSketches; 2]), PluginError> {
        let mut occurrences = [0; 2];
        let mut construction_sketches = std::array::from_fn(|_| SectionalSketches {
            component: 0,
            ids: Vec::new(),
        });
        for i in 0..2 {
            let name = ["Pinion", "Wheel"][i];
            let created = host(
                "component.create",
                json!({"name":name,"parent":0,"activate":true,"grounded":false}),
            )?;
            occurrences[i] = created["occurrence"].as_u64()
                .ok_or_else(|| PluginError::Trap(format!("{name} has no occurrence")))?;
            let sketches = &mut construction_sketches[i];
            sketches.component = created["component"].as_u64()
                .ok_or_else(|| PluginError::Trap(format!("{name} has no component")))?;
            let delta_cos = self.reference.pitch_angle_deg[i].to_radians().cos();
            let blank = &blanks[i];
            let distances = section_distances(self, i, blank).map_err(field)?;
            let mut sections = Vec::new();
            let mut count = None;
            let mut sector_count = None;
            for (station, &u) in distances.iter().enumerate() {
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
                let sector = pitch_sector(&points, self.spec.teeth[i], self.family != Family::Oblique && i == 1)?;
                if let Some(count) = sector_count {
                    if sector.len() != count {
                        return Err(PluginError::Trap(
                            "spatial tooth sector reindexed its vertex count".into(),
                        ));
                    }
                } else {
                    sector_count = Some(sector.len());
                }
                let sketch = format!("{name} tooth sector section {:02}", station + 1);
                let sketch_id = preview::section(&sketch, u * delta_cos, &sector, &[])?;
                sketches.ids.push(sketch_id);
                sections.push(json!({"sketch":sketch_id}));
            }
            host(
                "solid.loft",
                json!({"sections":sections,"operation":"new","name":format!("{name} indexed tooth sections"),"body_name":name,
                "connectors":indexed_connectors(sector_count.unwrap_or(0), sections.len())}),
            )?;
            sketches.ids.push(trim_with_blank(name, blank)?);
            host(
                "solid.pattern.circular",
                json!({"bodies":[name],"join":true,"axis":"Z","count":self.spec.teeth[i],"name":format!("{name} teeth")}),
            )?;
            sketches.ids.push(backing[i].add(name)?);
            host("component.activate", json!({"component":0}))?;
        }
        Ok((occurrences, construction_sketches))
    }

    pub fn report(&self) -> (Value, String, String) {
        let (id, label) = match self.family {
            Family::Oblique => ("oblique_bevel_layout", tr("Тангенциальная коническая", "Tangential bevel")),
            Family::Circular => ("spiral_bevel_layout", tr("Коническая с круговой линией", "Bevel with circular trace")),
            Family::Hypoid => ("hypoid_layout", tr("Гипоидная", "Hypoid")),
        };
        let spec = &self.spec;
        let hint = if self.family == Family::Hypoid {
            tr(
                "Конусы обозначают габариты, не рабочие аксоиды. Смещение измеряется по общей нормали осей.",
                "The cones mark the envelopes, not the working axodes. The offset is measured along the common normal of the axes.",
            )
        } else {
            tr(
                "Линии показаны на развёртке конуса, не изображают боковые поверхности зубьев.",
                "The traces are shown on the cone development; they do not depict the tooth flanks.",
            )
        };
        (
            json!({"format":1,"type":id,"geometry_generated":false,"tooth_contact_validated":false,"rated":false,
            "input":{"teeth":spec.teeth,"outer_module_mm":spec.outer_module,"shaft_angle_deg":spec.shaft_angle_deg,"face_width_mm":spec.face_width,
            "trace_angle_deg":self.beta.to_degrees(),"trace_radius_mm":(self.family!=Family::Oblique).then_some(self.radius),"axis_offset_mm":self.offset},
            "envelope_diameters_mm":self.reference.outer_diameter,"tooth_ratio":self.reference.ratio,
            "geometry_meaning":"габариты и линии, не рабочие зубья",
            "method":"developed_cone_installation_guides_only_v1"}),
            trf!("{label} · E = {:.2} мм", "{label} · E = {:.2} mm", self.offset),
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
            tr("Допустимый боковой зазор: 0–1 мм.", "Allowed backlash: 0–1 mm."),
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
    let deltas = layout.reference.pitch_angle_deg.map(f64::to_radians);
    let (mean_diameters, beta) = if layout.family == Family::Hypoid {
        let rm = layout.reference.outer_distance - 0.5 * spec.face_width;
        let screw = layout.screw_offsets();
        (
            [0, 1].map(|i| 2. * (rm * deltas[i].sin()).hypot(screw[i])),
            None,
        )
    } else {
        (layout.reference.mean_diameter, Some(layout.beta))
    };
    let requirement = stock::sizing(spec.teeth, mean_diameters, beta).map_err(field)?;
    let trim = |i| sectional_blank(&layout, i).map_err(field);
    let blanks = [trim(0)?, trim(1)?];
    let plan = |i: usize| Stock::new(i, &blanks[i].meridian, deltas[i], requirement).map_err(field);
    let stock = [plan(0)?, plan(1)?];
    stock::check_pair(
        &stock,
        [&blanks[0].meridian, &blanks[1].meridian],
        [None; 2],
        spec.shaft_angle_deg.to_radians(),
        layout.offset,
    ).map_err(field)?;
    report["root_backing"] = stock::report(requirement, &stock);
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
        Some(attachment::prepare_seated(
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
            &stock.each_ref().map(|backing| Some(backing.seats)),
        )?)
    } else {
        None
    };
    let target = if let Some(att) = &att {
        crate::manufacture::target(v, att, &[Some("Pinion"), Some("Wheel")])?
    } else {
        None
    };
    if workflow::parts(v) || att.is_some() {
        report["build_mode"] = v["build_mode"].clone();
    }
    if is_preview && let Some(t) = target.as_ref() {
        return Ok(crate::manufacture::preview_report(t, report));
    }
    let mut progress = Progress::new(4, tr("секционные зубья", "sectional teeth"));
    let ([pinion, wheel], construction_sketches) =
        layout.draw_toothed(rims.as_ref(), backlash, &blanks, &stock)?;
    progress.complete(tr("компоновка", "layout"));
    if let Some(frame) = &att {
        move_placed_occurrence(pinion, frame.pose(attachment::IDENTITY))?;
    }
    move_placed_occurrence(
        wheel,
        att.as_ref()
            .map_or(wheel_pose, |frame| frame.pose(wheel_pose)),
    )?;
    progress.complete(if is_preview || workflow::parts(v) || target.is_some() {
        tr("проверка", "check")
    } else {
        tr("связи", "joints")
    });
    if let Some(target) = target {
        hide_sectional_sketches([pinion, wheel], construction_sketches)?;
        return crate::manufacture::finish(&target, report, &mut progress, is_preview);
    }
    if is_preview {
        hide_sectional_sketches([pinion, wheel], construction_sketches)?;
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
    progress.complete(tr("проверка", "check"));
    let measured = host("inspect.measure", json!({"bodies":["Pinion","Wheel"]}))?;
    if !closed_pair_valid(&measured) {
        return Err(PluginError::Trap(format!(
            "spatial sectional build did not produce two closed bodies: {measured}"
        )));
    }
    hide_sectional_sketches([pinion, wheel], construction_sketches)?;
    host("view.fit", json!({}))?;
    report["geometry_generated"] = json!(true);
    report["preview"] = json!(false);
    host("storage.set", json!({"document":report}))?;
    progress.complete(tr("готово", "done"));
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
    #[test]
    fn sectional_stations_cover_extended_blank_at_both_ends() {
        for family in ["oblique", "circular", "hypoid"] {
            let layout = Layout::solve(&json!({"family":family,"axis_offset_mm":-8})).unwrap();
            let heel = layout.reference.outer_distance;
            let toe = heel - layout.spec.face_width;
            for member in 0..2 {
                let blank = sectional_blank(&layout, member).unwrap();
                let stations = section_distances(&layout, member, &blank).unwrap();
                assert!(stations.len() >= 11 && stations.len() < 25);
                assert!(stations.first().copied().unwrap() < toe);
                assert!(stations.last().copied().unwrap() > heel);
                assert!(stations.windows(2).all(|w| w[1] > w[0]));
                for active in 0..9 {
                    let expected = toe + (heel - toe) * active as f64 / 8.0;
                    assert!(stations.iter().any(|&u| (u - expected).abs() < 1e-9));
                }
            }
        }
    }

    #[test]
    fn pitch_sector_uses_stable_gap_index_and_closes_one_pitch() {
        let layout = Layout::solve(&json!({"family":"oblique"})).unwrap();
        let u = layout.reference.outer_distance;
        let full = skew_crown::section(&layout, 0, u, 0.15).unwrap();
        let sector = pitch_sector(&full, layout.spec.teeth[0], false).unwrap();
        assert_eq!(sector.len(), full.len() / layout.spec.teeth[0] as usize + 2);
        assert_eq!(sector[0], [0.0, 0.0]);
        let a = sector[1][1].atan2(sector[1][0]);
        let b = sector.last().unwrap()[1].atan2(sector.last().unwrap()[0]);
        let pitch = std::f64::consts::TAU / f64::from(layout.spec.teeth[0]);
        assert!((b - a - pitch).abs() < 1e-9);
    }

}
