//! Nominal screening of an ideal external spur mesh, not a fatigue rating.

use crate::spur::{Input, Solved};
use std::f64::consts::PI;

pub const BENDING_METHOD: &str = "lewis_shigley8_nominal_v1";
pub const CONTACT_METHOD: &str = "hertz_pitch_point_nominal_v1";

#[derive(Clone, Copy, Debug, Default)]
pub struct Case {
    pub elastic_gpa: [Option<f64>; 2],
    pub poisson: [Option<f64>; 2],
    /// Pinion bending, wheel bending, shared flank pressure limit.
    pub limits_mpa: [Option<f64>; 3],
}

#[derive(Debug, PartialEq, Eq)]
pub enum Status {
    OutsideScope,
    MissingTorque,
    MissingElasticData,
    MissingLimits,
    LimitExceeded,
    WithinSuppliedLimits,
}

#[derive(Debug)]
pub struct Check {
    pub stress_mpa: f64,
    pub limit_mpa: Option<f64>,
    pub limit_over_stress: Option<f64>,
    pub torque_at_limit_nm: Option<f64>,
}

impl Check {
    fn new(stress_mpa: f64, limit_mpa: Option<f64>, torque_nm: f64, exponent: i32) -> Self {
        let limit_over_stress = limit_mpa.map(|limit| limit / stress_mpa);
        Self {
            stress_mpa,
            limit_mpa,
            limit_over_stress,
            torque_at_limit_nm: limit_over_stress.map(|ratio| torque_nm * ratio.powi(exponent)),
        }
    }
}

#[derive(Debug)]
pub struct Assessment {
    pub status: Status,
    pub lewis_y: Option<[f64; 2]>,
    pub checks: [Option<Check>; 3],
    /// Index in `checks`, only when all three torque limits can be compared.
    pub governing: Option<usize>,
}

// Shigley, 8th ed., Table 14-2. Y is for the module form, not the circular-pitch form.
const LEWIS_Y: &[(u32, f64)] = &[
    (16, 0.296),
    (17, 0.303),
    (18, 0.309),
    (19, 0.314),
    (20, 0.322),
    (21, 0.328),
    (22, 0.331),
    (24, 0.337),
    (26, 0.346),
    (28, 0.353),
    (30, 0.359),
    (34, 0.371),
    (38, 0.384),
    (43, 0.397),
    (50, 0.409),
    (60, 0.422),
    (75, 0.435),
    (100, 0.447),
];

fn lewis_factor(teeth: u32) -> Option<f64> {
    LEWIS_Y.windows(2).find_map(|pair| {
        let [(z1, y1), (z2, y2)] = [pair[0], pair[1]];
        (z1..=z2)
            .contains(&teeth)
            .then(|| y1 + (y2 - y1) * f64::from(teeth - z1) / f64::from(z2 - z1))
    })
}

fn lewis_stress(ft: f64, width: f64, module: f64, y: f64) -> f64 {
    ft / (width * module * y)
}

fn hertz_pressure(
    ft: f64,
    width: f64,
    alpha: f64,
    pitch_radii: [f64; 2],
    elastic_mpa: [f64; 2],
    poisson: [f64; 2],
) -> f64 {
    let compliance =
        (1.0 - poisson[0].powi(2)) / elastic_mpa[0] + (1.0 - poisson[1].powi(2)) / elastic_mpa[1];
    let curvature = (1.0 / pitch_radii[0] + 1.0 / pitch_radii[1]) / alpha.sin();
    (ft * curvature / (alpha.cos() * width * PI * compliance)).sqrt()
}

