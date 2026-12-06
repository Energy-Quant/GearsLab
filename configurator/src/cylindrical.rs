//! Ideal normal-system external gear meshes on parallel shafts.

use crate::spur::{Input, Invalid, Solved, invalid, pick_teeth_on, solve, solve_transverse};
use std::f64::consts::PI;

#[path = "herringbone.rs"]
mod herringbone;
pub(crate) use herringbone::{stage_count, twisted_outline};

pub const HELICAL_METHOD: &str = "normal_system_unshifted_parallel_helicoids_v1";

#[derive(Clone, Copy, Debug)]
pub enum Kind {
    Spur,
    Helical {
        beta_deg: f64,
        hand: f64,
    },
    DoubleHelical {
        beta_deg: f64,
        hand: f64,
        gap_mm: f64,
    },
}

#[derive(Clone, Copy, Debug)]
pub struct Section {
    pub start_mm: f64,
    pub length_mm: f64,
    pub phase_rad: f64,
    pub turn_deg: f64,
}

#[derive(Debug)]
pub struct Helix {
    pub module_t: f64,
    pub beta_deg: f64,
    pub hand: f64,
    pub gap_mm: Option<f64>,
    pub overlap: f64,
    pub total_per_mesh: f64,
    pub axial_force_abs_n: Option<f64>,
    pub sections: [[Option<Section>; 2]; 2],
}

pub fn nominal_normal_force(design: &Solved, helix: Option<&Helix>) -> Option<f64> {
    let f = design.forces.as_ref()?;
    let axial = match helix {
        None => 0.0,
        Some(h) => h.axial_force_abs_n?,
    };
    Some(f.tangential.hypot(f.radial).hypot(axial))
}

