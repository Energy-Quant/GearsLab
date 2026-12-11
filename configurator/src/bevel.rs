//! Reference cones and nominal loads for an external straight bevel pair.
use crate::spur::{Invalid, invalid, tr, trf};
use std::f64::consts::{PI, TAU};

#[path = "bevel_backing.rs"]
pub(crate) mod backing;
#[path = "bevel_stock.rs"]
pub(crate) mod stock;
#[path = "octoid.rs"]
mod octoid;

#[derive(Clone, Copy)]
pub(super) struct Input {
    pub teeth: [u32; 2],
    pub outer_module: f64,
    pub shaft_angle_deg: f64,
    pub face_width: f64,
    pub pressure_angle_deg: f64,
    pub torque_nm: Option<f64>,
}

#[derive(Debug)]
pub(super) struct Reference {
    pub ratio: f64,
    pub pitch_angle_deg: [f64; 2],
    pub outer_distance: f64,
    pub outer_diameter: [f64; 2],
    pub mean_diameter: [f64; 2],
    pub inner_diameter: [f64; 2],
    pub load: Option<NominalLoad>,
}

#[derive(Debug)]
pub(super) struct NominalLoad {
    pub tangential_n: f64,
    pub radial_abs_n: [f64; 2],
    pub axial_abs_n: [f64; 2],
    pub normal_n: f64,
}

pub(super) fn solve(spec: Input) -> Result<Reference, Invalid> {
    let [z1, z2] = spec.teeth;
    if !(12..=100).contains(&z1) {
        return Err(invalid("pinion_teeth", tr("Допустимо 12–100 зубьев.", "Allowed: 12–100 teeth.")));
    }
    if !(z1..=100).contains(&z2) {
        return Err(invalid("wheel_teeth", tr("Не меньше z₁ и не больше 100.", "Not less than z₁ and not more than 100.")));
    }
    if !(1.0..=10.0).contains(&spec.outer_module) {
        return Err(invalid("outer_module_mm", tr("Допустимо 1–10 мм.", "Allowed: 1–10 mm.")));
    }
    if !(15.0..=150.0).contains(&spec.shaft_angle_deg) {
        return Err(invalid("shaft_angle_deg", tr("Допустимо 15–150°.", "Allowed: 15–150°.")));
    }
    if !(14.5..=30.0).contains(&spec.pressure_angle_deg) {
        return Err(invalid("pressure_angle_deg", tr("Допустимо 14,5–30°.", "Allowed: 14.5–30°.")));
    }
    if spec
        .torque_nm
        .is_some_and(|v| !(0.01..=100_000.0).contains(&v))
    {
        return Err(invalid("torque_nm", tr("Допустимо 0,01–100 000 Н·м.", "Allowed: 0.01–100,000 N·m.")));
    }

    // KHK §4.4: both reference cones share their apex and outer cone distance.
    let ratio = f64::from(z2) / f64::from(z1);
    let sigma = spec.shaft_angle_deg.to_radians();
    let delta1 = sigma.sin().atan2(ratio + sigma.cos());
    let delta = [delta1, sigma - delta1];
    let pitch_angle_deg = delta.map(f64::to_degrees);
    if pitch_angle_deg
        .iter()
        .any(|&a| !(0.0 < a && a < 90.0 - 1e-10))
    {
        return Err(invalid(
            "shaft_angle_deg",
            tr(
                "Этот угол и отношение не дают двух острых внешних делительных конусов.",
                "This angle and ratio do not yield two acute external pitch cones.",
            ),
        ));
    }
    let outer_diameter = spec.teeth.map(|z| f64::from(z) * spec.outer_module);
    let outer_distance = outer_diameter[0] / (2.0 * delta[0].sin());
    if !(0.1..=outer_distance / 3.0).contains(&spec.face_width) {
        return Err(invalid(
            "face_width_mm",
            trf!(
                "Ширина должна быть не меньше 0,1 мм и не больше R/3 (R = {outer_distance:.3} мм).",
                "Width must be at least 0.1 mm and at most R/3 (R = {outer_distance:.3} mm)."
            ),
        ));
    }
    let inner_diameter = outer_diameter.map(|d| d * (1.0 - spec.face_width / outer_distance));
    let mean_diameter = outer_diameter.map(|d| d * (1.0 - 0.5 * spec.face_width / outer_distance));
    // KHK §8.3: idealized mid-face force; no friction or distribution across teeth.
    let load = spec.torque_nm.map(|torque| {
        let alpha = spec.pressure_angle_deg.to_radians();
        let tangential_n = 2000.0 * torque / mean_diameter[0];
        let separating = tangential_n * alpha.tan();
        NominalLoad {
            tangential_n,
            radial_abs_n: delta.map(|a| separating * a.cos()),
            axial_abs_n: delta.map(|a| separating * a.sin()),
            normal_n: tangential_n / alpha.cos(),
        }
    });
    Ok(Reference {
        ratio,
        pitch_angle_deg,
        outer_distance,
        outer_diameter,
        mean_diameter,
        inner_diameter,
        load,
    })
}

