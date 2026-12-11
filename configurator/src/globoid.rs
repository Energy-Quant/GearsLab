//! Numerical Hindley-type globoid worm draft geometry.
//!
//! This is a sampled form-class model, not a claimed DIN/ISO rating, generated
//! production tooth surface, or tooth-contact analysis.  The worm throat is a
//! circular-arc hourglass in the axial plane; wheel grooves are sampled from
//! the virtual-hob sweep equations documented in SPATIAL.md.
use crate::spur::{Invalid, invalid, tr};
use crate::za::WheelSection;
use std::f64::consts::{FRAC_PI_2, PI, TAU};

#[derive(Clone, Copy)]
pub(super) struct Globoid {
    pub starts: u32,
    pub teeth: u32,
    pub axial_pitch: f64,
    pub center: f64,
    pub pitch_radius: f64,
    pub root_radius: f64,
    pub tip_radius: f64,
    pub pressure_angle: f64,
    pub length: f64,
}

#[derive(Debug)]
pub(super) struct WormSection {
    pub z: f64,
    pub outline: Vec<[f64; 2]>,
    pub root_radius: f64,
    pub tip_radius: f64,
    pub rotation: f64,
}

impl Globoid {
    fn module(&self) -> f64 {
        self.axial_pitch / PI
    }

    fn ratio_q(&self) -> f64 {
        f64::from(self.starts) / f64::from(self.teeth)
    }

    fn wheel_pitch_radius(&self) -> f64 {
        self.center - self.pitch_radius
    }

    fn kappa(&self) -> f64 {
        let q = self.ratio_q();
        self.wheel_pitch_radius()
            * (q * PI / (2.0 * f64::from(self.starts)) - self.pressure_angle).sin()
    }

    fn toroidal_radius(&self, throat_radius: f64, z: f64) -> Option<f64> {
        let a = self.center - throat_radius;
        let inside = a * a - z * z;
        (inside > 0.0).then(|| self.center - inside.sqrt())
    }

    pub(super) fn root_at(&self, z: f64) -> Option<f64> {
        self.toroidal_radius(self.root_radius, z)
    }

    pub(super) fn tip_at(&self, z: f64) -> Option<f64> {
        self.toroidal_radius(self.tip_radius, z)
    }

    fn pitch_at(&self, z: f64) -> Option<f64> {
        self.toroidal_radius(self.pitch_radius, z)
    }

    fn flank_angle(&self, d: f64) -> Option<f64> {
        let kappa = self.kappa();
        if d <= kappa.abs() {
            return None;
        }
        Some(self.pressure_angle + (kappa / d).asin())
    }

    fn rotation(&self, z: f64) -> Option<f64> {
        let pitch = self.pitch_at(z)?;
        Some((z / (self.center - pitch)).atan() / self.ratio_q())
    }

    fn bad_worm(&self) -> Invalid {
        invalid(
            "worm_length_mm",
            tr(
                "Глобоидная горловина не покрывает выбранную длину или линия зуба сворачивается. Уменьшите длину либо измените межосевое и профиль.",
                "The globoid throat does not cover the selected length or the tooth trace collapses. Reduce the length or change the center distance and profile.",
            ),
        )
    }

    pub(super) fn validate(&self) -> Result<(), Invalid> {
        if !(self.root_radius < self.pitch_radius && self.pitch_radius < self.tip_radius) {
            return Err(invalid(
                "worm_reference_diameter_mm",
                tr(
                    "Для глобоидного червяка нужны впадина ниже делительного радиуса и вершина выше него.",
                    "A globoid worm needs a root below and a tip above the pitch radius.",
                ),
            ));
        }
        let half = self.length / 2.0;
        for radius in [self.root_radius, self.pitch_radius, self.tip_radius] {
            if half >= self.center - radius || self.toroidal_radius(radius, half).is_none() {
                return Err(self.bad_worm());
            }
        }
        let tooth_half_pitch = PI / f64::from(self.starts);
        for &z in &[0.0, -half, half] {
            for r in [
                self.root_at(z).ok_or_else(|| self.bad_worm())?,
                self.pitch_at(z).ok_or_else(|| self.bad_worm())?,
                self.tip_at(z).ok_or_else(|| self.bad_worm())?,
            ] {
                let d = (self.center - r).hypot(z);
                let angle = self.flank_angle(d).ok_or_else(|| self.bad_worm())? / self.ratio_q();
                if !(angle.is_finite() && angle > 0.0 && angle < tooth_half_pitch) {
                    return Err(self.bad_worm());
                }
            }
        }
        Ok(())
    }