pub fn solve_pair(input: Input, kind: Kind) -> Result<(Solved, Option<Helix>), Invalid> {
    let (beta_deg, hand, gap_mm) = match kind {
        Kind::Spur => return solve(input).map(|d| (d, None)),
        Kind::Helical { beta_deg, hand } => (beta_deg, hand, None),
        Kind::DoubleHelical {
            beta_deg,
            hand,
            gap_mm,
        } => (beta_deg, hand, Some(gap_mm)),
    };
    if let Some(gap) = gap_mm {
        if gap == 0.0 && input.width < 2.0 {
            return Err(invalid(
                "width_mm",
                "Для цельного шеврона нужно не менее 1 мм на каждую половину.",
            ));
        }
        if gap != 0.0 && (gap < 0.5 || gap + 2.0 > input.width) {
            return Err(invalid(
                "center_gap_mm",
                "Оставьте канавку от 0,5 мм и не менее 1 мм на каждую половину венца.",
            ));
        }
    }
    if input.backlash > 0.2 * input.module {
        return Err(invalid(
            "backlash_mm",
            "Для эскиза торцовый боковой зазор ограничен 0,2 нормального модуля.",
        ));
    }
    let beta = beta_deg.to_radians();
    let module_t = input.module / beta.cos();
    let alpha_t = (input.angle_deg.to_radians().tan() / beta.cos()).atan();
    let active_width = input.width - gap_mm.unwrap_or(0.0);
    let mesh_width = if gap_mm.is_some() {
        active_width / 2.0
    } else {
        active_width
    };
    let overlap = mesh_width * beta.sin() / (PI * input.module);
    let solve_teeth =
        |z1, z2| solve_transverse(input, z1, z2, module_t, alpha_t, active_width, overlap);
    let (z1, z2) = pick_teeth_on(input, module_t, solve_teeth)?;
    let design = solve_teeth(z1, z2)?;

    let sections = |signed_hand: f64, pitch: f64| {
        let turn = signed_hand * mesh_width * beta.tan() / pitch;
        [
            Some(Section {
                start_mm: 0.0,
                length_mm: mesh_width,
                phase_rad: 0.0,
                turn_deg: turn.to_degrees(),
            }),
            gap_mm.map(|gap| Section {
                start_mm: mesh_width + gap,
                length_mm: mesh_width,
                phase_rad: turn,
                turn_deg: -turn.to_degrees(),
            }),
        ]
    };
    let helix = Helix {
        module_t,
        beta_deg,
        hand,
        gap_mm,
        overlap,
        total_per_mesh: design.contact_ratio + overlap,
        // No real thrust or load share is implied for the double-helical variant.
        axial_force_abs_n: if gap_mm.is_none() {
            design.forces.as_ref().map(|f| f.tangential * beta.tan())
        } else {
            None
        },
        sections: [
            sections(hand, design.pinion.pitch),
            sections(-hand, design.wheel.pitch),
        ],
    };
    Ok((design, Some(helix)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spur::Layout;

    fn reference() -> Input {
        Input {
            module: 2.0,
            layout: Layout::Teeth(30, 60),
            angle_deg: 20.0,
            addendum: 1.0,
            clearance: 0.25,
            width: 10.0,
            backlash: 0.0,
            torque: Some(30.0),
        }
    }

    #[test]
    fn matches_kg_stock_gears_normal_helical_example() {
        let (d, h) = solve_pair(
            reference(),
            Kind::Helical {
                beta_deg: 20.0,
                hand: 1.0,
            },
        )
        .unwrap();
        let h = h.unwrap();
        for (value, published, tol) in [
            (d.center, 95.7760, 0.00005),
            (2.0 * d.pinion.pitch, 63.851, 0.0005),
            (2.0 * d.wheel.pitch, 127.701, 0.0005),
            (2.0 * d.pinion.tip, 67.851, 0.0005),
            (2.0 * d.wheel.root, 122.701, 0.0005),
            (2.0 * d.wheel.base, 119.081, 0.0005),
            (
                d.alpha.to_degrees(),
                21.0 + 10.0 / 60.0 + 22.0 / 3600.0,
                0.00015,
            ),
            (h.overlap, 0.5443419644727869, 1e-12),
            (h.axial_force_abs_n.unwrap(), 342.0201433256687, 1e-9),
        ] {
            assert!((value - published).abs() < tol, "{value} vs {published}");
        }
    }

    #[test]
    fn opposed_helix_phases_stay_in_mesh_on_both_halves() {
        let (d, h) = solve_pair(
            reference(),
            Kind::DoubleHelical {
                beta_deg: 20.0,
                hand: -1.0,
                gap_mm: 2.0,
            },
        )
        .unwrap();
        let h = h.unwrap();
        let [p0, p1] = h.sections[0].map(Option::unwrap);
        let [w0, w1] = h.sections[1].map(Option::unwrap);
        assert_eq!((p0.length_mm, p1.start_mm, p1.length_mm), (4.0, 6.0, 4.0));
        assert!((p1.phase_rad - p0.turn_deg.to_radians()).abs() < 1e-12);
        assert_eq!(p1.turn_deg, -p0.turn_deg);
        assert_eq!(w1.turn_deg, -w0.turn_deg);
        assert!(
            (p0.turn_deg * f64::from(d.pinion.z) + w0.turn_deg * f64::from(d.wheel.z)).abs()
                < 1e-12
        );
        assert_eq!(h.axial_force_abs_n, None);
        assert_eq!(nominal_normal_force(&d, Some(&h)), None);
        assert!((h.overlap - 0.21773678578911476).abs() < 1e-12);
    }

    #[test]
    fn gapless_herringbone_halves_are_continuous() {
        let (_, h) = solve_pair(
            reference(),
            Kind::DoubleHelical {
                beta_deg: 20.0,
                hand: 1.0,
                gap_mm: 0.0,
            },
        )
        .unwrap();
        let h = h.unwrap();
        assert!((h.overlap - 0.27217098223639345).abs() < 1e-12);
        assert_eq!(h.axial_force_abs_n, None);
        for sections in h.sections {
            let [Some(a), Some(b)] = sections else {
                panic!("herringbone must have two sections")
            };
            assert_eq!((a.start_mm, a.length_mm), (0.0, 5.0));
            assert_eq!((b.start_mm, b.length_mm), (5.0, 5.0));
            assert!((a.turn_deg.to_radians() - b.phase_rad).abs() < 1e-12);
            assert_eq!(b.turn_deg, -a.turn_deg);
        }
    }

    #[test]
    fn nominal_load_matches_nptel_helical_problem_12_1() {
        // Use Ft * 103.2 mm; the worked example prints a factor-of-ten error in its torque conversion.
        let (d, h) = solve_pair(
            Input {
                module: 10.0,
                layout: Layout::Teeth(19, 38),
                torque: Some(967.5),
                ..reference()
            },
            Kind::Helical {
                beta_deg: 23.0,
                hand: 1.0,
            },
        )
        .unwrap();
        let h = h.unwrap();
        let f = d.forces.as_ref().unwrap();
        for (actual, published) in [
            (f.tangential, 9375.0),
            (f.radial, 3706.0),
            (h.axial_force_abs_n.unwrap(), 3980.0),
            (nominal_normal_force(&d, Some(&h)).unwrap(), 10838.0),
        ] {
            assert!((actual - published).abs() < 1.0);
        }
    }

    #[test]
    fn spur_normal_load_requires_torque_and_uses_no_axial_component() {
        let (d, _) = solve_pair(reference(), Kind::Spur).unwrap();
        assert!((nominal_normal_force(&d, None).unwrap() - 1064.177772475912).abs() < 1e-9);

        let (d, _) = solve_pair(
            Input {
                torque: None,
                ..reference()
            },
            Kind::Spur,
        )
        .unwrap();
        assert_eq!(nominal_normal_force(&d, None), None);
    }
}