pub(super) struct Rim {
    pub outline: Vec<[f64; 2]>,
    pub outer_z: f64,
    pub inner_scale: f64,
}

pub(super) struct FaceBlank {
    distance: f64,
    delta: f64,
    module: f64,
    pub k: f64,
    pub ha: f64,
    pub hf: f64,
}

impl FaceBlank {
    pub fn new(distance: f64, delta: f64, width: f64, module: f64, ha: f64, hf: f64) -> Self {
        Self {
            distance,
            delta,
            module,
            k: 1. - width / distance,
            ha,
            hf,
        }
    }

    pub fn end(&self, k: f64, h: f64) -> [f64; 2] {
        let (s, c) = self.delta.sin_cos();
        [
            k * (self.distance * s + h * c),
            k * (self.distance * c - h * s),
        ]
    }

    pub fn meridian(&self) -> [[f64; 2]; 6] {
        // Extend the cutter beyond the flank at both ends. Flatten only below the root.
        let deep = (-self.hf - 0.05 * self.module)
            .max(-0.5 * (self.hf + self.distance * self.delta.tan()));
        let high =
            (self.ha + 0.25 * self.module).min(0.5 * (self.ha + self.distance / self.delta.tan()));
        let a = self.end(self.k, deep);
        let d = self.end(1., deep);
        [
            [0., a[1]],
            a,
            self.end(self.k, high),
            self.end(1., high),
            d,
            [0., d[1]],
        ]
    }
}

impl Rim {
    pub fn enclosing_cone_slope(&self) -> f64 {
        self.outline.iter().map(|[x, y]| x.hypot(*y)).fold(0., f64::max) / self.outer_z
    }

    fn sector(&self, teeth: u32) -> Vec<[f64; 2]> {
        let n = self.outline.len() / teeth as usize;
        let half = PI / f64::from(teeth);
        let error = |p: &[f64; 2]| (p[1].atan2(p[0]) - half).abs();
        let anchor = (0..n)
            .min_by(|&a, &b| error(&self.outline[a]).total_cmp(&error(&self.outline[b])))
            .unwrap();
        let start = self.outline.len() + anchor - n;
        let mut out = vec![[0., 0.]];
        out.extend((0..=n).map(|i| self.outline[(start + i) % self.outline.len()]));
        out
    }

    pub fn section_at(&self, teeth: u32, z: f64) -> Vec<[f64; 2]> {
        self.sector(teeth)
            .into_iter()
            .map(|p| p.map(|v| v * z / self.outer_z))
            .collect()
    }
}

pub(super) fn octoid_rims(
    spec: Input,
    reference: &Reference,
    addenda: [f64; 2],
    backlash: f64,
) -> Result<[Rim; 2], Invalid> {
    octoid::rims(spec, reference, addenda, backlash)
}

