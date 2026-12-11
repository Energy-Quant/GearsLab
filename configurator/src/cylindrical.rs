//! Ideal normal-system external gear meshes on parallel shafts.

use crate::spur::{
    Input, Invalid, Layout, MAX_TEETH, MIN_TEETH, Solved, center_tooth_sum, invalid, pick_teeth_on,
    ratio_candidates, ratio_error_pct, solve, solve_transverse, tr, trf, within_ratio_tolerance,
};
use crate::tooth_catalog::{MAX_MODULE_MM, MIN_MODULE_MM};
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
                tr(
                    "Для цельного шеврона нужно не менее 1 мм на каждую половину.",
                    "A solid herringbone needs at least 1 mm per half.",
                ),
            ));
        }
        if gap != 0.0 && (gap < 0.5 || gap + 2.0 > input.width) {
            return Err(invalid(
                "center_gap_mm",
                tr(
                    "Оставьте канавку от 0,5 мм и не менее 1 мм на каждую половину венца.",
                    "Leave a gap of at least 0.5 mm and at least 1 mm per rim half.",
                ),
            ));
        }
    }
    if input.backlash > 0.2 * input.module {
        return Err(invalid(
            "backlash_mm",
            tr(
                "Для эскиза торцовый боковой зазор ограничен 0,2 нормального модуля.",
                "In the sketch, transverse backlash is limited to 0.2 of the normal module.",
            ),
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

/// Fit only the supplied catalog row (currently at most 18 entries), or one custom module.
pub(crate) fn fit_module(
    input: Input,
    kind: Kind,
    modules: &[f64],
) -> Result<(Input, Solved, Option<Helix>), Invalid> {
    let Layout::FixedCenter {
        mm,
        ratio,
        error_pct,
    } = input.layout
    else {
        return Err(invalid(
            "layout",
            tr(
                "Задайте межосевое расстояние.",
                "Set a fixed centre distance.",
            ),
        ));
    };
    if !(1.0..=crate::MAX_FACE_WIDTH_MM).contains(&input.width) {
        let max = crate::MAX_FACE_WIDTH_MM;
        return Err(invalid(
            "width_mm",
            trf!(
                "Допустимый диапазон: 1–{max} мм.",
                "Allowed range: 1–{max} mm."
            ),
        ));
    }
    if !(0.0..=2.0).contains(&input.backlash) {
        return Err(invalid(
            "backlash_mm",
            tr("Допустимый диапазон: 0–2 мм.", "Allowed range: 0–2 mm."),
        ));
    }
    let cos_beta = match kind {
        Kind::Spur => 1.0,
        Kind::Helical { beta_deg, .. } | Kind::DoubleHelical { beta_deg, .. } => {
            beta_deg.to_radians().cos()
        }
    };
    let mut best: Option<(Input, Solved, Option<Helix>)> = None;
    let mut failure = None;
    for &module in modules {
        let trial = Input { module, ..input };
        match solve_pair(trial, kind) {
            Ok((design, helix)) => {
                if best.as_ref().is_none_or(|(chosen, d, _)| {
                    better_ratio(ratio, (design.ratio, module), (d.ratio, chosen.module))
                }) {
                    best = Some((trial, design, helix));
                }
            }
            Err(err) => {
                let priority = match err.field {
                    "center_mm" => 0,
                    "backlash_mm" => 1,
                    "ratio_tolerance_pct" => 2,
                    "profile" => 3,
                    _ => return Err(err),
                };
                if failure
                    .as_ref()
                    .is_none_or(|(previous, _)| priority > *previous)
                {
                    failure = Some((priority, err));
                }
            }
        }
    }
    if let Some(result) = best {
        return Ok(result);
    }
    let mut error = failure.map(|(_, err)| err).unwrap_or_else(|| {
        invalid(
            "series",
            tr("Нет модулей для подбора.", "No modules were supplied."),
        )
    });

    // On failure only, check the nearest valid geometry outside the requested
    // tolerance. Pairs already tried by the solver cannot be recoveries.
    let mut distance_matches = false;
    let mut nearest: Option<(f64, Solved)> = None;
    for &module in modules {
        let Ok(sum) = center_tooth_sum(mm, module / cos_beta) else {
            continue;
        };
        distance_matches = true;
        if input.backlash > 0.2 * module {
            continue;
        }
        for (z1, z2, actual) in ratio_candidates(sum, ratio) {
            if let Some((m, d)) = &nearest {
                if (actual - ratio).abs() > (d.ratio - ratio).abs() {
                    break;
                }
                if !better_ratio(ratio, (actual, module), (d.ratio, *m)) {
                    continue;
                }
            }
            if within_ratio_tolerance(actual, ratio, error_pct) {
                continue;
            }
            let trial = Input {
                module,
                layout: Layout::Teeth(z1, z2),
                ..input
            };
            if let Ok((design, _)) = solve_pair(trial, kind) {
                nearest = Some((module, design));
                break;
            }
        }
    }
    if error.field == "ratio_tolerance_pct" {
        error.message = tr(
            "При измеренном межосевом расстоянии и заданном допуске нет геометрически допустимой пары в выбранном наборе.",
            "No pair in the selected set has valid geometry at the measured centre distance and requested ratio tolerance.",
        ).into();
    }
    if let Some((module, design)) = nearest {
        let (z1, z2, actual) = (design.pinion.z, design.wheel.z, design.ratio);
        // Round up to a decimal value that can be entered in the form.
        let threshold = (ratio_error_pct(actual, ratio) * 1000.0).ceil() / 1000.0;
        let detail = trf!(
            "Ближайшая геометрически допустимая пара в выбранном наборе: {z1}/{z2}, i={actual:.8}, нормальный модуль {module} мм.",
            "Nearest geometrically valid pair in the selected set: {z1}/{z2}, i={actual:.8}, normal module {module} mm."
        );
        let tolerance = if threshold <= 5.0 {
            trf!(
                "Чтобы использовать эту пару, задайте допуск отношения не менее {threshold:.3} %.",
                "To use this pair, set the ratio tolerance to at least {threshold:.3}%."
            )
        } else {
            trf!(
                "Требуемый допуск {threshold:.3} % превышает предел 5 %.",
                "The required tolerance of {threshold:.3}% exceeds the 5% limit."
            )
        };
        error.message = format!("{} {detail} {tolerance}", error.message);
    } else if !distance_matches && !modules.is_empty() {
        error.message.push(' ');
        error.message.push_str(tr(
            "Ни один модуль из выбранного набора не даёт измеренное межосевое расстояние с допустимым числом зубьев.",
            "No module in the selected set fits the measured centre distance with supported tooth counts.",
        ));
        if let Some((module, design)) = custom_recovery(input, kind, mm, cos_beta) {
            let (z1, z2, actual) = (design.pinion.z, design.wheel.z, design.ratio);
            error.message.push_str(&trf!(
                " Для ручного выбора: свой нормальный модуль {module} мм, пара {z1}/{z2}, i={actual:.8}.",
                " For manual selection, enter custom normal module {module} mm for {z1}/{z2}, i={actual:.8}."
            ));
        }
    }
    Err(error)
}

fn better_ratio(
    target: f64,
    (ratio, module): (f64, f64),
    (other, other_module): (f64, f64),
) -> bool {
    (ratio - target).abs() < (other - target).abs() || (ratio == other && module > other_module)
}

fn custom_recovery(input: Input, kind: Kind, mm: f64, cos_beta: f64) -> Option<(f64, Solved)> {
    let minimum = MIN_MODULE_MM.max(input.backlash / 0.2);
    let Layout::FixedCenter {
        ratio, error_pct, ..
    } = input.layout
    else {
        return None;
    };
    // One calculated normal module per supported tooth sum. Use the original
    // fixed-centre input, so the solver checks both geometry and ratio tolerance.
    for sum in (2 * MIN_TEETH..=2 * MAX_TEETH).rev() {
        let module = (2.0 * mm / f64::from(sum)) * cos_beta;
        if module > MAX_MODULE_MM {
            break;
        }
        if module < minimum
            || !ratio_candidates(sum, ratio)
                .next()
                .is_some_and(|(_, _, actual)| within_ratio_tolerance(actual, ratio, error_pct))
        {
            continue;
        }
        let trial = Input { module, ..input };
        if let Ok((design, _)) = solve_pair(trial, kind) {
            return Some((module, design));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{i18n::Lang, spur::with_lang, tooth_catalog::row};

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

    fn fixed(mm: f64, ratio: f64, error_pct: f64) -> Input {
        Input {
            layout: Layout::FixedCenter {
                mm,
                ratio,
                error_pct,
            },
            ..reference()
        }
    }

    fn fit_error(input: Input, kind: Kind, modules: &[f64]) -> Invalid {
        fit_module(input, kind, modules)
            .err()
            .expect("fit should fail")
    }

    #[test]
    fn mounted_spur_prefers_valid_ratio_over_undercut_pair() {
        with_lang(Lang::En, || {
            let input = fixed(50.0, 1.94, 0.1);
            let err = fit_error(input, Kind::Spur, &[2.0]);
            assert_eq!(err.field, "profile");
            assert!(
                err.message
                    .contains("Tooth pair 17/33: Risk of pinion undercut"),
                "{}",
                err.message
            );
            assert!(
                err.message
                    .contains("18/32, i=1.77777778, normal module 2 mm"),
                "{}",
                err.message
            );
            assert!(
                err.message.contains("8.362% exceeds the 5% limit"),
                "{}",
                err.message
            );
            assert!(!err.message.contains("set the ratio tolerance"));

            let (trial, design, helix) =
                fit_module(input, Kind::Spur, row("iso").unwrap().modules).unwrap();
            assert_eq!(
                (trial.module, design.pinion.z, design.wheel.z),
                (1.0, 34, 66)
            );
            assert_eq!((design.center, design.ratio), (50.0, 66.0 / 34.0));
            assert_eq!(
                (trial.width, trial.backlash, trial.torque),
                (input.width, input.backlash, input.torque)
            );
            assert!(matches!(
                trial.layout,
                Layout::FixedCenter {
                    mm: 50.0,
                    ratio: 1.94,
                    error_pct: 0.1
                }
            ));
            assert!(helix.is_none());
        });
    }

    #[test]
    fn exact_tolerance_is_strict_and_recovery_rounds_up() {
        with_lang(Lang::En, || {
            for ratio in [1.94, 66.0 / 34.0 + f64::EPSILON] {
                let err = fit_error(fixed(50.0, ratio, 0.0), Kind::Spur, &[1.0]);
                assert_eq!(err.field, "ratio_tolerance_pct");
                assert!(
                    err.message
                        .contains("34/66, i=1.94117647, normal module 1 mm")
                );
            }
            let err = fit_error(fixed(50.0, 1.94, 0.0), Kind::Spur, &[1.0]);
            assert!(err.message.contains("at least 0.061%"), "{}", err.message);
            let err = fit_error(fixed(50.0, 1.94, 0.0), Kind::Spur, &[2.0, 1.0]);
            assert!(
                err.message
                    .contains("34/66, i=1.94117647, normal module 1 mm")
            );
            assert!(err.message.contains("at least 0.061%"));
            assert!(!err.message.contains("17/33"));
            assert!(fit_module(fixed(50.0, 1.94, 0.060), Kind::Spur, &[1.0]).is_err());
            assert!(fit_module(fixed(50.0, 1.94, 0.061), Kind::Spur, &[1.0]).is_ok());
            assert!(fit_module(fixed(50.0, 66.0 / 34.0, 0.0), Kind::Spur, &[1.0]).is_ok());
        });
    }

    #[test]
    fn selects_larger_module_on_equal_ratio_and_keeps_other_valid_pairs() {
        let (trial, design, _) =
            fit_module(fixed(72.0, 2.0, 0.0), Kind::Spur, &[2.0, 1.5]).unwrap();
        assert_eq!(
            (trial.module, design.pinion.z, design.wheel.z),
            (2.0, 24, 48)
        );
        let input = fixed(72.0, 2.06, 5.0);
        assert!(fit_module(input, Kind::Spur, &[2.0]).is_ok());
        let (trial, design, _) = fit_module(input, Kind::Spur, &[2.0, 1.0]).unwrap();
        assert_eq!(
            (trial.module, design.pinion.z, design.wheel.z),
            (1.0, 47, 97)
        );

        let (_, design, _) = fit_module(fixed(52.0, 1.98, 5.0), Kind::Spur, &[2.0]).unwrap();
        assert_eq!((design.pinion.z, design.wheel.z), (18, 34));
    }

    #[test]
    fn only_the_selected_row_can_win_and_custom_guidance_is_reproducible() {
        with_lang(Lang::En, || {
            let input = fixed(50.0, 1.94, 0.1);
            let err = fit_error(input, Kind::Spur, row("iso2").unwrap().modules);
            assert_eq!(err.field, "center_mm");
            let (_, advice) = err
                .message
                .split_once("enter custom normal module ")
                .expect(&err.message);
            let (module, pair) = advice.split_once(" mm for ").unwrap();
            let module: f64 = module.parse().unwrap();
            let (_, design, _) = fit_module(input, Kind::Spur, &[module]).unwrap();
            assert_eq!(module, 100.0 / 150.0);
            assert_eq!(
                (design.pinion.z, design.wheel.z, design.ratio),
                (51, 99, 99.0 / 51.0)
            );
            assert!(pair.starts_with(&format!("{}/{},", design.pinion.z, design.wheel.z)));
            assert!((design.center - 50.0).abs() <= 1e-6);
        });
    }

    #[test]
    fn helical_fitting_and_recovery_use_normal_modules() {
        with_lang(Lang::En, || {
            let kind = Kind::Helical {
                beta_deg: 20.0,
                hand: -1.0,
            };
            let mm = 72.0 / 20_f64.to_radians().cos();
            let input = fixed(mm, 2.0, 0.0);
            let (trial, design, helix) = fit_module(input, kind, &[1.0, 2.0]).unwrap();
            assert_eq!(
                (trial.module, design.pinion.z, design.wheel.z),
                (2.0, 24, 48)
            );
            let helix = helix.unwrap();
            assert_eq!(
                (helix.module_t, helix.beta_deg, helix.hand),
                (2.0 / 20_f64.to_radians().cos(), 20.0, -1.0)
            );
            assert!((design.center - mm).abs() <= 1e-6);
            assert!(fit_module(input, Kind::Spur, &[2.0]).is_err());

            let err = fit_error(input, kind, &[2.5]);
            let (_, advice) = err
                .message
                .split_once("enter custom normal module ")
                .expect(&err.message);
            let (module, _) = advice.split_once(" mm for ").unwrap();
            let module = module.parse().unwrap();
            let (_, design, _) = fit_module(input, kind, &[module]).unwrap();
            assert!((design.center - mm).abs() <= 1e-6);
            assert_eq!(design.ratio, 2.0);
        });
    }

    #[test]
    fn impossible_geometry_and_unrelated_field_errors_stay_distinct() {
        with_lang(Lang::En, || {
            let err = fit_error(fixed(1000.0, 8.0, 0.0), Kind::Spur, &[0.5]);
            assert_eq!(err.field, "center_mm");
            assert!(!err.message.contains("enter custom"));
            assert!(!err.message.contains("set the ratio tolerance"));

            let input = fixed(50.0, 1.94, 0.1);
            let err = fit_error(
                Input {
                    backlash: 0.5,
                    ..input
                },
                Kind::Spur,
                &[1.0, 2.0],
            );
            assert_eq!(err.field, "backlash_mm");
            let kind = Kind::DoubleHelical {
                beta_deg: 20.0,
                hand: 1.0,
                gap_mm: 0.0,
            };
            let err = fit_error(
                Input {
                    width: 1.0,
                    ..input
                },
                kind,
                &[1.0, 2.0],
            );
            assert_eq!(err.field, "width_mm");
            assert!(err.message.contains("at least 1 mm per half"));
        });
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
