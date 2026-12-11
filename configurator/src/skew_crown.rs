//! Flat-sided complementary-crown sections for tangential (skew) bevel gears.
//!
//! This is the unmodified theoretical planar generating surface described by
//! Tsuji/Kawasaki/Gunbara and related crown-generation literature.  It is not
//! a crowning, transmission-error, or production-certification model.
use super::Layout;
use crate::spur::tr;
use crate::{invalid, Invalid};
use std::f64::consts::PI;

const FLANK_POINTS: usize = 16;
const CREST_ARC_POINTS: usize = 2;
const ROOT_ARC_POINTS: usize = 3;
const MAX_ROLL: f64 = 1.2;
const ROLL_STEP: f64 = 0.0015;

#[derive(Clone, Copy)]
struct Context {
    u: f64,
    teeth: u32,
    beta: f64,
    sin_delta: f64,
    cos_delta: f64,
    crown_offset: f64,
    normal_z: f64,
    side: f64,
    outer_distance: f64,
    backlash: f64,
}

#[allow(dead_code)]
#[derive(Clone, Copy)]
struct Sample {
    roll: f64,
    radius: f64,
    azimuth: f64,
    x: f64,
    y: f64,
    z: f64,
    denominator: f64,
}

struct RollBranch {
    tip: bool,
    reached: bool,
    samples: Vec<Sample>,
}

#[derive(Clone, Copy)]
struct Polar {
    radius: f64,
    azimuth: f64,
}

impl Context {
    fn normal(&self, roll: f64) -> (f64, f64, f64) {
        let angle = self.beta + roll;
        (-angle.sin(), angle.cos(), self.normal_z)
    }

    fn eval(&self, roll: f64) -> Option<Sample> {
        let (a, b, c) = self.normal(roll);
        if c.abs() < 1e-12 {
            return None;
        }
        let denominator = (b * b + c * c) / c - a * self.sin_delta / self.cos_delta;
        if !(denominator.is_finite() && denominator.abs() > 1e-10) {
            return None;
        }
        let z = (self.crown_offset - a * self.u) / denominator;
        let x = self.u - z * self.sin_delta / self.cos_delta;
        let y = b / c * z;
        let radial = self.sin_delta * x - self.cos_delta * z;
        let radius = radial.hypot(y);
        let half_thickness = PI / (2.0 * f64::from(self.teeth))
            - self.backlash / (4.0 * self.outer_distance * self.sin_delta);
        let azimuth = y.atan2(radial) - roll / self.sin_delta + self.side * half_thickness;
        if ![x, y, z, radial, radius, azimuth]
            .iter()
            .all(|v| v.is_finite())
        {
            return None;
        }
        (radius > 0.0).then_some(Sample {
            roll,
            radius,
            azimuth,
            x,
            y,
            z,
            denominator,
        })
    }

    fn progress(&self, sample: Sample, pitch_radius: f64, tip: bool) -> f64 {
        if tip {
            sample.radius - pitch_radius
        } else {
            pitch_radius - sample.radius
        }
    }

    fn side(&self) -> f64 {
        self.side
    }

    fn denominator_signum_at_pitch(&self, pitch: Sample) -> f64 {
        pitch.denominator.signum()
    }
}

fn context(
    layout: &Layout,
    member: usize,
    u: f64,
    backlash: f64,
    side: f64,
) -> Result<Context, Invalid> {
    let delta = layout.reference.pitch_angle_deg[member].to_radians();
    let (sin_delta, cos_delta) = delta.sin_cos();
    if sin_delta <= 1e-12 || cos_delta <= 1e-12 {
        return Err(invalid("shaft_angle_deg", tr("Вырожденный делительный конус.", "Degenerate pitch cone.")));
    }
    let beta = if member == 0 {
        layout.beta
    } else {
        -layout.beta
    };
    let mean_distance = layout.reference.outer_distance - layout.spec.face_width / 2.0;
    let crown_offset = -mean_distance * beta.sin();
    let normal_z = -side * layout.spec.pressure_angle_deg.to_radians().tan();
    if u <= 0.0 || (-crown_offset / u).abs() >= 1.0 {
        return Err(invalid(
            "trace_angle_deg",
            tr(
                "Касательная линейная образующая не пересекает этот торец венца.",
                "The tangent straight generatrix does not intersect this rim face.",
            ),
        ));
    }
    let half_thickness = PI / (2.0 * f64::from(layout.spec.teeth[member]))
        - backlash / (4.0 * layout.reference.outer_distance * sin_delta);
    if !(half_thickness.is_finite() && half_thickness > 0.0) {
        return Err(invalid(
            "backlash_mm",
            tr(
                "Боковой зазор смыкает зуб тангенциальной пары.",
                "The backlash closes the tooth of the tangential pair.",
            ),
        ));
    }
    Ok(Context {
        u,
        teeth: layout.spec.teeth[member],
        beta,
        sin_delta,
        cos_delta,
        crown_offset,
        normal_z,
        side,
        outer_distance: layout.reference.outer_distance,
        backlash,
    })
}