    /// Full transverse worm outlines.  Equal parameter order is deliberate: the
    /// host loft indexes corresponding vertices instead of guessing tooth phase.
    pub(super) fn worm_sections(&self) -> Result<Vec<WormSection>, Invalid> {
        self.validate()?;
        let half = self.length / 2.0;
        let rotation = |z| self.rotation(z).ok_or_else(|| self.bad_worm());
        // Pitch rotation is only the station-spacing reference.  The fastest
        // flank is near the tip because its hourglass radius is larger and the
        // instantaneous lambda denominator center-r is smaller.
        let q = self.ratio_q();
        let tip_orbit = self.center - self.tip_radius;
        let tip_angle = (half / tip_orbit).asin();
        let max_step = 15.0_f64.to_radians();
        let mut intervals = ((2.0 * tip_angle / (q * max_step)).ceil() as usize).max(8);
        if intervals > 160 { return Err(self.bad_worm()); }
        // An even interval count puts a station exactly at the throat z=0.
        intervals += intervals % 2;
        let thread_pitch = TAU / f64::from(self.starts);
        let mut sections = Vec::new();
        for station in 0..=intervals {
            // Equal roll at the outermost filament also bounds the step
            // everywhere below it, including the two tool exit edges.
            let z = tip_orbit * (tip_angle * (2.0 * station as f64 / intervals as f64 - 1.0)).sin();
            let root = self.root_at(z).ok_or_else(|| self.bad_worm())?;
            let tip = self.tip_at(z).ok_or_else(|| self.bad_worm())?;
            let turn = rotation(z)?;
            let mut outline = Vec::new();
            for start in 0..self.starts {
                let half_angle = |r: f64| -> Result<f64, Invalid> {
                    let d = (self.center - r).hypot(z);
                    Ok(self.flank_angle(d).ok_or_else(|| self.bad_worm())? / q)
                };
                let root_half = half_angle(root)?;
                let tip_half = half_angle(tip)?;
                if !(0.0 < tip_half && tip_half < root_half && root_half < thread_pitch / 2.0) {
                    return Err(self.bad_worm());
                }
                let mut point = |r: f64, offset: f64| {
                    // lambda depends on the instantaneous radius.  Using the
                    // pitch-radius rotation here twists root and tip flanks by
                    // physically different angles, so it must stay inside the
                    // point closure rather than being hoisted as one station mid.
                    let phase = FRAC_PI_2
                        + z.atan2(self.center - r) / q
                        + f64::from(start) * thread_pitch
                        + offset;
                    let (s, c) = phase.sin_cos();
                    outline.push([r * c, r * s]);
                };
                for j in 0..=8 {
                    let r = root + (tip - root) * f64::from(j) / 8.0;
                    point(r, -half_angle(r)?);
                }
                for j in 1..8 {
                    point(tip, tip_half * (2.0 * f64::from(j) / 8.0 - 1.0));
                }
                for j in (0..=8).rev() {
                    let r = root + (tip - root) * f64::from(j) / 8.0;
                    point(r, half_angle(r)?);
                }
                for j in 1..16 {
                    point(
                        root,
                        root_half + (thread_pitch - 2.0 * root_half) * f64::from(j) / 16.0,
                    );
                }
            }
            sections.push(WormSection {
                z,
                outline,
                root_radius: root,
                tip_radius: tip,
                rotation: turn,
            });
        }
        for pair in sections.windows(2) {
            if (pair[1].rotation - pair[0].rotation).abs() > 15.0_f64.to_radians() {
                return Err(self.bad_worm());
            }
        }
        Ok(sections)
    }