// Azimuth swept by a taut great-circle arc unwrapping from the base cone.
fn spherical_involute(base: f64, polar: f64) -> f64 {
    let length = (polar.cos() / base.cos()).clamp(-1.0, 1.0).acos();
    length / base.sin() - length.sin().atan2(base.sin() * length.cos())
}

pub(super) fn rim(
    teeth: u32,
    delta: f64,
    alpha: f64,
    distance: f64,
    width: f64,
    module: f64,
    backlash: f64,
) -> Result<Rim, Invalid> {
    const FLANK_SEGMENTS: u32 = 8;
    let base = (delta.sin() * alpha.cos()).asin();
    let tip = delta + (module / distance).atan();
    let root = delta - (1.25 * module / distance).atan();
    if root <= 0.0 || tip >= PI / 2.0 {
        return Err(invalid(
            "shaft_angle_deg",
            tr(
                "Угол конуса не оставляет места для вершины и впадины зуба.",
                "The cone angle leaves no room for the tooth tip and root.",
            ),
        ));
    }
    let tooth_pitch = TAU / f64::from(teeth);
    // Remove equal thickness from both gears at the outer reference circles.
    let half_pitch_thickness = tooth_pitch / 4.0 - backlash / (4.0 * distance * delta.sin());
    let inv_pitch = spherical_involute(base, delta);
    let half = |polar: f64| half_pitch_thickness + inv_pitch - spherical_involute(base, polar);
    let start = root.max(base);
    if half(tip) <= 0.0 || half(start) >= tooth_pitch / 2.0 {
        return Err(invalid(
            "backlash_mm",
            tr(
                "Зуб заострён или впадина сомкнулась: измените число зубьев, угол профиля или зазор.",
                "Tooth is pointed or the root is closed: change the tooth count, profile angle, or backlash.",
            ),
        ));
    }
    let outer_z = distance * delta.cos();
    let radius = |polar: f64| outer_z * polar.tan();
    let sample = |j: u32| start + (tip - start) * f64::from(j) / f64::from(FLANK_SEGMENTS);
    let mut outline = Vec::new();
    for tooth in 0..teeth {
        let mid = f64::from(tooth) * tooth_pitch;
        let mut point = |r: f64, offset: f64| {
            let (s, c) = (mid + offset).sin_cos();
            outline.push([r * c, r * s]);
        };
        if root < base {
            point(radius(root), -half(start));
        }
        for j in 0..=FLANK_SEGMENTS {
            let polar = sample(j);
            point(radius(polar), -half(polar));
        }
        point(radius(tip), 0.0);
        for j in (0..=FLANK_SEGMENTS).rev() {
            let polar = sample(j);
            point(radius(polar), half(polar));
        }
        if root < base {
            point(radius(root), half(start));
        }
        let h = half(start);
        for k in 1..=3 {
            point(
                radius(root),
                h + (tooth_pitch - 2.0 * h) * f64::from(k) / 4.0,
            );
        }
    }
    Ok(Rim {
        outline,
        outer_z,
        inner_scale: 1.0 - width / distance,
    })
}