fn pitch_roll(ctx: &Context) -> f64 {
    (-ctx.crown_offset / ctx.u).asin() - ctx.beta
}

fn roll_branch(
    ctx: &Context,
    pitch: Sample,
    pitch_radius: f64,
    target_radius: f64,
    tip: bool,
) -> RollBranch {
    let target_progress = (target_radius - pitch_radius).abs();
    let mut samples = vec![pitch];
    let sign = ctx.denominator_signum_at_pitch(pitch);
    let mut last_progress = 0.0;
    let mut reached = target_progress <= 1e-12;
    let steps = (MAX_ROLL / ROLL_STEP).ceil() as usize;
    for index in 1..=steps {
        let travel = index as f64 * ROLL_STEP;
        let roll = if tip {
            pitch.roll + ctx.side() * travel
        } else {
            pitch.roll - ctx.side() * travel
        };
        let Some(sample) = ctx.eval(roll) else {
            break;
        };
        if sample.denominator.signum() != sign {
            break;
        }
        let progress = ctx.progress(sample, pitch_radius, tip);
        if !(progress.is_finite() && progress > last_progress + 1e-9) {
            break;
        }
        last_progress = progress;
        samples.push(sample);
        if progress >= target_progress {
            reached = true;
            break;
        }
    }
    RollBranch {
        tip,
        reached,
        samples,
    }
}

fn solve_radius(
    ctx: &Context,
    branch: &RollBranch,
    radius: f64,
    pitch_radius: f64,
) -> Option<Sample> {
    let target = (radius - pitch_radius).abs();
    if target <= 1e-12 {
        return branch.samples.first().copied();
    }
    let mut position = None;
    for index in 1..branch.samples.len() {
        let previous = branch.samples[index - 1];
        let current = branch.samples[index];
        let previous_progress = ctx.progress(previous, pitch_radius, branch.tip);
        let current_progress = ctx.progress(current, pitch_radius, branch.tip);
        if previous_progress <= target && target <= current_progress {
            position = Some((previous.roll, current.roll));
            break;
        }
    }
    let (mut low, mut high) = position?;
    let mut answer = None;
    for _ in 0..40 {
        let mid = 0.5 * (low + high);
        let sample = ctx.eval(mid)?;
        let progress = ctx.progress(sample, pitch_radius, branch.tip);
        answer = Some(sample);
        if progress < target {
            low = mid;
        } else {
            high = mid;
        }
    }
    answer
}

