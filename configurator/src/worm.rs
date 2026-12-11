//! Reference dimensions of a right-angle cylindrical worm pair in the axial module system.
use crate::spur::{Invalid, invalid, tr};
use std::f64::consts::PI;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum DepthSystem {
    Gost,
    Khk,
}

impl DepthSystem {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Gost => "gost",
            Self::Khk => "khk",
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Input {
    pub starts: u32,
    pub wheel_teeth: u32,
    pub axial_module: f64,
    pub worm_ref_diameter: f64,
    pub axial_pressure_angle_deg: f64,
    pub depth_system: DepthSystem,
}

#[derive(Debug)]
pub(super) struct Reference {
    pub ratio: f64,
    pub diameter_factor: f64,
    pub lead_angle_deg: f64,
    pub axial_pitch: f64,
    pub lead: f64,
    pub center: f64,
    pub reference_diameter: [f64; 2],
    pub root_diameter: [f64; 2],
    pub normal_module: f64,
    pub normal_pressure_angle_deg: f64,
    pub worm_tip_diameter: f64,
    pub wheel_throat_diameter: f64,
    pub wheel_throat_radius: f64,
}

pub(super) fn solve(spec: Input) -> Result<Reference, Invalid> {
    if spec.starts == 0 {
        return Err(invalid(
            "starts",
            tr(
                "Число заходов должно быть положительным.",
                "The number of starts must be positive.",
            ),
        ));
    }
    if !(12..=200).contains(&spec.wheel_teeth) {
        return Err(invalid("wheel_teeth", tr("Допустимо 12–200 зубьев.", "Allowed: 12–200 teeth.")));
    }
    let m = spec.axial_module;
    if !(1.0..=10.0).contains(&m) {
        return Err(invalid("axial_module_mm", tr("Допустимо 1–10 мм.", "Allowed: 1–10 mm.")));
    }
    let d1 = spec.worm_ref_diameter;
    if !(1.0..=500.0).contains(&d1) {
        return Err(invalid(
            "worm_reference_diameter_mm",
            tr(
                "Допустимый делительный диаметр червяка: 1–500 мм.",
                "Allowed worm reference diameter: 1–500 mm.",
            ),
        ));
    }
    if !(14.5..=25.0).contains(&spec.axial_pressure_angle_deg) {
        return Err(invalid(
            "axial_pressure_angle_deg",
            tr(
                "Допустимый осевой угол профиля: 14,5–25°.",
                "Allowed axial profile angle: 14.5–25°.",
            ),
        ));
    }

    // Zero wheel profile shift. The throat is not the wheel's tip OD.
    let z1 = f64::from(spec.starts);
    let z2 = f64::from(spec.wheel_teeth);
    let d2 = z2 * m;
    let q = d1 / m;
    let axial_pitch = PI * m;
    let gamma = (z1 / q).atan();
    let c1 = if gamma.to_degrees() >= 26.565 {
        0.2 * gamma.cos()
    } else {
        0.2
    };
    let (hf1, hf2) = match spec.depth_system {
        DepthSystem::Gost => ((1.0 + c1) * m, 1.2 * m),
        DepthSystem::Khk => (1.25 * m, 1.25 * m),
    };
    let root = [d1 - 2.0 * hf1, d2 - 2.0 * hf2];
    if root[0] <= 0.0 {
        return Err(invalid(
            "worm_reference_diameter_mm",
            tr(
                "Диаметр должен обеспечивать положительный диаметр впадин выбранной системы.",
                "The diameter must give a positive root diameter for the selected system.",
            ),
        ));
    }
    Ok(Reference {
        ratio: z2 / z1,
        diameter_factor: q,
        lead_angle_deg: gamma.to_degrees(),
        axial_pitch,
        lead: axial_pitch * z1,
        center: (d1 + d2) / 2.0,
        reference_diameter: [d1, d2],
        root_diameter: root,
        normal_module: m * gamma.cos(),
        normal_pressure_angle_deg: (spec.axial_pressure_angle_deg.to_radians().tan() * gamma.cos())
            .atan()
            .to_degrees(),
        worm_tip_diameter: d1 + 2.0 * m,
        wheel_throat_diameter: d2 + 2.0 * m,
        wheel_throat_radius: d1 / 2.0 - m,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn example() -> Input {
        Input {
            starts: 2,
            wheel_teeth: 30,
            axial_module: 3.0,
            worm_ref_diameter: 44.0,
            axial_pressure_angle_deg: 20.0,
            depth_system: DepthSystem::Khk,
        }
    }

    #[test]
    fn matches_khk_table_4_23_axial_module_reference() {
        let r = solve(example()).unwrap();
        assert_eq!(r.ratio, 15.0);
        assert_eq!(r.reference_diameter, [44.0, 90.0]);
        assert!((r.lead_angle_deg - 7.76517).abs() < 5e-6);
        assert_eq!(r.center, 67.0);
        assert_eq!(r.root_diameter, [36.5, 82.5]);
        assert_eq!(r.worm_tip_diameter, 50.0);
        assert_eq!(r.wheel_throat_diameter, 96.0);
        assert_eq!(r.wheel_throat_radius, 19.0);
        assert!((r.lead - 18.84955592153876).abs() < 1e-12);
    }

    #[test]
    fn depth_systems_and_normal_angles_match_the_control_fixture() {
        for (system, roots) in [
            (DepthSystem::Gost, [36.8, 82.8]),
            (DepthSystem::Khk, [36.5, 82.5]),
        ] {
            let r = solve(Input {
                depth_system: system,
                ..example()
            })
            .unwrap();
            assert_eq!(r.root_diameter, roots);
            assert!((r.normal_module - 2.9724905).abs() < 1e-7);
            assert!((r.normal_pressure_angle_deg - 19.8309612).abs() < 1e-7);
        }
    }

    #[test]
    fn high_lead_gost_uses_reduced_worm_clearance() {
        let r = solve(Input {
            starts: 4,
            worm_ref_diameter: 15.0,
            depth_system: DepthSystem::Gost,
            ..example()
        })
        .unwrap();
        let expected = 15.0 - 6.0 * (1.0 + 0.2 * 15.0 / (15.0_f64.hypot(12.0)));
        assert!((r.root_diameter[0] - expected).abs() < 1e-12);
        assert_eq!(r.root_diameter[1], 82.8);
    }

    #[test]
    fn rejects_a_worm_with_nonpositive_root_diameter() {
        let err = solve(Input {
            worm_ref_diameter: 7.5,
            ..example()
        })
        .unwrap_err();
        assert_eq!(err.field, "worm_reference_diameter_mm");
    }
}
