//! Contact and trimmed wheel sections for a right-hand cylindrical ZA worm at 90 degrees.
use crate::spur::{Invalid, invalid, tr, trf};
use crate::worm_profile::{Kind as ProfileKind, Profile};
use std::f64::consts::{FRAC_PI_2, TAU};
use std::sync::Arc;

#[derive(Clone)]
pub(super) struct Cutter {
    pub pitch_radius: f64,
    pub axial_pitch: f64,
    pub lead_per_radian: f64,
    pub center: f64,
    pub wheel_per_worm: f64,
    pub axial_pressure_angle_deg: f64,
    pub hob_half_width_extra: f64,
    pub profile: Arc<Profile>,
}

#[derive(Debug)]
pub(super) struct Contact {
    pub wheel_point: [f64; 3],
    pub worm_roll_rad: f64,
}

pub(super) struct WheelSection {
    pub axial: f64,
    pub outline: Vec<[f64; 2]>,
    pub active_root_radius: f64,
    pub tip_radius: f64,
    pub max_contact_axial: f64,
}

impl Cutter {
    fn base_half_width(&self, radius: f64) -> Option<f64> {
        if self.profile.kind() == ProfileKind::Za {
            Some(
                self.axial_pitch / 4.0
                    - (radius - self.pitch_radius)
                        * self.axial_pressure_angle_deg.to_radians().tan(),
            )
        } else {
            self.profile.width(radius)
        }
    }

    fn half_width(&self, radius: f64) -> Option<f64> {
        Some(self.base_half_width(radius)? + self.hob_half_width_extra)
    }

    /// Positive flank slope `-H'(r)` at this radius.
    fn flank_slope(&self, radius: f64) -> Option<f64> {
        if self.profile.kind() == ProfileKind::Za {
            Some(self.axial_pressure_angle_deg.to_radians().tan())
        } else {
            self.profile.slope(radius)
        }
    }

    pub(super) fn transverse_outline(
        &self,
        starts: u32,
        root: f64,
        tip: f64,
    ) -> Option<Vec<[f64; 2]>> {
        let pitch = TAU / f64::from(starts);
        let root_half = self.half_width(root)? / self.lead_per_radian;
        let tip_half = self.half_width(tip)? / self.lead_per_radian;
        if !(0.0 < tip_half && tip_half < root_half && root_half < pitch / 2.0) {
            return None;
        }
        let mut outline = Vec::new();
        for start in 0..starts {
            let mid = FRAC_PI_2 + f64::from(start) * pitch;
            let mut push = |radius: f64, offset: f64| {
                let (s, c) = (mid + offset).sin_cos();
                outline.push([radius * c, radius * s]);
            };
            for j in 0..=8 {
                let r = root + (tip - root) * f64::from(j) / 8.0;
                push(r, -self.half_width(r)? / self.lead_per_radian);
            }
            for j in 1..8 {
                push(tip, tip_half * (2.0 * f64::from(j) / 8.0 - 1.0));
            }
            for j in (0..=8).rev() {
                let r = root + (tip - root) * f64::from(j) / 8.0;
                push(r, self.half_width(r)? / self.lead_per_radian);
            }
            for j in 1..16 {
                push(
                    root,
                    root_half + (pitch - 2.0 * root_half) * f64::from(j) / 16.0,
                );
            }
        }
        Some(outline)
    }

    // Worm axis +Z; wheel axis +X at (0,a,0). The right-hand worm drives
    // +X at +starts/z2 in this frame, not at the cylindrical spur sign.
    pub(super) fn contact(&self, radius: f64, azimuth: f64, side: f64) -> Option<Contact> {
        let slope = self.flank_slope(radius)?;
        let (s, c) = azimuth.sin_cos();
        let x = radius * c;
        let y = radius * s - self.center;
        let h = self.lead_per_radian;
        let q = self.wheel_per_worm;
        let normal_y = -h * c + side * slope * radius * s;
        if normal_y.abs() <= 1e-10 * radius {
            return None;
        }
        // n · (v_worm - v_wheel) = -r*h + q*(n_y*z - r*y).
        let z = radius * (h / q + y) / normal_y;
        let tooth_half_width = self.half_width(radius)?;
        let roll = azimuth - FRAC_PI_2 + (side * tooth_half_width - z) / h;
        let (s, c) = (q * roll).sin_cos();
        Some(Contact {
            wheel_point: [x, c * y + s * z, -s * y + c * z],
            worm_roll_rad: roll,
        })
    }

