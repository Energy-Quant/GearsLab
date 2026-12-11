//! Reusable transverse half-width laws for cylindrical worm thread forms.
//!
//! ZA remains the exact straight axial-line expression used by earlier GearLab
//! versions.  The other ISO 10828 form classes are sampled once over the whole
//! hobbing radius interval; contact bisection then interpolates immutable data
//! instead of running nonlinear envelope searches in its hot path.
use crate::spur::{Invalid, invalid, tr, trf};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Za,
    Zn,
    Zi,
    Zk,
    Zc,
}

impl Kind {
    pub(super) fn parse(value: Option<&str>) -> Result<Self, Invalid> {
        match value.unwrap_or("za") {
            "za" => Ok(Self::Za),
            "zn" => Ok(Self::Zn),
            "zi" => Ok(Self::Zi),
            "zk" => Ok(Self::Zk),
            "zc" => Ok(Self::Zc),
            _ => Err(invalid(
                "worm_profile",
                tr("Выберите профиль ZA, ZN, ZI, ZK или ZC.", "Select a ZA, ZN, ZI, ZK, or ZC profile."),
            )),
        }
    }

    pub(super) fn code(self) -> &'static str {
        match self {
            Self::Za => "ZA",
            Self::Zn => "ZN",
            Self::Zi => "ZI",
            Self::Zk => "ZK",
            Self::Zc => "ZC",
        }
    }

    pub(super) fn id(self) -> &'static str {
        match self {
            Self::Za => "za",
            Self::Zn => "zn",
            Self::Zi => "zi",
            Self::Zk => "zk",
            Self::Zc => "zc",
        }
    }
}

#[derive(Debug)]
pub(super) struct Profile {
    kind: Kind,
    samples: Vec<Sample>,
    rmin: f64,
    step: f64,
}

#[derive(Clone, Copy, Debug)]
struct Sample {
    width: f64,
    slope: f64,
}

fn invalid_profile(message: impl Into<String>) -> Invalid {
    invalid("axial_pressure_angle_deg", message)
}

fn zn_half_width(r: f64, rp: f64, pitch: f64, h: f64, alpha_x: f64) -> Option<f64> {
    let gamma = (h / rp).atan();
    let alpha_n = (alpha_x.tan() * gamma.cos()).atan();
    let (s, c) = gamma.sin_cos();
    let a = pitch * c / 4.0;
    let b = alpha_n.tan();
    // Eliminate the cutter parameter t.  The larger root is the positive,
    // continuously reachable side of the straight normal generator.
    let qa = 1.0 + b * b * s * s;
    let qb = 2.0 * (rp + a * b * s * s);
    let qc = rp * rp + a * a * s * s - r * r;
    let disc = qb * qb - 4.0 * qa * qc;
    if !(disc >= 0.0) {
        return None;
    }
    let t = (-qb + disc.sqrt()) / (2.0 * qa);
    let w = a + t * b;
    let x = rp + t;
    let y = -w * s;
    let z = w * c;
    let g = z - h * y.atan2(x);
    let g0 = {
        let qc = rp * rp + a * a * s * s - rp * rp;
        let disc = qb * qb - 4.0 * qa * qc;
        if !(disc >= 0.0) {
            return None;
        }
        let t = (-qb + disc.sqrt()) / (2.0 * qa);
        let w = a + t * b;
        w * c - h * (-w * s).atan2(rp + t)
    };
    Some(pitch / 4.0 - (g - g0))
}

fn zi_geometry(rp: f64, h: f64, alpha_x: f64) -> f64 {
    rp / (1.0 + (rp * alpha_x.tan() / h).powi(2)).sqrt()
}

fn zi_involute(r: f64, rb: f64) -> Option<f64> {
    if r < rb {
        return None;
    }
    Some(((r / rb).powi(2) - 1.0).sqrt() - (rb / r).acos())
}