pub fn assess(input: Input, solved: &Solved, case: Case) -> Assessment {
    let mut result = Assessment {
        status: Status::OutsideScope,
        lewis_y: None,
        checks: [None, None, None],
        governing: None,
    };
    if (
        input.angle_deg,
        input.addendum,
        input.clearance,
        input.backlash,
    ) != (20.0, 1.0, 0.25, 0.0)
    {
        return result;
    }
    let (Some(y1), Some(y2)) = (lewis_factor(solved.pinion.z), lewis_factor(solved.wheel.z)) else {
        return result;
    };
    let (Some(torque), Some(forces)) = (input.torque, &solved.forces) else {
        result.status = Status::MissingTorque;
        return result;
    };

    result.lewis_y = Some([y1, y2]);
    for (index, y) in [y1, y2].into_iter().enumerate() {
        result.checks[index] = Some(Check::new(
            lewis_stress(forces.tangential, input.width, input.module, y),
            case.limits_mpa[index],
            torque,
            1,
        ));
    }
    if let ([Some(e1), Some(e2)], [Some(nu1), Some(nu2)]) = (case.elastic_gpa, case.poisson) {
        let pressure = hertz_pressure(
            forces.tangential,
            input.width,
            solved.alpha,
            [solved.pinion.pitch, solved.wheel.pitch],
            [1000.0 * e1, 1000.0 * e2],
            [nu1, nu2],
        );
        result.checks[2] = Some(Check::new(pressure, case.limits_mpa[2], torque, 2));
    }

    let torque_limits = result
        .checks
        .each_ref()
        .map(|check| check.as_ref().and_then(|check| check.torque_at_limit_nm));
    if let [Some(a), Some(b), Some(c)] = torque_limits {
        result.governing = [a, b, c]
            .into_iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| a.total_cmp(b))
            .map(|(index, _)| index);
    }
    result.status = if result
        .checks
        .iter()
        .flatten()
        .any(|check| check.limit_over_stress.is_some_and(|ratio| ratio < 1.0))
    {
        Status::LimitExceeded
    } else if result.checks[2].is_none() {
        Status::MissingElasticData
    } else if result.governing.is_none() {
        Status::MissingLimits
    } else {
        Status::WithinSuppliedLimits
    };
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spur::{Layout, solve};

    #[test]
    fn lewis_matches_shigley_example_14_1() {
        // Published 365 lbf with the example's Kv folded into the test force.
        let stress = lewis_stress(
            365.0 * 4.448_221_615_260_5 * 1.52,
            1.5 * 25.4,
            25.4 / 8.0,
            lewis_factor(16).unwrap(),
        );
        assert!((stress / (10_000.0 * 0.006_894_757_293_168) - 1.0).abs() < 0.005);
    }

    #[test]
    fn hertz_matches_shigley_example_14_3() {
        // 380 lbf is the load substituted in the printed calculation (intro: 382 lbf).
        let psi_to_mpa = 0.006_894_757_293_168;
        let pressure = hertz_pressure(
            380.0 * 4.448_221_615_260_5 * 1.52,
            1.5 * 25.4,
            20_f64.to_radians(),
            [25.4, 3.125 * 25.4],
            [30e6 * psi_to_mpa, 14.5e6 * psi_to_mpa],
            [0.292, 0.211],
        );
        assert!((pressure / (72_400.0 * psi_to_mpa) - 1.0).abs() < 0.005);
    }

    fn input() -> Input {
        Input {
            module: 2.0,
            layout: Layout::Teeth(24, 48),
            angle_deg: 20.0,
            addendum: 1.0,
            clearance: 0.25,
            width: 10.0,
            backlash: 0.0,
            torque: Some(20.0),
        }
    }

    #[test]
    fn no_rating_when_inputs_are_missing_or_outside_scope() {
        let geometry = input();
        let no_torque = Input {
            torque: None,
            ..geometry
        };
        let changed = Input {
            backlash: 0.05,
            ..geometry
        };
        for (input, expected) in [
            (no_torque, Status::MissingTorque),
            (changed, Status::OutsideScope),
        ] {
            let report = assess(input, &solve(input).unwrap(), Case::default());
            assert_eq!(report.status, expected);
            assert!(report.checks.iter().all(Option::is_none));
        }
        let solved = solve(geometry).unwrap();
        let open = assess(geometry, &solved, Case::default());
        assert_eq!(open.status, Status::MissingElasticData);
        assert!(open.checks[0].is_some() && open.checks[1].is_some() && open.checks[2].is_none());
        let failed = assess(
            geometry,
            &solved,
            Case {
                limits_mpa: [None, Some(1.0), None],
                ..Case::default()
            },
        );
        assert_eq!(failed.status, Status::LimitExceeded);
        assert!(failed.governing.is_none());
    }

    #[test]
    fn governing_limit_is_in_torque_not_stress_ratio() {
        let input = input();
        let solved = solve(input).unwrap();
        let case = Case {
            elastic_gpa: [Some(210.0), Some(100.0)],
            poisson: [Some(0.3), Some(0.25)],
            limits_mpa: [None; 3],
        };
        let open = assess(input, &solved, case);
        assert_eq!(open.status, Status::MissingLimits);
        let [p, w, h] = open.checks.map(|check| check.unwrap().stress_mpa);
        let report = assess(
            input,
            &solved,
            Case {
                limits_mpa: [Some(p * 2.0), Some(w * 3.0), Some(h * 1.5)],
                ..case
            },
        );
        assert_eq!(report.status, Status::WithinSuppliedLimits);
        assert_eq!(report.governing, Some(0));
        assert!(
            (report.checks[2]
                .as_ref()
                .unwrap()
                .torque_at_limit_nm
                .unwrap()
                - 45.0)
                .abs()
                < 1e-12
        );
    }
}