    fn groove_bounds(
        &self,
        x: f64,
        rho: f64,
        relief: f64,
        allowance_angle: f64,
    ) -> Option<(f64, f64, f64)> {
        let q = self.ratio_q();
        let pitch = TAU / f64::from(self.teeth);
        let mut low = f64::INFINITY;
        let mut union_end = f64::NEG_INFINITY;
        let mut count = 0usize;
        let mut max_contact_axial = 0.0_f64;
        // psi=0 is the working direction from the wheel centre toward -Y.
        // The axial-length predicate below is part of the sweep, not a
        // post hoc trim of a cylindrical substitute.
        let psi_max = (self.length / (2.0 * rho)).min(1.0).asin();
        for k in 0..=40 {
            let psi = -psi_max + 2.0 * psi_max * f64::from(k) / 40.0;
            let (psi_sin, psi_cos) = psi.sin_cos();
            let y = self.center - rho * psi_cos;
            let z = -rho * psi_sin;
            if z.abs() > self.length / 2.0 {
                continue;
            }
            let r = x.hypot(y);
            let root_z = self.root_at(z)?;
            let tip_z = self.tip_at(z)?;
            // Include the deliberate root/tip relief domain of the virtual hob.
            if r < root_z - relief || r > tip_z + relief {
                continue;
            }
            let d = (self.center - r).hypot(z);
            let flank = self.flank_angle(d)?;
            let lambda = z.atan2(self.center - r);
            let phi = psi - q * (y.atan2(x) - FRAC_PI_2) + lambda;
            if phi.is_finite() {
                let start = phi - flank - allowance_angle;
                let end = phi + flank + allowance_angle;
                // Samples arrive in monotonic psi order. A separated union is a
                // disconnected branch, not evidence to sort back into validity.
                if count != 0 && (start > union_end + 1e-10 || end < low - 1e-10) {
                    return None;
                }
                low = low.min(start);
                union_end = union_end.max(end);
                count += 1;
                max_contact_axial = max_contact_axial.max(z.abs());
            }
        }
        if count < 8 {
            return None;
        }
        let lo = low;
        let hi = union_end;
        (lo.is_finite() && hi.is_finite() && lo < hi && hi - lo < pitch - 1e-5).then_some((
            lo,
            hi,
            max_contact_axial,
        ))
    }

    fn bad_wheel(&self) -> Invalid {
        invalid(
            "wheel_face_width_mm",
            tr(
                "Глобоидная численная огибающая пуста, складчата или перекрывает соседнюю впадину. Уменьшите ширину венца либо измените длину и геометрию червяка.",
                "The globoid numeric envelope is empty, folded, or overlaps the adjacent slot. Reduce the rim width or change the worm length and geometry.",
            ),
        )
    }