fn rotary_a(q: f64, kind: Kind, a0: f64, radius: f64, arc: f64, alpha_n: f64) -> Option<f64> {
    match kind {
        Kind::Zk => Some(a0 + (radius - q) * alpha_n.tan()),
        Kind::Zc => {
            let x = q - radius + arc * alpha_n.sin();
            let inside = arc * arc - x * x;
            (inside >= 0.0).then(|| a0 - arc * alpha_n.cos() + inside.sqrt())
        }
        _ => None,
    }
}

fn rotary_z(
    r: f64,
    theta: f64,
    kind: Kind,
    rp: f64,
    h: f64,
    gamma: f64,
    a0: f64,
    radius: f64,
    arc: f64,
    alpha_n: f64,
) -> Option<f64> {
    let (st, ct) = theta.sin_cos();
    let x = r * ct;
    let y = r * st;
    let (sg, cg) = gamma.sin_cos();
    let initial = h * theta + a0 / cg;
    if kind == Kind::Zk {
        // Eliminate the square root in `-y sinγ+z cosγ=a0+(R-Q)tanαn`
        // exactly, then reject either squared branch by the original equation.
        let t = alpha_n.tan();
        let c0 = -y * sg - a0 - radius * t;
        let xa = rp + radius - x;
        let qa = cg * cg - t * t * sg * sg;
        if qa.abs() < 1e-12 {
            return None;
        }
        let qb = 2.0 * (cg * c0 - t * t * y * cg * sg);
        let qc = c0 * c0 - t * t * (xa * xa + y * y * cg * cg);
        let disc = qb * qb - 4.0 * qa * qc;
        if !(disc >= 0.0) {
            return None;
        }
        let root = disc.sqrt();
        return [(-qb + root) / (2.0 * qa), (-qb - root) / (2.0 * qa)]
            .into_iter()
            .filter(|z| {
                let q = (rp + radius - x).hypot(y * cg + z * sg);
                rotary_a(q, kind, a0, radius, arc, alpha_n)
                    .is_some_and(|a| (-y * sg + z * cg - a).abs() < 1e-8)
            })
            .min_by(|a, b| (a - initial).abs().total_cmp(&(b - initial).abs()));
    }
    let mut z = initial;
    for _ in 0..32 {
        let q = (rp + radius - x).hypot(y * cg + z * sg);
        if !(q.is_finite() && q > 1e-9) {
            return None;
        }
        let a = rotary_a(q, kind, a0, radius, arc, alpha_n)?;
        let f = -y * sg + z * cg - a;
        if f.abs() < 1e-10 {
            return Some(z);
        }
        let v = y * cg + z * sg;
        let b = q - radius + arc * alpha_n.sin();
        let inside = arc * arc - b * b;
        if !(inside > 0.0 && q > 0.0) {
            return None;
        }
        let t = inside.sqrt();
        let derivative = cg + b * v * sg / (t * q);
        if !(derivative.is_finite() && derivative.abs() > 1e-8) {
            return None;
        }
        let next = z - f / derivative;
        if !next.is_finite() || next.abs() > 1000.0 {
            return None;
        }
        if (next - z).abs() < 1e-11 {
            let q = (rp + radius - x).hypot(y * cg + next * sg);
            let a = rotary_a(q, kind, a0, radius, arc, alpha_n)?;
            return ((-y * sg + next * cg - a).abs() < 1e-8).then_some(next);
        }
        z = next;
    }
    None
}

fn rotary_objective(
    r: f64,
    theta: f64,
    kind: Kind,
    rp: f64,
    h: f64,
    gamma: f64,
    a0: f64,
    radius: f64,
    arc: f64,
    alpha_n: f64,
) -> Option<f64> {
    Some(rotary_z(r, theta, kind, rp, h, gamma, a0, radius, arc, alpha_n)? - h * theta)
}