fn flank(
    layout: &Layout,
    member: usize,
    u: f64,
    backlash: f64,
    side: f64,
    root_radius: f64,
    pitch_radius: f64,
    tip_radius: f64,
) -> Result<Vec<Polar>, Invalid> {
    let ctx = context(layout, member, u, backlash, side)?;
    let t0 = pitch_roll(&ctx);
    let pitch = ctx.eval(t0).ok_or_else(|| {
        invalid(
            "trace_angle_deg",
            tr(
                "Сингулярность плоской венцовой образующей на делительном радиусе.",
                "Singularity of the flat crown generatrix at the pitch radius.",
            ),
        )
    })?;
    if (pitch.radius - pitch_radius).abs() > 2e-8 * pitch_radius.max(1.0) {
        return Err(invalid(
            "trace_angle_deg",
            tr(
                "Численная делительная точка не лежит на делительном конусе.",
                "The numeric pitch point does not lie on the pitch cone.",
            ),
        ));
    }
    let tip_branch = roll_branch(&ctx, pitch, pitch_radius, tip_radius, true);
    if !tip_branch.reached {
        return Err(invalid(
            "trace_angle_deg",
            tr(
                "Рабочая ветвь плоской венцовой образующей сворачивается до вершины зуба. Измените угол линии, ширину или профиль.",
                "The working branch of the flat crown generatrix collapses before the tooth tip. Change the trace angle, width, or profile.",
            ),
        ));
    }
    let root_branch = roll_branch(&ctx, pitch, pitch_radius, root_radius, false);
    let last_root = root_branch.samples.last().copied().ok_or_else(|| {
        invalid(
            "trace_angle_deg",
            tr(
                "Нет непрерывной корневой ветви плоской венцовой образующей.",
                "No continuous root branch of the flat crown generatrix.",
            ),
        )
    })?;
    if pitch_radius - last_root.radius <= 1e-8 {
        return Err(invalid(
            "trace_angle_deg",
            tr(
                "Корневая ветвь не покидает делительный радиус до первой сингулярности.",
                "The root branch does not leave the pitch radius before the first singularity.",
            ),
        ));
    }
    let generated_root = if root_branch.reached {
        root_radius
    } else {
        last_root.radius
    };
    if generated_root >= tip_radius {
        return Err(invalid(
            "trace_angle_deg",
            tr(
                "Непрерывная ветвь не оставляет активной высоты зуба.",
                "The continuous branch leaves no active tooth height.",
            ),
        ));
    }
    let radius_at = |index: usize| {
        root_radius + (tip_radius - root_radius) * index as f64 / (FLANK_POINTS - 1) as f64
    };
    let first_active = if root_branch.reached {
        0
    } else {
        (0..FLANK_POINTS)
            .find(|&index| radius_at(index) >= generated_root)
            .ok_or_else(|| {
                invalid(
                    "trace_angle_deg",
                    tr(
                        "Непрерывная ветвь не достигает даже первой активной радиальной линии.",
                        "The continuous branch does not even reach the first active radial line.",
                    ),
                )
            })?
    };
    if FLANK_POINTS - first_active < 4 {
        return Err(invalid(
            "trace_angle_deg",
            tr(
                "После облегчения корня остаётся слишком мало активной образующей.",
                "Too little active generatrix remains after root relief.",
            ),
        ));
    }
    let first_radius = radius_at(first_active);
    let first_generated = if first_radius >= pitch_radius {
        solve_radius(&ctx, &tip_branch, first_radius, pitch_radius)
    } else {
        solve_radius(&ctx, &root_branch, first_radius, pitch_radius)
    }
    .ok_or_else(|| {
        invalid(
            "trace_angle_deg",
            tr(
                "Не удалось продолжить непрерывную ветвь образующей до первого активного радиуса.",
                "Could not extend the continuous generatrix branch to the first active radius.",
            ),
        )
    })?;
    let mut points = Vec::with_capacity(FLANK_POINTS);
    for index in 0..FLANK_POINTS {
        let radius = radius_at(index);
        if index < first_active {
            // Explicit non-conjugate relief: radially inward at the first active
            // azimuth, never wider than the generated flank it continues.
            points.push(Polar {
                radius,
                azimuth: first_generated.azimuth,
            });
            continue;
        }
        let generated = if index == first_active {
            Some(first_generated)
        } else if radius >= pitch_radius {
            solve_radius(&ctx, &tip_branch, radius, pitch_radius)
        } else {
            solve_radius(&ctx, &root_branch, radius, pitch_radius)
        }
        .ok_or_else(|| {
            invalid(
                "trace_angle_deg",
                tr(
                    "Не удалось продолжить непрерывную ветвь образующей до активного радиуса.",
                    "Could not extend the continuous generatrix branch to the active radius.",
                ),
            )
        })?;
        points.push(Polar {
            radius,
            azimuth: generated.azimuth,
        });
    }
    for pair in points.windows(2) {
        if pair[1].radius <= pair[0].radius + 1e-9 {
            return Err(invalid(
                "trace_angle_deg",
                tr(
                "Активные радиусы фланга перестали быть монотонными.",
                "The flank active radii stopped being monotone.",
            ),
            ));
        }
    }
    Ok(points)
}

fn interpolated_azimuth(points: &[Polar], radius: f64) -> Option<f64> {
    if points.len() < 2 || radius < points[0].radius || radius > points[points.len() - 1].radius {
        return None;
    }
    for pair in points.windows(2) {
        let a = pair[0];
        let b = pair[1];
        if radius <= b.radius {
            if (b.radius - a.radius).abs() < 1e-12 {
                return Some(a.azimuth);
            }
            let f = (radius - a.radius) / (b.radius - a.radius);
            return Some(a.azimuth + (b.azimuth - a.azimuth) * f);
        }
    }
    None
}

fn angular_gap_positive(
    negative: &[Polar],
    positive: &[Polar],
    root_radius: f64,
    tip_radius: f64,
    tooth_pitch: f64,
) -> bool {
    const LEVELS: usize = 32;
    (0..LEVELS).all(|index| {
        let radius = root_radius + (tip_radius - root_radius) * index as f64 / (LEVELS - 1) as f64;
        let Some(n) = interpolated_azimuth(negative, radius) else {
            return false;
        };
        let Some(p) = interpolated_azimuth(positive, radius) else {
            return false;
        };
        let width = p - n;
        width.is_finite() && width > 1e-8 && tooth_pitch - width > 1e-8
    })
}

