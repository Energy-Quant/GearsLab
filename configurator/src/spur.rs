use std::f64::consts::PI;

pub const MIN_TEETH: u32 = 12;
pub const MAX_TEETH: u32 = 100;
pub const STANDARD_MODULES: &[f64] = &[1.0, 1.25, 1.5, 2.0, 2.5, 3.0, 4.0, 5.0, 6.0, 8.0, 10.0];

#[derive(Clone, Copy)]
pub enum Layout {
    Teeth(u32, u32),
    FixedCenter { mm: f64, ratio: f64, error_pct: f64 },
}

#[derive(Clone, Copy)]
pub struct Input {
    pub module: f64,
    pub layout: Layout,
    pub angle_deg: f64,
    pub addendum: f64,
    pub clearance: f64,
    pub width: f64,
    pub backlash: f64,
    pub torque: Option<f64>,
}

#[derive(Debug)]
pub struct Invalid {
    pub field: &'static str,
    pub message: String,
}

pub fn invalid(field: &'static str, message: impl Into<String>) -> Invalid {
    Invalid {
        field,
        message: message.into(),
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Gear {
    pub z: u32,
    pub pitch: f64,
    pub base: f64,
    pub tip: f64,
    pub root: f64,
    pub half_tooth: f64,
}

impl Gear {
    pub fn half_angle(self, r: f64, alpha: f64) -> f64 {
        self.half_tooth + involute(alpha) - involute((self.base / r).min(1.0).acos())
    }
}

fn involute(alpha: f64) -> f64 {
    alpha.tan() - alpha
}

#[derive(Debug)]
pub struct Forces {
    pub tangential: f64,
    pub radial: f64,
    pub line_load: f64,
}

#[derive(Debug)]
pub struct Solved {
    pub pinion: Gear,
    pub wheel: Gear,
    pub center: f64,
    pub alpha: f64,
    pub ratio: f64,
    pub contact_ratio: f64,
    pub forces: Option<Forces>,
}

fn pick_teeth(input: Input) -> Result<(u32, u32), Invalid> {
    pick_teeth_on(input, input.module, |a, b| solve_teeth(input, a, b))
}

pub(crate) fn pick_teeth_on(
    input: Input,
    transverse_module: f64,
    mut check: impl FnMut(u32, u32) -> Result<Solved, Invalid>,
) -> Result<(u32, u32), Invalid> {
    let valid = |z| (MIN_TEETH..=MAX_TEETH).contains(&z);
    match input.layout {
        Layout::Teeth(z1, z2) => {
            if !valid(z1) {
                return Err(invalid("pinion_teeth", "Допустимо от 12 до 100 зубьев."));
            }
            if !valid(z2) || z2 < z1 {
                return Err(invalid(
                    "wheel_teeth",
                    "От 12 до 100 зубьев, не меньше числа зубьев шестерни.",
                ));
            }
            Ok((z1, z2))
        }
        Layout::FixedCenter {
            mm,
            ratio,
            error_pct,
        } => {
            let module = transverse_module;
            let sum = (2.0 * mm / module).round();
            let possible_mm = module * sum / 2.0;
            if (possible_mm - mm).abs() > 1e-6 {
                return Err(invalid(
                    "center_mm",
                    format!(
                        "При этом торцовом модуле 2a/mₜ должно быть целым. Ближайшее расстояние по сумме зубьев: {possible_mm:.8} мм; оно не применено."
                    ),
                ));
            }
            let sum = sum as u32;
            let mut candidates: Vec<_> = (MIN_TEETH..=MAX_TEETH)
                .filter_map(|z1| {
                    let z2 = sum.checked_sub(z1)?;
                    (z2 >= z1 && valid(z2)).then(|| (z1, z2, f64::from(z2) / f64::from(z1)))
                })
                .collect();
            candidates.sort_by(|a, b| (a.2 - ratio).abs().total_cmp(&(b.2 - ratio).abs()));
            let relative_error = |actual: f64| 100.0 * (actual / ratio - 1.0).abs();
            let Some(&(z1, z2, actual)) = candidates.first() else {
                return Err(invalid(
                    "center_mm",
                    "Подбор требует от 12 до 100 зубьев на каждом колесе. Измените модуль или расстояние.",
                ));
            };
            let error = relative_error(actual);
            if error > error_pct + 1e-9 {
                return Err(invalid(
                    "ratio_tolerance_pct",
                    format!(
                        "Ближайшая пара {z1}/{z2}: i={actual:.5}, отклонение {error:.3} %. Увеличьте допуск отношения или измените модуль."
                    ),
                ));
            }
            for (a, b, _) in candidates
                .into_iter()
                .take_while(|c| relative_error(c.2) <= error_pct + 1e-9)
            {
                if check(a, b).is_ok() {
                    return Ok((a, b));
                }
            }
            Err(invalid(
                "profile",
                "В пределах заданного отношения нет пары с допустимой геометрией. Измените профиль, модуль или допуск отношения.",
            ))
        }
    }
}

pub fn solve(input: Input) -> Result<Solved, Invalid> {
    if input.backlash > 0.2 * input.module {
        return Err(invalid(
            "backlash_mm",
            "Для эскизной модели боковой зазор ограничен 0,2 модуля.",
        ));
    }
    let (z1, z2) = pick_teeth(input)?;
    solve_teeth(input, z1, z2)
}

fn solve_teeth(input: Input, z1: u32, z2: u32) -> Result<Solved, Invalid> {
    solve_transverse(
        input,
        z1,
        z2,
        input.module,
        input.angle_deg.to_radians(),
        input.width,
        0.0,
    )
}

pub(crate) fn solve_transverse(
    input: Input,
    z1: u32,
    z2: u32,
    module_t: f64,
    alpha: f64,
    active_width: f64,
    overlap: f64,
) -> Result<Solved, Invalid> {
    let make = |z| {
        let pitch = module_t * f64::from(z) / 2.0;
        Gear {
            z,
            pitch,
            base: pitch * alpha.cos(),
            tip: pitch + input.addendum * input.module,
            root: pitch - (input.addendum + input.clearance) * input.module,
            half_tooth: (PI * module_t - input.backlash) / (4.0 * pitch),
        }
    };
    let pinion = make(z1);
    let wheel = make(z2);
    // Zero shift, straight-sided generating rack: the tip must not pass its limiting point.
    if f64::from(z1) * alpha.sin().powi(2) < 2.0 * input.addendum * input.module / module_t {
        return Err(invalid(
            "profile",
            "Риск подрезания шестерни без смещения: увеличьте число зубьев или угол, либо уменьшите высоту головки.",
        ));
    }
    if [pinion, wheel]
        .iter()
        .any(|g| g.half_angle(g.tip, alpha) <= 0.0)
    {
        return Err(invalid(
            "profile",
            "Заострение вершины: уменьшите высоту головки, угол или боковой зазор.",
        ));
    }
    let center = pinion.pitch + wheel.pitch;
    let common = center * alpha.sin();
    let roll = |r: f64, base: f64| (r * r - base * base).max(0.0).sqrt();
    let tip1 = roll(pinion.tip, pinion.base);
    let tip2 = roll(wheel.tip, wheel.base);
    if common - tip2 < roll(pinion.root, pinion.base)
        || common - tip1 < roll(wheel.root, wheel.base)
    {
        return Err(invalid(
            "profile",
            "Расчётная линия контакта выходит за эвольвенту. Уменьшите высоту головки или измените угол/числа зубьев.",
        ));
    }
    let contact_ratio = (tip1 + tip2 - common) / (PI * module_t * alpha.cos());
    if contact_ratio <= 0.0 || contact_ratio + overlap < 1.0 {
        return Err(invalid(
            "profile",
            "Перекрытие меньше 1: есть фаза без контакта. Измените профиль или числа зубьев.",
        ));
    }
    let forces = input.torque.map(|torque| {
        let tangential = 1000.0 * torque / pinion.pitch;
        Forces {
            tangential,
            radial: tangential * alpha.tan(),
            line_load: tangential / active_width,
        }
    });
    Ok(Solved {
        pinion,
        wheel,
        center,
        alpha,
        ratio: f64::from(z2) / f64::from(z1),
        contact_ratio,
        forces,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn example() -> Input {
        Input {
            module: 2.0,
            layout: Layout::Teeth(20, 40),
            angle_deg: 20.0,
            addendum: 1.0,
            clearance: 0.25,
            width: 10.0,
            backlash: 0.0,
            torque: Some(20.0),
        }
    }

    #[test]
    fn reference_and_scale_invariance() {
        let data = example();
        let a = solve(data).unwrap();
        let b = solve(Input {
            module: 2.1,
            ..data
        })
        .unwrap();
        assert_eq!((a.center, a.pinion.tip, a.wheel.root), (60.0, 22.0, 37.5));
        assert!((a.contact_ratio - 1.6351859635714583).abs() < 1e-12);
        assert!((a.contact_ratio - b.contact_ratio).abs() < 1e-12);
        let forces = a.forces.unwrap();
        assert_eq!((forces.tangential, forces.line_load), (1000.0, 100.0));
        assert!((forces.radial - 363.9702342662023).abs() < 1e-9);
    }

    #[test]
    fn same_center_is_not_same_tooth_count() {
        let data = Input {
            layout: Layout::FixedCenter {
                mm: 72.0,
                ratio: 2.0,
                error_pct: 0.0,
            },
            ..example()
        };
        let a = solve(data).unwrap();
        let b = solve(Input {
            module: 1.5,
            ..data
        })
        .unwrap();
        assert_eq!((a.pinion.z, a.wheel.z), (24, 48));
        assert_eq!((b.pinion.z, b.wheel.z), (32, 64));
        assert_eq!(a.center, b.center);
        assert!(b.contact_ratio > a.contact_ratio);
        assert_eq!(
            solve(Input {
                module: 2.5,
                ..data
            })
            .unwrap_err()
            .field,
            "center_mm"
        );
        let inaccurate = Layout::FixedCenter {
            mm: 72.0,
            ratio: 2.03,
            error_pct: 0.001,
        };
        assert_eq!(
            solve(Input {
                layout: inaccurate,
                ..data
            })
            .unwrap_err()
            .field,
            "ratio_tolerance_pct"
        );
    }

    #[test]
    fn invalid_profiles_and_missing_load() {
        let data = example();
        assert_eq!(
            solve(Input {
                layout: Layout::Teeth(12, 40),
                ..data
            })
            .unwrap_err()
            .field,
            "profile"
        );
        assert_eq!(
            solve(Input {
                backlash: 0.5,
                ..data
            })
            .unwrap_err()
            .field,
            "backlash_mm"
        );
        assert!(
            solve(Input {
                torque: None,
                ..data
            })
            .unwrap()
            .forces
            .is_none()
        );
    }

    #[test]
    fn picks_next_feasible_pair_within_explicit_tolerance() {
        let data = Input {
            layout: Layout::FixedCenter {
                mm: 52.0,
                ratio: 1.98,
                error_pct: 5.0,
            },
            ..example()
        };
        let result = solve(data).unwrap();
        assert_eq!((result.pinion.z, result.wheel.z), (18, 34));
    }
}