fn rotary_groove(
    r: f64,
    rp: f64,
    pitch: f64,
    h: f64,
    alpha_x: f64,
    kind: Kind,
    tool_diameter: f64,
    arc_radius: f64,
) -> Option<f64> {
    let gamma = (h / rp).atan();
    let alpha_n = (alpha_x.tan() * gamma.cos()).atan();
    let radius = tool_diameter / 2.0;
    let a0 = pitch * gamma.cos() / 4.0;
    let objective = |theta| {
        rotary_objective(
            r, theta, kind, rp, h, gamma, a0, radius, arc_radius, alpha_n,
        )
    };
    // Coarse brackets are symmetric about the best sample.  The bounded golden
    // refinement below never recentres asymmetrically and never leaves this interval.
    let range = 0.9_f64;
    let n = 12usize;
    let coarse = 2.0 * range / n as f64;
    let mut best: Option<(f64, usize)> = None;
    let mut valid = 0usize;
    for i in 0..=n {
        let theta = -range + coarse * i as f64;
        if let Some(value) = objective(theta) {
            valid += 1;
            if best.is_none_or(|(b, _)| value > b) {
                best = Some((value, i));
            }
        }
    }
    let (_, best_index) = best?;
    if valid < 5 {
        return None;
    }
    let centre = -range + coarse * best_index as f64;
    let mut lo = (centre - coarse).max(-range);
    let mut hi = (centre + coarse).min(range);
    if !(hi > lo) {
        return None;
    }
    // Golden-section maximization carries one interior value forward, so each
    // iteration costs one nonlinear solve rather than rescanning a 3x3 patch.
    const PHI: f64 = 0.6180339887498949;
    let value_or_neg_inf = |theta| objective(theta).unwrap_or(f64::NEG_INFINITY);
    let mut x1 = hi - PHI * (hi - lo);
    let mut x2 = lo + PHI * (hi - lo);
    let mut f1 = value_or_neg_inf(x1);
    let mut f2 = value_or_neg_inf(x2);
    for _ in 0..18 {
        if f1 < f2 {
            lo = x1;
            x1 = x2;
            f1 = f2;
            x2 = lo + PHI * (hi - lo);
            f2 = value_or_neg_inf(x2);
        } else {
            hi = x2;
            x2 = x1;
            f2 = f1;
            x1 = hi - PHI * (hi - lo);
            f1 = value_or_neg_inf(x1);
        }
    }
    let theta = 0.5 * (lo + hi);
    objective(theta).or(Some(f1.max(f2)).filter(|v| v.is_finite()))
}

fn rotary_half_width(
    r: f64,
    rp: f64,
    pitch: f64,
    h: f64,
    alpha_x: f64,
    kind: Kind,
    tool_diameter: f64,
    arc_radius: f64,
    pitch_groove: Option<f64>,
) -> Option<f64> {
    let g = rotary_groove(r, rp, pitch, h, alpha_x, kind, tool_diameter, arc_radius)?;
    let g0 = pitch_groove
        .or_else(|| rotary_groove(rp, rp, pitch, h, alpha_x, kind, tool_diameter, arc_radius))?;
    Some(pitch / 4.0 - (g - g0))
}

fn raw_width(
    kind: Kind,
    r: f64,
    rp: f64,
    pitch: f64,
    h: f64,
    alpha_x: f64,
    tool_diameter: f64,
    arc_radius: f64,
) -> Option<f64> {
    match kind {
        Kind::Za => Some(pitch / 4.0 - (r - rp) * alpha_x.tan()),
        Kind::Zi => {
            let rb = zi_geometry(rp, h, alpha_x);
            Some(pitch / 4.0 - h * (zi_involute(r, rb)? - zi_involute(rp, rb)?))
        }
        Kind::Zn => zn_half_width(r, rp, pitch, h, alpha_x),
        Kind::Zk | Kind::Zc => rotary_half_width(
            r,
            rp,
            pitch,
            h,
            alpha_x,
            kind,
            tool_diameter,
            arc_radius,
            None,
        ),
    }
}