    pub(super) fn wheel_sections(
        &self,
        teeth: u32,
        face_width: f64,
        worm_length: f64,
        worm_root: f64,
        wheel_root: f64,
        outer_radius: f64,
    ) -> Result<Vec<WheelSection>, Invalid> {
        self.section_geometry(
            teeth,
            face_width,
            worm_length,
            worm_root,
            wheel_root,
            outer_radius,
            true,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn section_geometry(
        &self,
        teeth: u32,
        face_width: f64,
        worm_length: f64,
        worm_root: f64,
        wheel_root: f64,
        outer_radius: f64,
        outlines: bool,
    ) -> Result<Vec<WheelSection>, Invalid> {
        let m = self.axial_pitch / std::f64::consts::PI;
        let wheel_pitch = self.center - self.pitch_radius;
        let root = wheel_root;
        let throat = self.pitch_radius - m;
        if teeth > 72 {
            return Err(invalid(
                "wheel_teeth",
                tr(
                    "3D-построение червячного колеса ограничено 72 зубьями.",
                    "The 3D worm-wheel build is limited to 72 teeth.",
                ),
            ));
        }
        if root <= 0.0 || face_width >= 2.0 * throat {
            return Err(invalid(
                "wheel_face_width_mm",
                tr(
                    "Для этой 3D-модели нужны положительный радиус основания и ширина меньше диаметра горловины.",
                    "This 3D model needs a positive base radius and a width smaller than the throat diameter.",
                ),
            ));
        }
        let hob_min = worm_root;
        let hob_max = self.center - wheel_root;
        let pitch = TAU / f64::from(teeth);
        let bad_section = || {
            invalid(
                "wheel_face_width_mm",
                tr(
                    "Нет гладкой рабочей ветви на всей ширине венца. Уменьшите ширину либо измените геометрию червяка.",
                    "No smooth working branch over the whole rim width. Reduce the width or change the worm geometry.",
                ),
            )
        };
        // The throat torus is trimmed by the outer blank cylinder. Put a section on the trim
        // circle so the loft does not round over the kink of the tip surface.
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
        let stations = stations.into_iter().map(|f| f * face_width);
        let mut sections = Vec::new();
        let h = self.lead_per_radian;
        for axial in stations {
            let tip = (self.center - (throat * throat - axial * axial).sqrt()).min(outer_radius);
            // Rotation about the wheel axis preserves y*y+z*z. For monotonicity
            // and bisection there is no need to solve the roll or rotate a point.
            let rho_squared = |r: f64, side: f64| {
                if axial.abs() >= r {
                    return Err(bad_section());
                }
                let along = ((r - axial) * (r + axial)).sqrt();
                let y = along - self.center;
                let slope = self.flank_slope(r).ok_or_else(bad_section)?;
                let normal_y = side * slope * along - h * axial / r;
                if normal_y.abs() <= 1e-10 * r {
                    return Err(bad_section());
                }
                let z = r * (h / self.wheel_per_worm + y) / normal_y;
                Ok(y * y + z * z)
            };
            let at = |r: f64, side: f64| {
                if axial.abs() >= r {
                    return Err(bad_section());
                }
                let azimuth = (axial / r).acos();
                let p = self.contact(r, azimuth, side).ok_or_else(bad_section)?;
                let [_, y, z] = p.wheel_point;
                let h = self.lead_per_radian;
                let worm_z = h * (azimuth - FRAC_PI_2 - p.worm_roll_rad)
                    + side * self.half_width(r).ok_or_else(bad_section)?;
                Ok::<_, Invalid>((y.hypot(z), (-z).atan2(-y), worm_z.abs()))
            };
            // Reject a folded/singular branch rather than letting bisection select another flank.
            for side in [1.0, -1.0] {
                let mut prev = f64::INFINITY;
                for j in 0..=64 {
                    let radius =
                        rho_squared(hob_min + (hob_max - hob_min) * f64::from(j) / 64.0, side)?;
                    if radius >= prev {
                        return Err(if self.profile.kind() == crate::worm_profile::Kind::Zc {
                            invalid(
                                "tool_arc_radius_mm",
                                tr(
                                    "Огибающая ZC имеет складку в рабочем интервале колеса. Увеличьте радиус кривизны дуги (ориентир — 100 мм и более) либо измените угол/подъём; уменьшение ширины венца не исправляет этот профиль.",
                                    "The ZC envelope folds inside the wheel working interval. Increase the arc curvature radius (guideline — 100 mm or more) or change the angle/lead; reducing the rim width does not fix this profile.",
                                ),
                            )
                        } else {
                            bad_section()
                        });
                    }
                    prev = radius;
                }
                if rho_squared(hob_min, side)? < tip * tip {
                    return Err(bad_section());
                }
            }
            // The working flanks stop before the hob corner. The remaining root is relieved,
            // not a claimed envelope of the rounded tip of a production hob.
            let active_root = at(hob_max, 1.0)?.0.max(at(hob_max, -1.0)?.0) + 0.08 * m;
            if !(root < active_root && active_root < wheel_pitch && wheel_pitch < tip) {
                return Err(bad_section());
            }
            let mut max_contact_axial: f64 = 0.0;
            let mut flank = |side| -> Result<Vec<f64>, Invalid> {
                let mut angles = Vec::new();
                for j in 0..=8 {
                    let rho = active_root + (tip - active_root) * f64::from(j) / 8.0;
                    let (mut lo, mut hi) = (hob_min, hob_max);
                    for _ in 0..44 {
                        let mid = (lo + hi) / 2.0;
                        if rho_squared(mid, side)? > rho * rho {
                            lo = mid;
                        } else {
                            hi = mid;
                        }
                    }
                    let (_, angle, z) = at((lo + hi) / 2.0, side)?;
                    max_contact_axial = max_contact_axial.max(z);
                    angles.push(angle);
                }
                Ok(angles)
            };
            let low = flank(1.0)?;
            let high = flank(-1.0)?;
            let gap_ok = |lo: f64, hi: f64| hi - lo > 1e-5 && hi - lo < pitch - 1e-5;
            // A constant-angle relief may not steal material from the active flank.
            if !low.iter().zip(&high).all(|(&lo, &hi)| gap_ok(lo, hi))
                || low.windows(2).any(|w| w[1] > w[0])
                || high.windows(2).any(|w| w[1] < w[0])
            {
                return Err(bad_section());
            }
            let mut outline = Vec::new();
            for i in 0..if outlines { teeth } else { 0 } {
                let mid = f64::from(i) * pitch;
                let mut point = |radius: f64, angle: f64| {
                    let (s, c) = (mid + angle).sin_cos();
                    outline.push([radius * c, radius * s]);
                };
                let radius = |j| active_root + (tip - active_root) * j as f64 / 8.0;
                for (j, &angle) in low.iter().enumerate().rev() {
                    point(radius(j), angle);
                }
                point(root, low[0]);
                point(root, (low[0] + high[0]) / 2.0);
                point(root, high[0]);
                for (j, &angle) in high.iter().enumerate() {
                    point(radius(j), angle);
                }
                point(tip, (high[8] + pitch + low[8]) / 2.0);
            }
            sections.push(WheelSection {
                axial,
                outline,
                active_root_radius: active_root,
                tip_radius: tip,
                max_contact_axial,
            });
        }
        let reach = sections
            .iter()
            .map(|s| s.max_contact_axial)
            .fold(0.0, f64::max);
        if reach > worm_length / 2.0 - 0.05 * m {
            return Err(invalid(
                "worm_length_mm",
                trf!(
                    "Контакт занимает ±{reach:.2} мм по оси червяка: нужна длина нарезки не менее {:.1} мм. Увеличьте длину или уменьшите ширину венца.",
                    "Contact spans ±{reach:.2} mm along the worm axis: a cutting length of at least {:.1} mm is needed. Increase the length or reduce the rim width.",
                    (2.0 * (reach + 0.05 * m) * 10.0).ceil() / 10.0
                ),
            ));
        }
        Ok(sections)
    }

    /// Conservative width at 0.1 mm resolution, using the section checks but
    /// ignoring worm length. Returns 0 if the envelope has no usable narrow band.
    pub(super) fn max_face_width(
        &self,
        teeth: u32,
        worm_root: f64,
        wheel_root: f64,
        outer_radius: f64,
    ) -> f64 {
        let throat = self.pitch_radius - self.axial_pitch / std::f64::consts::PI;
        let ok = |b: f64| {
            self.section_geometry(
                teeth,
                b,
                f64::INFINITY,
                worm_root,
                wheel_root,
                outer_radius,
                false,
            )
            .is_ok()
        };
        let (mut lo, mut hi) = (0.1, 2.0 * throat);
        if !ok(lo) {
            return 0.0;
        }
        while hi - lo > 0.01 {
            let mid = (lo + hi) / 2.0;
            if ok(mid) {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        (lo * 10.0).floor() / 10.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::{PI, TAU};

    fn fixture() -> Cutter {
        Cutter {
            pitch_radius: 22.0,
            axial_pitch: 3.0 * PI,
            lead_per_radian: 3.0,
            center: 67.0,
            wheel_per_worm: 1.0 / 15.0,
            axial_pressure_angle_deg: 20.0,
            hob_half_width_extra: 0.0,
            profile: Profile::new(
                ProfileKind::Za,
                3.0 * PI,
                3.0,
                22.0,
                20.0,
                18.0,
                26.0,
                80.0,
                20.0,
            )
            .unwrap(),
        }
    }

    #[test]
    fn sections_have_a_throat_and_mirrored_flanks_at_opposite_faces() {
        let c = Cutter {
            hob_half_width_extra: 0.08 * 3.0,
            ..fixture()
        };
        let s = c
            .wheel_sections(30, 8.0, 25.0, 18.25, 41.25, 50.25)
            .unwrap();
        assert!((s[2].tip_radius - 48.0).abs() < 1e-12);
        assert!(s[0].tip_radius > s[2].tip_radius);
        assert!((s[0].active_root_radius - s[4].active_root_radius).abs() < 1e-10);
        assert!(s[0].max_contact_axial < 12.5);
        // First left flank tip at -b/2 mirrors the first right flank tip at +b/2.
        assert!((s[0].outline[0][0] - s[4].outline[20][0]).abs() < 1e-10);
        assert!((s[0].outline[0][1] + s[4].outline[20][1]).abs() < 1e-10);
        assert!(c.wheel_sections(30, 8.0, 5.0, 18.25, 41.25, 50.25).is_err());
    }

    #[test]
    fn both_flanks_cross_the_pitch_point_with_the_expected_roll() {
        let c = fixture();
        for side in [-1.0, 1.0] {
            let p = c.contact(22.0, FRAC_PI_2, side).unwrap();
            assert!((p.worm_roll_rad - side * PI / 4.0).abs() < 1e-12);
            let [x, y, z] = p.wheel_point;
            assert!(x.abs() < 1e-12);
            assert!((y.hypot(z) - 45.0).abs() < 1e-12);
            assert!(((-z / y).atan() - side * PI / 60.0).abs() < 1e-12);
        }
    }

    #[test]
    fn off_pitch_contact_matches_cutter_motion_with_zero_normal_velocity() {
        let c = fixture();
        let (radius, azimuth, side) = (24.1, FRAC_PI_2 + 0.07, -1.0);
        let hit = c.contact(radius, azimuth, side).unwrap();
        let cutter_angle = azimuth - hit.worm_roll_rad;
        let map = |r: f64, angle: f64, roll: f64| {
            let (s, cos) = (angle + roll).sin_cos();
            let y = r * s - 67.0;
            let z = 3.0 * (angle - FRAC_PI_2)
                + side * (3.0 * TAU / 8.0 - (r - 22.0) * 20.0_f64.to_radians().tan());
            let (s, c) = (roll / 15.0).sin_cos();
            [r * cos, c * y + s * z, -s * y + c * z]
        };
        let roll = hit.worm_roll_rad;
        let p = map(radius, cutter_angle, roll);
        assert!(
            p.iter()
                .zip(hit.wheel_point)
                .all(|(x, y)| (x - y).abs() < 1e-11)
        );
        let diff =
            |a: [f64; 3], b: [f64; 3]| std::array::from_fn::<_, 3, _>(|i| (a[i] - b[i]) / 2e-5);
        let e = 1e-5;
        let u = diff(
            map(radius + e, cutter_angle, roll),
            map(radius - e, cutter_angle, roll),
        );
        let v = diff(
            map(radius, cutter_angle + e, roll),
            map(radius, cutter_angle - e, roll),
        );
        let w = diff(
            map(radius, cutter_angle, roll + e),
            map(radius, cutter_angle, roll - e),
        );
        let n = [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ];
        assert!(n.iter().zip(w).map(|(x, y)| x * y).sum::<f64>().abs() < 1e-6);
    }
}