pub(super) fn wheel_pose(shaft_angle_deg: f64, teeth: u32) -> crate::axes::Matrix {
    let (shaft_sin, shaft_cos) = shaft_angle_deg.to_radians().sin_cos();
    let (phase_sin, phase_cos) = (PI / f64::from(teeth)).sin_cos();
    [
        [
            -shaft_cos * phase_cos,
            shaft_cos * phase_sin,
            shaft_sin,
            0.0,
        ],
        [-phase_sin, -phase_cos, 0.0, 0.0],
        [
            shaft_sin * phase_cos,
            -shaft_sin * phase_sin,
            shaft_cos,
            0.0,
        ],
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn example() -> Input {
        Input {
            teeth: [20, 40],
            outer_module: 3.0,
            shaft_angle_deg: 90.0,
            face_width: 22.0,
            pressure_angle_deg: 20.0,
            torque_nm: None,
        }
    }

    #[test]
    fn matches_khk_table_4_16_reference_cones() {
        let r = solve(example()).unwrap();
        assert_eq!(r.outer_diameter, [60.0, 120.0]);
        assert_eq!(r.ratio, 2.0);
        assert!((r.pitch_angle_deg[0] - 26.56505).abs() < 5e-6);
        assert!((r.pitch_angle_deg[1] - 63.43495).abs() < 5e-6);
        assert!((r.outer_distance - 67.08204).abs() < 5e-6);
        assert!(r.load.is_none());
    }

    #[test]
    fn spherical_involute_matches_unwrapped_unit_sphere_coordinates() {
        let base = 0.4_f64;
        let roll = 0.8_f64;
        let t = roll * base.sin();
        let p_x = roll.cos() * base.sin() * t.cos() + roll.sin() * t.sin();
        let p_y = roll.sin() * base.sin() * t.cos() - roll.cos() * t.sin();
        let p_z = base.cos() * t.cos();
        assert!((spherical_involute(base, p_z.acos()) - p_y.atan2(p_x)).abs() < 1e-12);
    }

    #[test]
    fn rim_contains_tip_points_and_preserves_cone_apex() {
        let r = solve(example()).unwrap();
        let delta = r.pitch_angle_deg[0].to_radians();
        let outline = rim(
            20,
            delta,
            20.0_f64.to_radians(),
            r.outer_distance,
            22.0,
            3.0,
            0.15,
        )
        .unwrap();
        assert!((outline.outer_z - 60.0).abs() < 1e-10);
        assert!((outline.inner_scale * r.outer_distance - (r.outer_distance - 22.0)).abs() < 1e-10);
        assert!(outline.outline.iter().any(|p| {
            p[1].abs() < 1e-10
                && (p[0] - 60.0 * (delta + (3.0 / r.outer_distance).atan()).tan()).abs() < 1e-10
        }));
        let matrix = wheel_pose(90.0, 40);
        assert!((matrix[0][2] - 1.0).abs() < 1e-12);
        assert!(matrix[2][2].abs() < 1e-12);
        let midpoint = [
            matrix[1][0] * (PI / 40.0).cos() - matrix[1][1] * (PI / 40.0).sin(),
            matrix[2][0] * (PI / 40.0).cos() - matrix[2][1] * (PI / 40.0).sin(),
        ];
        assert!(midpoint[0].abs() < 1e-12 && (midpoint[1] - 1.0).abs() < 1e-12);
    }

    #[test]
    fn miter_load_projects_symmetrically_and_closes_the_force_triangle() {
        let r = solve(Input {
            teeth: [20, 20],
            face_width: 10.0,
            torque_nm: Some(20.0),
            ..example()
        })
        .unwrap();
        let f = r.load.unwrap();
        assert!((r.mean_diameter[0] - 52.928932188134524).abs() < 1e-12);
        assert!((r.inner_diameter[1] - 45.85786437626905).abs() < 1e-12);
        assert!((f.tangential_n - 755.7303415421462).abs() < 1e-9);
        for i in 0..2 {
            assert!((f.radial_abs_n[i] - f.axial_abs_n[i]).abs() < 1e-10);
            let resultant = f
                .tangential_n
                .hypot(f.radial_abs_n[i].hypot(f.axial_abs_n[i]));
            assert!((f.normal_n - resultant).abs() < 1e-10);
        }
    }

    #[test]
    fn rejects_impossible_external_cone_and_excessive_face_width() {
        assert_eq!(
            solve(Input {
                shaft_angle_deg: 120.0,
                ..example()
            })
            .unwrap_err()
            .field,
            "shaft_angle_deg"
        );
        assert_eq!(
            solve(Input {
                face_width: 23.0,
                ..example()
            })
            .unwrap_err()
            .field,
            "face_width_mm"
        );
    }
}