/// One fixed-index full outline of the theoretical flat-sided crown-generated
/// oblique member in the transverse section at cone distance `u`.
pub(super) fn section(
    layout: &Layout,
    member: usize,
    u: f64,
    backlash: f64,
) -> Result<Vec<[f64; 2]>, Invalid> {
    let delta = layout.reference.pitch_angle_deg[member].to_radians();
    let z = u * delta.cos();
    let module = layout.spec.outer_module;
    let outer_distance = layout.reference.outer_distance;
    let tip_angle = delta + (module / outer_distance).atan();
    let root_angle = delta - (1.25 * module / outer_distance).atan();
    if root_angle <= 0.0 || tip_angle >= PI / 2.0 {
        return Err(invalid(
            "shaft_angle_deg",
            tr(
                "Угол конуса не оставляет места для вершины и впадины зуба.",
                "The cone angle leaves no room for the tooth tip and root.",
            ),
        ));
    }
    let root_radius = z * root_angle.tan();
    let pitch_radius = u * delta.sin();
    let tip_radius = z * tip_angle.tan();
    if !(root_radius < pitch_radius && pitch_radius < tip_radius) {
        return Err(invalid(
            "outer_module_mm",
            tr(
                "Высота зуба несовместима с сечением тангенциальной конической пары.",
                "The tooth height is incompatible with the tangential bevel-pair section.",
            ),
        ));
    }
    let negative = flank(
        layout,
        member,
        u,
        backlash,
        -1.0,
        root_radius,
        pitch_radius,
        tip_radius,
    )?;
    let positive = flank(
        layout,
        member,
        u,
        backlash,
        1.0,
        root_radius,
        pitch_radius,
        tip_radius,
    )?;
    let teeth = layout.spec.teeth[member];
    let tooth_pitch = 2.0 * PI / f64::from(teeth);
    if !angular_gap_positive(&negative, &positive, root_radius, tip_radius, tooth_pitch) {
        return Err(invalid(
            "trace_angle_deg",
            tr(
                "Фланки зуба пересеклись или впадина сомкнулась на согласованном радиусе.",
                "The tooth flanks crossed or the root closed at the matched radius.",
            ),
        ));
    }
    let mut outline = Vec::with_capacity(
        teeth as usize * (2 * FLANK_POINTS + CREST_ARC_POINTS + ROOT_ARC_POINTS),
    );
    let polar = |radius: f64, azimuth: f64, tooth: u32, outline: &mut Vec<[f64; 2]>| {
        let angle = f64::from(tooth) * tooth_pitch + azimuth;
        outline.push([radius * angle.cos(), radius * angle.sin()]);
    };
    for tooth in 0..teeth {
        for point in &negative {
            polar(point.radius, point.azimuth, tooth, &mut outline);
        }
        let negative_tip = negative.last().unwrap().azimuth;
        let positive_tip = positive.last().unwrap().azimuth;
        for index in 1..=CREST_ARC_POINTS {
            let fraction = index as f64 / (CREST_ARC_POINTS + 1) as f64;
            polar(
                tip_radius,
                negative_tip + (positive_tip - negative_tip) * fraction,
                tooth,
                &mut outline,
            );
        }
        for point in positive.iter().rev() {
            polar(point.radius, point.azimuth, tooth, &mut outline);
        }
        let positive_root = positive[0].azimuth;
        let next_negative_root = negative[0].azimuth + tooth_pitch;
        let gap = next_negative_root - positive_root;
        if !(gap.is_finite() && gap > 1e-8) {
            return Err(invalid(
                "trace_angle_deg",
                tr(
                    "Корневая дуга соседних зубьев самопересекается.",
                    "The root arc of adjacent teeth self-intersects.",
                ),
            ));
        }
        for index in 1..=ROOT_ARC_POINTS {
            let fraction = index as f64 / (ROOT_ARC_POINTS + 1) as f64;
            polar(
                root_radius,
                positive_root + gap * fraction,
                tooth,
                &mut outline,
            );
        }
    }
    Ok(outline)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn layout(beta_degrees: f64) -> Layout {
        Layout::solve(&json!({"family":"oblique","trace_angle_deg":beta_degrees})).unwrap()
    }

    #[test]
    fn crown_plane_dot_and_meshing_residual_are_zero() {
        let layout = layout(30.0);
        let u = layout.reference.outer_distance - layout.spec.face_width / 2.0;
        for member in 0..2 {
            for side in [-1.0, 1.0] {
                let ctx = context(&layout, member, u, 0.15, side).unwrap();
                let t0 = pitch_roll(&ctx);
                for roll in [t0 - 0.09, t0, t0 + 0.09] {
                    let p = ctx.eval(roll).unwrap();
                    let (nx, ny, nz) = ctx.normal(roll);
                    let plane = nx * p.x + ny * p.y + nz * p.z - ctx.crown_offset;
                    let meshing = nz * p.y - ny * p.z;
                    assert!(plane.abs() < 1e-9, "plane residual {plane}");
                    assert!(meshing.abs() < 1e-9, "meshing residual {meshing}");
                }
                let pitch = ctx.eval(t0).unwrap();
                let half = PI / (2.0 * f64::from(ctx.teeth))
                    - ctx.backlash / (4.0 * ctx.outer_distance * ctx.sin_delta);
                let center_phase = pitch.azimuth - side * half;
                assert!((pitch.radius - u * ctx.sin_delta).abs() < 1e-9);
                assert!((center_phase + t0 / ctx.sin_delta).abs() < 1e-9);
            }
        }
    }

    #[test]
    fn opposite_hands_mirror_the_crown_pitch_trace() {
        let plus = layout(30.0);
        let minus = layout(-30.0);
        for member in 0..2 {
            let u = plus.reference.outer_distance;
            let plus_ctx = context(&plus, member, u, 0.15, 1.0).unwrap();
            let minus_ctx = context(&minus, member, u, 0.15, 1.0).unwrap();
            let plus_t = pitch_roll(&plus_ctx);
            let minus_t = pitch_roll(&minus_ctx);
            assert!((plus_t + minus_t).abs() < 1e-12);
            assert!(
                (u * (plus_ctx.beta + plus_t).sin() + plus_ctx.crown_offset).abs() < 1e-9,
                "pitch generator is not tangent to the crown offset circle"
            );
            assert!((u * (minus_ctx.beta + minus_t).sin() + minus_ctx.crown_offset).abs() < 1e-9);
        }
    }

    #[test]
    fn tooth_and_gap_widths_stay_positive_for_both_hands() {
        for beta in [-30.0, 30.0] {
            let layout = layout(beta);
            for member in 0..2 {
                let heel = layout.reference.outer_distance;
                for u in [heel - layout.spec.face_width, heel] {
                    let delta = layout.reference.pitch_angle_deg[member].to_radians();
                    let z = u * delta.cos();
                    let module = layout.spec.outer_module;
                    let root = z
                        * (delta - (1.25 * module / layout.reference.outer_distance).atan()).tan();
                    let pitch_radius = u * delta.sin();
                    let tip = z * (delta + (module / layout.reference.outer_distance).atan()).tan();
                    let negative =
                        flank(&layout, member, u, 0.15, -1.0, root, pitch_radius, tip).unwrap();
                    let positive =
                        flank(&layout, member, u, 0.15, 1.0, root, pitch_radius, tip).unwrap();
                    let tooth_pitch = 2.0 * PI / f64::from(layout.spec.teeth[member]);
                    assert!(
                        angular_gap_positive(&negative, &positive, root, tip, tooth_pitch),
                        "tooth/gap width failed at member {member}, u {u}"
                    );
                    let negative_shift = 0.5
                        * (interpolated_azimuth(&negative, tip).unwrap()
                            + interpolated_azimuth(&negative, root).unwrap());
                    let positive_shift = 0.5
                        * (interpolated_azimuth(&positive, tip).unwrap()
                            + interpolated_azimuth(&positive, root).unwrap());
                    assert!(
                        (negative_shift + positive_shift).abs() > 1e-6,
                        "flanks unexpectedly mirror one another at member {member}, u {u}"
                    );
                }
            }
        }
    }

    #[test]
    fn sections_have_fixed_counts_at_all_stations() {
        for beta in [-30.0, 30.0] {
            let layout = layout(beta);
            let heel = layout.reference.outer_distance;
            let toe = heel - layout.spec.face_width;
            let mut counts = [0usize; 2];
            for member in 0..2 {
                for station in 0..9 {
                    let u = toe + (heel - toe) * station as f64 / 8.0;
                    let section = section(&layout, member, u, 0.15).unwrap();
                    let expected = layout.spec.teeth[member] as usize
                        * (2 * FLANK_POINTS + CREST_ARC_POINTS + ROOT_ARC_POINTS);
                    assert_eq!(section.len(), expected);
                    assert!(section.iter().all(|p| p[0].is_finite() && p[1].is_finite()));
                    if station == 0 {
                        counts[member] = section.len();
                    } else {
                        assert_eq!(counts[member], section.len());
                    }
                }
            }
        }
    }
}