    /// Sample the wheel groove bounds at axial stations.  Returned outlines use
    /// the same ordering as cylindrical worm wheel sections, so the existing
    /// blank/loft workflow remains common while no ZA fallback is involved.
    pub(super) fn wheel_sections(
        &self,
        face_width: f64,
        wheel_root: f64,
        outer_radius: f64,
    ) -> Result<Vec<WheelSection>, Invalid> {
        self.validate()?;
        if self.teeth > 72 {
            return Err(invalid(
                "wheel_teeth",
                tr(
                    "3D-построение червячного колеса ограничено 72 зубьями.",
                    "The 3D worm-wheel build is limited to 72 teeth.",
                ),
            ));
        }
        let m = self.module();
        let throat = self.pitch_radius - m;
        if wheel_root <= 0.0 || face_width >= 2.0 * throat {
            return Err(self.bad_wheel());
        }
        let mut stations = vec![-0.5, -0.25, 0.0, 0.25, 0.5];
        let depth = self.center - outer_radius;
        if depth < throat {
            let kink = (throat * throat - depth * depth).sqrt() / face_width;
            if (0.05..0.45).contains(&kink) {
                if (kink - 0.25).abs() < 0.05 {
                    stations[1] = -kink;
                    stations[3] = kink;
                } else {
                    stations.extend([-kink, kink]);
                    stations.sort_by(f64::total_cmp);
                }
            }
        }
        let pitch = TAU / f64::from(self.teeth);
        let allowance_angle = 0.08 * m / self.wheel_pitch_radius();
        let relief = 0.08 * m;
        let wheel_pitch = self.center - self.pitch_radius;
        let mut sections = Vec::new();
        for fraction in stations {
            let x = fraction * face_width;
            let tip = (self.center - (throat * throat - x * x).sqrt()).min(outer_radius);
            if !(wheel_pitch < tip) {
                return Err(self.bad_wheel());
            }
            // Find the first radial station at this axial section where the real
            // hourglass hob domain produces a continuous branch.  At side faces x≠0
            // this is deeper than the throat value; using one cylindrical root
            // radius for every section would be exactly the forbidden scaled-ZA shortcut.
            // A usable branch must reach the tip station because the outline is
            // evaluated there below. On the physical branch validity is monotone
            // in wheel radius; bisect that transition instead of rescanning the
            // whole sweep at sixty-five radii. Folded nonmonotone cases are still
            // rejected by the subsequent per-radius branch checks.
            if self
                .groove_bounds(x, tip, relief, allowance_angle)
                .is_none()
            {
                return Err(self.bad_wheel());
            }
            let (mut lo_radius, mut hi_radius) = (wheel_root, tip);
            for _ in 0..10 {
                let mid = (lo_radius + hi_radius) / 2.0;
                if self
                    .groove_bounds(x, mid, relief, allowance_angle)
                    .is_some()
                {
                    hi_radius = mid;
                } else {
                    lo_radius = mid;
                }
            }
            let active_root = hi_radius;
            if !(wheel_root < active_root && active_root < wheel_pitch) {
                return Err(self.bad_wheel());
            }
            let mut low = Vec::new();
            let mut high = Vec::new();
            let mut max_contact_axial = 0.0_f64;
            for j in 0..=8 {
                let rho = active_root + (tip - active_root) * f64::from(j) / 8.0;
                let Some((lo, hi, zmax)) = self.groove_bounds(x, rho, relief, allowance_angle)
                else {
                    return Err(self.bad_wheel());
                };
                max_contact_axial = max_contact_axial.max(zmax);
                low.push(lo);
                high.push(hi);
            }
            // The envelope branch must open monotonically toward the tip rather
            // than fold back across itself; adjacent teeth may never overlap.
            if low.windows(2).any(|w| w[1] > w[0] + 1e-9)
                || high.windows(2).any(|w| w[1] < w[0] - 1e-9)
                || low
                    .iter()
                    .zip(&high)
                    .any(|(&lo, &hi)| hi - lo >= pitch - 1e-5)
            {
                return Err(self.bad_wheel());
            }
            let mut outline = Vec::new();
            for tooth in 0..self.teeth {
                let mid = f64::from(tooth) * pitch;
                let mut point = |radius: f64, angle: f64| {
                    let (s, c) = (mid + angle).sin_cos();
                    outline.push([radius * c, radius * s]);
                };
                let radius = |j| active_root + (tip - active_root) * j as f64 / 8.0;
                for (j, &angle) in low.iter().enumerate().rev() {
                    point(radius(j), angle);
                }
                point(wheel_root, low[0]);
                point(wheel_root, (low[0] + high[0]) / 2.0);
                point(wheel_root, high[0]);
                for (j, &angle) in high.iter().enumerate() {
                    point(radius(j), angle);
                }
                point(tip, (high[8] + pitch + low[8]) / 2.0);
            }
            sections.push(WheelSection {
                axial: x,
                outline,
                active_root_radius: active_root,
                tip_radius: tip,
                max_contact_axial,
            });
        }
        Ok(sections)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Globoid {
        Globoid {
            starts: 2,
            teeth: 30,
            axial_pitch: 3.0 * PI,
            center: 67.0,
            pitch_radius: 22.0,
            root_radius: 18.4,
            tip_radius: 25.0,
            pressure_angle: 20.0_f64.to_radians(),
            length: 25.0,
        }
    }

    #[test]
    fn worm_throat_ends_and_rotation_are_finite_and_bounded() {
        let g = fixture();
        let sections = g.worm_sections().unwrap();
        assert!(sections.len() >= 9);
        let mid = &sections[sections.len() / 2];
        assert!(mid.z.abs() < 1e-9);
        assert!((mid.root_radius - 18.4).abs() < 1e-12);
        assert!((mid.tip_radius - 25.0).abs() < 1e-12);
        assert!(mid.rotation.abs() < 1e-12);
        for end in [&sections[0], sections.last().unwrap()] {
            assert!(end.root_radius > mid.root_radius && end.tip_radius > mid.tip_radius);
            assert!(end.outline.iter().all(|p| p.iter().all(|v| v.is_finite())));
        }
        for pair in sections.windows(2) {
            assert!((pair[1].rotation - pair[0].rotation).abs() <= 15.0_f64.to_radians() + 1e-12);
            assert_eq!(pair[0].outline.len(), pair[1].outline.len());
        }
    }

    #[test]
    fn worm_end_offpitch_flanks_match_instantaneous_lambda() {
        let g = fixture();
        let sections = g.worm_sections().unwrap();
        for end in [sections.first().unwrap(), sections.last().unwrap()] {
            assert!(end.z.abs() > 1.0);
            let q = g.ratio_q();
            for (index, sign) in [(4usize, -1.0), (20usize, 1.0)] {
                let [x, y] = end.outline[index];
                let r = x.hypot(y);
                assert!(
                    (r - (end.root_radius + (end.tip_radius - end.root_radius) * 0.5)).abs() < 1e-9
                );
                let d = (g.center - r).hypot(end.z);
                let flank = g.flank_angle(d).unwrap() / q;
                let centre = FRAC_PI_2 + end.z.atan2(g.center - r) / q;
                let actual = y.atan2(x);
                let delta = (actual - centre).sin().atan2((actual - centre).cos());
                assert!(
                    (delta - sign * flank).abs() < 1e-10,
                    "index {index}: actual {delta}, expected {}",
                    sign * flank
                );
            }
        }
    }

    #[test]
    fn wheel_envelope_is_symmetric_at_the_central_section() {
        let g = fixture();
        let sections = g.wheel_sections(8.0, 41.4, 48.425824379).unwrap();
        assert!(sections.len() >= 5);
        let central = sections
            .iter()
            .min_by(|a, b| a.axial.abs().total_cmp(&b.axial.abs()))
            .unwrap();
        assert!(central.axial.abs() < 1e-9);
        // First groove bounds of the first tooth are symmetric in the central plane.
        let n = central.outline.len() / 30;
        let first = central.outline[0];
        let mirror = central.outline[20.min(n - 1)];
        assert!((first[0] - mirror[0]).abs() < 2e-3);
        assert!((first[1] + mirror[1]).abs() < 2e-3);
        assert!(
            sections
                .iter()
                .all(|s| s.outline.iter().flatten().all(|v| v.is_finite()))
        );
    }

    #[test]
    fn excessive_default_length_is_rejected_before_a_toroidal_sqrt() {
        let err = Globoid {
            length: 90.0,
            ..fixture()
        }
        .worm_sections()
        .unwrap_err();
        assert_eq!(err.field, "worm_length_mm");
    }
}