impl Profile {
    pub(super) fn kind(&self) -> Kind {
        self.kind
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(
        kind: Kind,
        pitch: f64,
        lead_per_radian: f64,
        pitch_radius: f64,
        alpha_x_deg: f64,
        rmin: f64,
        rmax: f64,
        tool_diameter: f64,
        arc_radius: f64,
    ) -> Result<Arc<Self>, Invalid> {
        if kind == Kind::Za {
            return Ok(Arc::new(Self {
                kind,
                samples: Vec::new(),
                rmin,
                step: 1.0,
            }));
        }
        if !(rmin.is_finite() && rmax.is_finite() && rmin > 0.0 && rmax > rmin) {
            return Err(invalid_profile(tr(
                "Некорректный рабочий радиус профиля червяка.",
                "Invalid working radius of the worm profile.",
            )));
        }
        if matches!(kind, Kind::Zk | Kind::Zc) {
            if !(20.0..=400.0).contains(&tool_diameter) {
                return Err(invalid(
                    "tool_diameter_mm",
                    tr(
                        "Допустимый диаметр инструмента: 20–400 мм.",
                        "Allowed tool diameter: 20–400 mm.",
                    ),
                ));
            }
            if kind == Kind::Zc && !(0.5..=2000.0).contains(&arc_radius) {
                return Err(invalid(
                    "tool_arc_radius_mm",
                    tr(
                        "Радиус дуги инструмента ZC: 0,5–2000 мм. Это кривизна режущей дуги, а не радиус корпуса инструмента; при складке огибающей обычно выбирают больший радиус, например 100 мм.",
                        "ZC tool arc radius: 0.5–2000 mm. This is the cutting-arc curvature, not the tool-body radius; when the envelope folds, a larger radius such as 100 mm is usually chosen.",
                    ),
                ));
            }
        }
        let alpha_x = alpha_x_deg.to_radians();
        let h = lead_per_radian;
        if kind == Kind::Zi {
            let rb = zi_geometry(pitch_radius, h, alpha_x);
            if rmin < rb * (1.0 + 1e-10) {
                return Err(invalid_profile(trf!(
                    "Для ZI обнажается область ниже основного цилиндра Ø{:.3} мм. Увеличьте диаметр впадин или измените угол/подъём; скрытый срез не подставляется.",
                    "For ZI the region below the base cylinder Ø{:.3} mm is exposed. Increase the root diameter or change the angle/lead; the hidden cut is not substituted.",
                    2.0 * rb
                )));
            }
        }
        const N: usize = 160;
        const ROTARY_N: usize = 48;
        let n_samples = if matches!(kind, Kind::Zk | Kind::Zc) {
            ROTARY_N
        } else {
            N
        };
        let step = (rmax - rmin) / n_samples as f64;
        let rotary = matches!(kind, Kind::Zk | Kind::Zc);
        let pitch_groove = rotary
            .then(|| {
                rotary_groove(
                    pitch_radius,
                    pitch_radius,
                    pitch,
                    h,
                    alpha_x,
                    kind,
                    tool_diameter,
                    arc_radius,
                )
            })
            .flatten();
        if rotary && pitch_groove.is_none() {
            return Err(invalid_profile(tr(
                "Профиль не определён на делительном радиусе.",
                "The profile is not defined at the pitch radius.",
            )));
        }
        let mut widths = Vec::with_capacity(n_samples + 1);
        for i in 0..=n_samples {
            let r = rmin + step * i as f64;
            let width = if rotary {
                let g = rotary_groove(
                    r,
                    pitch_radius,
                    pitch,
                    h,
                    alpha_x,
                    kind,
                    tool_diameter,
                    arc_radius,
                );
                g.map(|g| pitch / 4.0 - (g - pitch_groove.unwrap()))
            } else {
                raw_width(
                    kind,
                    r,
                    pitch_radius,
                    pitch,
                    h,
                    alpha_x,
                    tool_diameter,
                    arc_radius,
                )
            }
            .filter(|w| w.is_finite())
            .ok_or_else(|| {
                invalid_profile(tr(
                    "Профиль инструмента не имеет действительной огибающей на рабочем радиусе. Измените диаметр, угол или параметры инструмента.",
                    "The tool profile has no real envelope at the working radius. Change the diameter, angle, or tool parameters.",
                ))
            })?;
            widths.push(width);
        }
        let at_pitch = if rotary {
            pitch / 4.0
        } else {
            raw_width(
                kind,
                pitch_radius,
                pitch_radius,
                pitch,
                h,
                alpha_x,
                tool_diameter,
                arc_radius,
            )
            .ok_or_else(|| {
                invalid_profile(tr(
                    "Профиль не определён на делительном радиусе.",
                    "The profile is not defined at the pitch radius.",
                ))
            })?
        };
        if (at_pitch - pitch / 4.0).abs() > 1e-5 * pitch {
            return Err(invalid_profile(tr(
                "Численный профиль не нормализуется к делительной полуширине.",
                "The numeric profile does not normalize to the pitch half-width.",
            )));
        }
        let mut samples = Vec::with_capacity(n_samples + 1);
        for i in 0..=n_samples {
            let derivative = if i == 0 {
                (widths[1] - widths[0]) / step
            } else if i == n_samples {
                (widths[n_samples] - widths[n_samples - 1]) / step
            } else {
                (widths[i + 1] - widths[i - 1]) / (2.0 * step)
            };
            samples.push(Sample {
                width: widths[i],
                slope: -derivative,
            });
        }
        Ok(Arc::new(Self {
            kind,
            samples,
            rmin,
            step,
        }))
    }

    /// Cubic Hermite interpolation.  Sampled `slope` is the positive radial
    /// slope `-H'(r)` in millimetres per millimetre; width derivative is its
    /// negative, and the public slope is differentiated from the same cubic so
    /// contact geometry cannot disagree with the interpolated half-width.
    fn interpolate(&self, r: f64) -> Option<(f64, f64)> {
        if self.kind == Kind::Za {
            return None;
        }
        let intervals = self.samples.len() - 1;
        let x = (r - self.rmin) / self.step;
        if !(x.is_finite() && x >= -1e-10 && x <= intervals as f64 + 1e-10) {
            return None;
        }
        let x = x.clamp(0.0, intervals as f64);
        let i = (x.floor() as usize).min(intervals - 1);
        let t = x - i as f64;
        let h = self.step;
        let a = self.samples[i];
        let b = self.samples[i + 1];
        // Hermite tangents are width derivatives, hence `-slope`.
        let ma = -a.slope;
        let mb = -b.slope;
        let t2 = t * t;
        let t3 = t2 * t;
        let width = (2.0 * t3 - 3.0 * t2 + 1.0) * a.width
            + (t3 - 2.0 * t2 + t) * h * ma
            + (-2.0 * t3 + 3.0 * t2) * b.width
            + (t3 - t2) * h * mb;
        let dwidth = ((6.0 * t2 - 6.0 * t) * a.width
            + (3.0 * t2 - 4.0 * t + 1.0) * h * ma
            + (-6.0 * t2 + 6.0 * t) * b.width
            + (3.0 * t2 - 2.0 * t) * h * mb)
            / h;
        (width.is_finite() && dwidth.is_finite()).then_some((width, -dwidth))
    }

    pub(super) fn width(&self, r: f64) -> Option<f64> {
        self.interpolate(r).map(|v| v.0)
    }

    /// Positive cutter-side slope `-H'(r)` used in the transverse normal.
    pub(super) fn slope(&self, r: f64) -> Option<f64> {
        self.interpolate(r).map(|v| v.1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::PI;

    fn make(kind: Kind) -> Arc<Profile> {
        Profile::new(kind, 3.0 * PI, 3.0, 22.0, 20.0, 18.0, 26.0, 80.0, 100.0).unwrap()
    }

    #[test]
    fn zi_matches_independent_involute_definition() {
        let p = make(Kind::Zi);
        let rb = 22.0 / (1.0 + (22.0 * 20.0_f64.to_radians().tan() / 3.0).powi(2)).sqrt();
        for r in [19.0, 22.0, 25.5] {
            let inv = |r: f64| ((r / rb).powi(2) - 1.0).sqrt() - (rb / r).acos();
            let expected = 3.0 * PI / 4.0 - 3.0 * (inv(r) - inv(22.0));
            assert!((p.width(r).unwrap() - expected).abs() < 2e-6);
            let slope = 3.0 * (r * r - rb * rb).sqrt() / (r * rb);
            assert!((p.slope(r).unwrap() - slope).abs() < 2e-5);
        }
    }

    #[test]
    fn zn_matches_the_normal_generator_quadratic() {
        let p = make(Kind::Zn);
        for r in [19.0, 22.0, 25.5] {
            let expected = zn_half_width(r, 22.0, 3.0 * PI, 3.0, 20.0_f64.to_radians()).unwrap();
            assert!((p.width(r).unwrap() - expected).abs() < 2e-6);
        }
    }

    #[test]
    fn every_cylindrical_profile_keeps_pitch_width_and_differs_off_pitch() {
        let profiles: Vec<_> = [Kind::Za, Kind::Zn, Kind::Zi, Kind::Zk, Kind::Zc]
            .into_iter()
            .map(make)
            .collect();
        for p in &profiles {
            let width = if p.kind() == Kind::Za {
                3.0 * PI / 4.0
            } else {
                p.width(22.0).unwrap()
            };
            assert!((width - 3.0 * PI / 4.0).abs() < 2e-5);
        }
        for (i, a) in profiles.iter().enumerate() {
            for b in &profiles[i + 1..] {
                let aw = if a.kind() == Kind::Za {
                    3.0 * PI / 4.0 - 3.0 * 20f64.to_radians().tan()
                } else {
                    a.width(25.0).unwrap()
                };
                let bw = if b.kind() == Kind::Za {
                    3.0 * PI / 4.0 - 3.0 * 20f64.to_radians().tan()
                } else {
                    b.width(25.0).unwrap()
                };
                assert!((aw - bw).abs() > 1e-5);
            }
        }
    }

    #[test]
    fn rotary_profiles_respond_to_tool_dimensions_and_keep_pitch_width() {
        let narrow =
            Profile::new(Kind::Zk, 3.0 * PI, 3.0, 22.0, 20.0, 18.0, 26.0, 60.0, 20.0).unwrap();
        let wide = make(Kind::Zk);
        assert!((wide.width(22.0).unwrap() - 3.0 * PI / 4.0).abs() < 2e-5);
        assert!(
            (narrow.width(25.0).unwrap() - wide.width(25.0).unwrap()).abs() > 1e-3,
            "ZK must depend on tool diameter"
        );
        let small =
            Profile::new(Kind::Zc, 3.0 * PI, 3.0, 22.0, 20.0, 18.0, 26.0, 80.0, 100.0).unwrap();
        let large =
            Profile::new(Kind::Zc, 3.0 * PI, 3.0, 22.0, 20.0, 18.0, 26.0, 80.0, 150.0).unwrap();
        assert!((large.width(22.0).unwrap() - 3.0 * PI / 4.0).abs() < 2e-5);
        assert!(
            (small.width(25.0).unwrap() - large.width(25.0).unwrap()).abs() > 1e-3,
            "ZC must depend on tool curvature"
        );
    }

    #[test]
    fn zc_default_is_positive_monotonic_and_small_curvature_is_explicitly_rejected() {
        let p = Profile::new(Kind::Zc, 3.0 * PI, 3.0, 22.0, 20.0, 18.0, 26.0, 80.0, 100.0).unwrap();
        let root = 18.0;
        let tip = 25.6;
        let rw = p.width(root).unwrap();
        let tw = p.width(tip).unwrap();
        assert!(rw > tw && tw > 0.0);
        assert!(p.slope(root).unwrap() > p.slope(tip).unwrap());
        assert!(p.slope(tip).unwrap() > 0.0);
        // A small curvature may still describe a worm-only thread; the pair
        // regression in reference.rs rejects its folded wheel envelope with the
        // tool_arc_radius_mm field instead of blaming face width.
        assert!(Profile::new(Kind::Zc, 3.0 * PI, 3.0, 22.0, 20.0, 18.0, 26.0, 80.0, 20.0).is_ok());
    }
}
