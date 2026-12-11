mod playback;
mod attachment;
mod axes;
mod bevel;
mod bevel_cad;
mod cylindrical;
mod epicyclic;
mod epicyclic_cad;
mod globoid;
mod globoid_cad;
mod guidance;
mod i18n;
mod manufacture;
mod materials;
mod panel;
mod preview;
mod rack;
mod reference;
mod spatial_layout;
mod spur;
mod standards;
mod strength;
mod tooth_catalog;
mod workflow;
mod worm;
mod worm_profile;
mod za;
mod za_cad;

wit_bindgen::generate!({ path: "../spike/wit", world: "command-dialog-plugin" });

use craft::plugin::types::{FieldFailure, PluginError};
use craft::plugin::{commands, design_state};
use cylindrical::{Helix, Kind, nominal_normal_force, solve_pair};
use exports::craft::plugin::{dialog_provider, entry};
use materials::{Material, Properties, StaticEstimate};
use serde_json::{Value, json};
use spur::{Gear, Input, Invalid, Layout, Solved, invalid, tr, trf};
use std::f64::consts::{PI, TAU};
use strength::{Assessment, Case, Status};

const MAX_FACE_WIDTH_MM: f64 = 160.0;

struct Configurator;

pub(crate) struct Progress {
    done: u16,
    total: u16,
}

impl Progress {
    pub(crate) fn new(total: u16, first: &str) -> Self {
        crate::craft::plugin::control::progress(0.0, &format!("0% · {first}"));
        Self { done: 0, total }
    }

    pub(crate) fn complete(&mut self, next: &str) {
        self.done += 1;
        let percent = 100 * self.done / self.total;
        crate::craft::plugin::control::progress(
            f32::from(self.done) / f32::from(self.total),
            &format!("{percent}% · {next}"),
        );
    }
}

fn read(value: &Value, shaft_center: Option<f64>) -> Result<Input, Invalid> {
    let number = |key: &'static str, default: f64, min: f64, max: f64| {
        let x = value.get(key).map_or(Some(default), Value::as_f64);
        x.filter(|x| (min..=max).contains(x))
            .ok_or_else(|| {
                invalid(
                    key,
                    trf!("Допустимый диапазон: {min}–{max}.", "Allowed range: {min}–{max}."),
                )
            })
    };
    let whole = |key, default| match number(
        key,
        default,
        f64::from(spur::MIN_TEETH),
        f64::from(spur::MAX_TEETH),
    )? {
        x if x.fract() == 0.0 => Ok(x as u32),
        _ => Err(invalid(
            key,
            tr("Введите целое число зубьев.", "Enter a whole number of teeth."),
        )),
    };
    let (module, angle_deg, addendum, clearance) = tooth_catalog::module_and_profile(value)?;
    let layout = match value["layout"].as_str().unwrap_or("teeth") {
        "teeth" => Layout::Teeth(whole("pinion_teeth", 24.0)?, whole("wheel_teeth", 48.0)?),
        mode @ ("center" | "shafts") => Layout::FixedCenter {
            mm: if mode == "shafts" {
                shaft_center.ok_or_else(|| {
                    invalid("layout", tr(
                        "Выберите режим «Привязать к модели» и укажите два вала.",
                        "Choose Attach to model and pick two shafts.",
                    ))
                })?
            } else {
                number("center_mm", 72.0, 12.0, 1000.0)?
            },
            ratio: number("target_ratio", 2.0, 1.0, 8.0)?,
            error_pct: number("ratio_tolerance_pct", 0.1, 0.0, 5.0)?,
        },
        _ => {
            return Err(invalid(
                "layout",
                tr(
                    "Неизвестный способ задания передачи.",
                    "Unknown way of specifying the transmission.",
                ),
            ));
        }
    };
    Ok(Input {
        module,
        layout,
        angle_deg,
        addendum,
        clearance,
        width: number("width_mm", 10.0, 1.0, MAX_FACE_WIDTH_MM)?,
        backlash: number("backlash_mm", 0.0, 0.0, 2.0)?,
        torque: if value["with_load"].as_bool() == Some(true) {
            Some(number("torque_nm", 0.0, 0.0001, 100_000.0)?)
        } else {
            None
        },
    })
}

fn read_kind(v: &Value) -> Result<Kind, Invalid> {
    let kind = v
        .get("transmission_type")
        .map_or(Some("spur"), Value::as_str);
    if kind == Some("spur") {
        return Ok(Kind::Spur);
    }
    if !matches!(kind, Some("helical" | "double_helical" | "herringbone")) {
        return Err(invalid(
            "transmission_type",
            tr(
                "Выберите тип цилиндрической передачи.",
                "Select the cylindrical transmission type.",
            ),
        ));
    }
    let number = |key: &'static str, default, min, max| {
        v.get(key)
            .map_or(Some(default), Value::as_f64)
            .filter(|x| (min..=max).contains(x))
            .ok_or_else(|| {
                invalid(
                    key,
                    trf!("Допустимый диапазон: {min}–{max}.", "Allowed range: {min}–{max}."),
                )
            })
    };
    let beta_deg = number("helix_angle_deg", 20.0, 5.0, 35.0)?;
    let hand = match v.get("pinion_hand").map_or(Some("right"), Value::as_str) {
        Some("right") => 1.0,
        Some("left") => -1.0,
        _ => {
            return Err(invalid(
                "pinion_hand",
                tr(
                    "Выберите направление зубьев шестерни.",
                    "Select the pinion tooth hand.",
                ),
            ));
        }
    };
    Ok(if kind == Some("helical") {
        Kind::Helical { beta_deg, hand }
    } else {
        Kind::DoubleHelical {
            beta_deg,
            hand,
            gap_mm: if kind == Some("herringbone") {
                0.0
            } else {
                number("center_gap_mm", 2.0, 0.5, MAX_FACE_WIDTH_MM - 2.0)?
            },
        }
    })
}

fn design_token() -> Result<Value, PluginError> {
    let text = design_state::get_token()?;
    let token: Value = serde_json::from_str(&text)
        .map_err(|e| PluginError::Trap(format!("design-state token: {e}")))?;
    if token["document_id"].is_string() && token["revision"].is_string() {
        Ok(token)
    } else {
        Err(PluginError::Trap(
            "design-state returned no current document token".into(),
        ))
    }
}

fn binding(v: &Value) -> Result<Option<axes::Binding>, Invalid> {
    v.get("axis_binding")
        .filter(|raw| *raw != "")
        .map(|v| axes::Binding::decode(v.as_str().unwrap_or_default()))
        .transpose()
}

#[derive(Clone, Copy)]
struct SteelInput {
    pair: [Material; 2],
    wheel_same: bool,
    target_reserve: f64,
}

struct Study {
    input: Input,
    kind: Kind,
    design: Solved,
    helix: Option<Helix>,
    load_case: Case,
    strength: Assessment,
    material_mode: &'static str,
    steel: Option<SteelInput>,
    static_estimate: Option<StaticEstimate>,
}

fn read_case(
    value: &Value,
    has_torque: bool,
) -> Result<(Case, &'static str, Option<SteelInput>), Invalid> {
    if !has_torque {
        return Ok((Case::default(), "not_requested", None));
    }
    let optional = |key: &'static str, min: f64, max: f64| match value.get(key) {
        None => Ok(None),
        Some(v) if v.as_f64() == Some(0.0) => Ok(None),
        Some(v) => v
            .as_f64()
            .filter(|x| (min..=max).contains(x))
            .map(Some)
            .ok_or_else(|| {
                invalid(
                    key,
                    trf!(
                        "Оставьте 0 (не задано) или введите значение от {min} до {max}.",
                        "Leave 0 (not set) or enter a value from {min} to {max}."
                    ),
                )
            }),
    };
    let manual_fields = [
        "pinion_e_gpa",
        "wheel_e_gpa",
        "pinion_poisson",
        "wheel_poisson",
        "pinion_bending_limit_mpa",
        "wheel_bending_limit_mpa",
        "pair_contact_limit_mpa",
    ];
    let mode = match value.get("material_mode") {
        None if manual_fields
            .iter()
            .any(|key| value.get(key).is_some_and(|v| v.as_f64() != Some(0.0))) =>
        {
            "manual_limits"
        }
        None => "catalog",
        Some(v) => match v.as_str() {
            Some("catalog") => "catalog",
            Some("refined") => "refined",
            Some("manual_limits") => "manual_limits",
            _ => {
                return Err(invalid(
                    "material_mode",
                    tr(
                        "Неизвестный способ задания материала.",
                        "Unknown way of specifying the material.",
                    ),
                ));
            }
        },
    };
    if mode == "manual_limits" {
        return Ok((
            Case {
                elastic_gpa: [
                    optional("pinion_e_gpa", 1.0, 2000.0)?,
                    optional("wheel_e_gpa", 1.0, 2000.0)?,
                ],
                poisson: [
                    optional("pinion_poisson", 0.001, 0.499)?,
                    optional("wheel_poisson", 0.001, 0.499)?,
                ],
                limits_mpa: [
                    optional("pinion_bending_limit_mpa", 0.001, 10000.0)?,
                    optional("wheel_bending_limit_mpa", 0.001, 10000.0)?,
                    optional("pair_contact_limit_mpa", 0.001, 10000.0)?,
                ],
            },
            mode,
            None,
        ));
    }
    let selected = |key: &'static str, default: &str| match value.get(key) {
        None => Ok(default.to_owned()),
        Some(v) => v
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| {
                invalid(
                    key,
                    tr("Выберите материал из списка.", "Select a material from the list."),
                )
            }),
    };
    let grade = |key: &'static str, id: &str| match id {
        "unknown" => Ok(None),
        _ => materials::lookup(id)
            .map(Some)
            .ok_or_else(|| {
                invalid(
                    key,
                    tr("Выберите материал из списка.", "Select a material from the list."),
                )
            }),
    };
    let mut pinion = Material {
        grade: grade("material_pinion", &selected("material_pinion", "unknown")?)?,
        ..Material::default()
    };
    let wheel_id = selected("material_wheel", "same")?;
    let wheel_same = wheel_id == "same";
    let mut wheel = Material {
        grade: if wheel_same {
            pinion.grade
        } else {
            grade("material_wheel", &wheel_id)?
        },
        ..Material::default()
    };
    let mut target_reserve = materials::DEFAULT_TORQUE_RESERVE;
    if mode == "refined" {
        pinion.overrides = Properties {
            elastic_gpa: optional("pinion_e_gpa", 1.0, 2000.0)?,
            poisson: optional("pinion_poisson", 0.001, 0.499)?,
            yield_mpa: optional("pinion_yield_mpa", 1.0, 2500.0)?,
        };
        let inherit = if wheel_same {
            pinion.overrides
        } else {
            Properties::default()
        };
        wheel.overrides = Properties {
            elastic_gpa: optional("wheel_e_gpa", 1.0, 2000.0)?.or(inherit.elastic_gpa),
            poisson: optional("wheel_poisson", 0.001, 0.499)?.or(inherit.poisson),
            yield_mpa: optional("wheel_yield_mpa", 1.0, 2500.0)?.or(inherit.yield_mpa),
        };
        if let Some(v) = value.get("target_torque_reserve") {
            target_reserve = v
                .as_f64()
                .filter(|x| (1.0..=10.0).contains(x))
                .ok_or_else(|| {
                    invalid(
                        "target_torque_reserve",
                        tr(
                            "Введите запас по моменту от 1 до 10.",
                            "Enter a torque reserve from 1 to 10.",
                        ),
                    )
                })?;
        }
    }
    let steel = SteelInput {
        pair: [pinion, wheel],
        wheel_same,
        target_reserve,
    };
    Ok((
        materials::static_case(steel.pair, target_reserve),
        mode,
        Some(steel),
    ))
}

fn calculate(value: &Value, shaft_center: Option<f64>) -> Result<Study, Invalid> {
    let by_shafts = value["layout"] == "shafts";
    let series = value["series"].as_str().unwrap_or("iso");
    let row = by_shafts.then(|| tooth_catalog::row(series)).flatten();
    // The catalog supplies the initial module and validates the selected profile.
    // An editable module from a previous layout has no bearing on an automatic row.
    let mut automatic = None;
    if let Some(row) = row.filter(|row| value.get(row.field).is_some()) {
        let mut effective = value.clone();
        effective.as_object_mut().unwrap().remove(row.field);
        automatic = Some(effective);
    }
    let input = read(automatic.as_ref().unwrap_or(value), shaft_center)?;
    if let Some(b) = binding(value)? {
        let center = b.parallel()?.center;
        if !matches!(input.layout, Layout::FixedCenter { mm, .. } if (mm-center).abs() <= 1e-9) {
            return Err(invalid(
                "center_mm",
                tr(
                    "При привязке межосевое задают выбранные оси. Закройте форму для выбора других осей.",
                    "When bound, the center distance is set by the selected axes. Close the form to pick other axes.",
                ),
            ));
        }
    }
    let kind = read_kind(value)?;
    let (input, design, helix) = if by_shafts {
        let modules = row.map_or(std::slice::from_ref(&input.module), |row| row.modules);
        cylindrical::fit_module(input, kind, modules)?
    } else {
        if let (Some(measured), Layout::FixedCenter { mm, .. }) = (shaft_center, input.layout) {
            check_shaft_distance(mm, measured)?;
        }
        let (design, helix) = solve_pair(input, kind).map_err(|mut error| {
            if shaft_center.is_some()
                && matches!(input.layout, Layout::FixedCenter { .. })
                && series != "custom"
            {
                error.message.push_str(tr(
                    " Чтобы подобрать модуль этого ряда, выберите «По выбранным валам (автомодуль)».",
                    " To search this module series, choose “By selected shafts (auto module)”.",
                ));
            }
            error
        })?;
        if let Some(measured) = shaft_center {
            check_shaft_distance(design.center, measured)?;
        }
        (input, design, helix)
    };
    let (load_case, material_mode, steel) = read_case(value, input.torque.is_some())?;
    let strength = if helix.is_none() {
        strength::assess(input, &design, load_case)
    } else {
        Assessment {
            status: Status::OutsideScope,
            lewis_y: None,
            checks: [None, None, None],
            governing: None,
        }
    };
    let static_estimate =
        steel.and_then(|s| materials::static_estimate(&strength, input.torque?, s.target_reserve));
    Ok(Study {
        input,
        kind,
        design,
        helix,
        load_case,
        strength,
        material_mode,
        steel,
        static_estimate,
    })
}

fn check_shaft_distance(requested: f64, measured: f64) -> Result<(), Invalid> {
    if (requested - measured).abs() < attachment::MM {
        return Ok(());
    }
    Err(invalid("center_mm", trf!(
        "Межосевое пары {requested:.3} мм, измеренное между валами {measured:.3} мм. Задайте измеренное расстояние, выберите «По выбранным валам (автомодуль)» или замените базы.",
        "The pair centre distance is {requested:.3} mm and the measured shaft distance is {measured:.3} mm. Enter the measured distance, choose “By selected shafts (auto module)”, or pick different references.",
    )))
}

const CHECK_KEYS: [&str; 3] = ["pinion_bending", "wheel_bending", "pitch_contact"];
const CHECK_LABELS: [(&str, &str); 3] = [
    ("изгиб z₁", "bending z₁"),
    ("изгиб z₂", "bending z₂"),
    ("контакт", "contact"),
];

fn strength_status(status: &Status) -> (&'static str, &'static str, &'static str) {
    match status {
        Status::OutsideScope => (
            "outside_scope",
            tr("Вне метода", "Outside method"),
            tr(
                "Вне метода: нужны 20°, головка 1m, зазор 0,25m и нулевой боковой люфт модели.",
                "Outside the method: needs 20°, addendum 1m, clearance 0.25m, and zero model backlash.",
            ),
        ),
        Status::MissingTorque => (
            "missing_torque",
            tr("Задайте момент", "Set the torque"),
            tr("Задайте момент на шестерне.", "Set the torque on the pinion."),
        ),
        Status::MissingElasticData => (
            "missing_elastic_data",
            tr("Нужны E и ν", "E and ν needed"),
            tr(
                "Для контакта нужны E и ν обоих материалов.",
                "Contact needs E and ν of both materials.",
            ),
        ),
        Status::MissingLimits => (
            "missing_limits",
            tr("Задайте пределы", "Set the limits"),
            tr(
                "Напряжения рассчитаны; для сравнения задайте пределы.",
                "Stresses computed; set limits to compare.",
            ),
        ),
        Status::LimitExceeded => (
            "limit_exceeded",
            tr("Предел превышен", "Limit exceeded"),
            tr(
                "Введённый предел превышен (номинальная модель).",
                "The entered limit is exceeded (nominal model).",
            ),
        ),
        Status::WithinSuppliedLimits => (
            "within_supplied_limits",
            tr("В пределах (эскиз)", "Within limits (sketch)"),
            tr(
                "Номинальные напряжения в заданных пределах. Не допуск к работе.",
                "Nominal stresses within the given limits. Not a release for service.",
            ),
        ),
    }
}

fn format_stress(check: Option<&strength::Check>) -> String {
    let Some(check) = check else {
        return "—".into();
    };
    match check.limit_mpa {
        Some(limit) => trf!(
            "{:.1} / {:.1} МПа",
            "{:.1} / {:.1} MPa",
            check.stress_mpa,
            limit
        ),
        None => trf!("{:.1} МПа", "{:.1} MPa", check.stress_mpa),
    }
}

fn strength_report(study: &Study) -> Value {
    let assessment = &study.strength;
    let helical = study.helix.is_some();
    let check = |i: usize| {
        assessment.checks[i].as_ref().map(|c| {
            json!({
                "stress_mpa":c.stress_mpa, "limit_mpa":c.limit_mpa,
                "limit_over_stress":c.limit_over_stress, "nominal_torque_at_limit_nm":c.torque_at_limit_nm
            })
        })
    };
    let limit = |i: usize| {
        if helical {
            None
        } else {
            study.load_case.limits_mpa[i]
        }
    };
    json!({
        "status":strength_status(&assessment.status).0,
        "basis":if helical { "method_not_available_for_this_family" } else { "ideal_unmodified_spur_single_pair_full_face_load" },
        "bending_method":if helical { Value::Null } else { json!(strength::BENDING_METHOD) },
        "contact_method":if helical { Value::Null } else { json!(strength::CONTACT_METHOD) },
        "lewis_y":assessment.lewis_y,
        "inputs":{"elastic_gpa":study.load_case.elastic_gpa, "poisson":study.load_case.poisson,
            "limits_mpa":{"pinion_bending":limit(0), "wheel_bending":limit(1), "pitch_contact":limit(2)}},
        "checks":{"pinion_bending":check(0), "wheel_bending":check(1), "pitch_contact":check(2)},
        "governing_check":assessment.governing.map(|i| CHECK_KEYS[i]),
        "nominal_torque_at_first_limit_nm":assessment.governing.and_then(|i| assessment.checks[i].as_ref()?.torque_at_limit_nm),
        "material_mode": study.material_mode,
        "static_screen": static_report(study),
        "sources":if helical { Value::Null } else { json!({"bending":"Shigley, 8th ed., Eq. 14-2, Table 14-2; Example 14-1", "contact":"Shigley, 8th ed., Eqs. 14-11 to 14-14; Example 14-3; IIT Madras NPTEL, Spur Gear Design §8.3"}) }
    })
}

fn static_report(study: &Study) -> Value {
    let helical = study.helix.is_some();
    let report_material = |m: Material| {
        let p = m.resolved();
        // Keep the published catalog's source strings in the document report.
        json!({
            "grade_id": m.grade.map(|g| g.id), "condition": m.grade.map(|g| g.condition.0),
            "elastic_gpa": p.elastic_gpa, "poisson": p.poisson, "yield_mpa": p.yield_mpa,
            "applied_overrides": {"elastic_gpa":m.overrides.elastic_gpa,"poisson":m.overrides.poisson,"yield_mpa":m.overrides.yield_mpa},
            "sources": {"elastic":m.grade.map(|g| g.elastic_source.0),"yield":m.grade.map(|g| g.yield_source.0)}
        })
    };
    study.steel.map_or(Value::Null, |s| {
        json!({
            "method": if helical { Value::Null } else { json!(materials::STATIC_METHOD) }, "catalog": materials::CATALOG,
            "target_torque_reserve": s.target_reserve, "wheel_inherits_pinion": s.wheel_same,
            "materials": {"pinion": report_material(s.pair[0]), "wheel": report_material(s.pair[1])},
            "static_contact_supported": if helical { Value::Null } else { json!(materials::static_contact_supported(study.load_case.poisson)) },
            "torque_at_yield_nm": study.static_estimate.as_ref().map(|e| e.torque_at_yield_nm),
            "torque_with_reserve_nm": study.static_estimate.as_ref().map(|e| e.torque_with_reserve_nm),
            "actual_reserve": study.static_estimate.as_ref().map(|e| e.actual_reserve),
            "sources": {"contact_criterion":if helical { Value::Null } else { json!(materials::STATIC_CONTACT_SOURCE) }}
        })
    })
}

fn dialog_strength_status(study: &Study) -> (&'static str, &'static str) {
    if study.helix.is_some() {
        return (
            tr("Прочность не оценена", "Strength not assessed"),
            if study.input.torque.is_some() {
                tr(
                    "Доступны геометрия и номинальные силы. Метод прочности прямозубой пары здесь неприменим.",
                    "Geometry and nominal forces are available. The spur-pair strength method does not apply here.",
                )
            } else {
                tr(
                    "Без момента доступны только размеры и перекрытие. Метод прочности прямозубой пары здесь неприменим.",
                    "Without torque only dimensions and contact ratio are available. The spur-pair strength method does not apply here.",
                )
            },
        );
    }
    let (_, summary, hint) = strength_status(&study.strength.status);
    if study.steel.is_none() {
        return (summary, hint);
    }
    match study.strength.status {
        Status::MissingElasticData if study.material_mode == "catalog" => (
            tr("Выберите материал", "Select the material"),
            tr(
                "Выберите марку и состояние заготовок. Пока нет свойств обоих материалов, запас пары не рассчитан.",
                "Select the grade and condition of both blanks. Until both materials' properties are known, the pair reserve is not computed.",
            ),
        ),
        Status::MissingLimits
            if study
                .steel
                .is_some_and(|s| s.pair.iter().any(|m| m.resolved().yield_mpa.is_none())) =>
        {
            (
                tr("Нужна текучесть", "Yield strength needed"),
                tr(
                    "Укажите предел текучести обеих заготовок в режиме уточнения; без него запас пары не рассчитан.",
                    "Enter the yield strength of both blanks in refined mode; without it the pair reserve is not computed.",
                ),
            )
        }
        Status::MissingLimits if !materials::static_contact_supported(study.load_case.poisson) => (
            tr("Контакт: нет предела", "Contact: no limit"),
            tr(
                "Давление рассчитано. Автоматический критерий текучести контакта проверен только при ν=0,30 для обоих тел. Для другого ν можно задать обоснованные пределы вручную.",
                "Pressure computed. The automatic contact-yield criterion is checked only at ν=0.30 for both bodies. For other ν, substantiated limits can be entered manually.",
            ),
        ),
        Status::MissingLimits => (
            tr("Нужна текучесть", "Yield strength needed"),
            tr(
                "Укажите предел текучести обеих заготовок; без него запас пары не рассчитан.",
                "Enter the yield strength of both blanks; without it the pair reserve is not computed.",
            ),
        ),
        Status::LimitExceeded
            if study
                .static_estimate
                .as_ref()
                .is_some_and(|e| e.actual_reserve < 1.0) =>
        {
            (
                tr("Риск текучести", "Yield risk"),
                tr(
                    "Момент выше расчётного начала текучести в эскизной статической модели. Проверьте, что ограничивает пару, и пересчитайте геометрию или материал.",
                    "Torque exceeds the computed onset of yielding in the sketch static model. Check what limits the pair and recompute geometry or material.",
                ),
            )
        }
        Status::LimitExceeded => (
            tr("Мало запаса", "Low reserve"),
            tr(
                "Не достигнут выбранный запас по моменту хотя бы для одной проверки. Это статическая оценка, не расчёт ресурса.",
                "The selected torque reserve is not reached for at least one check. This is a static estimate, not a life calculation.",
            ),
        ),
        Status::WithinSuppliedLimits => (
            tr("В пределах (эскиз)", "Within limits (sketch)"),
            tr(
                "Выбранный запас по моменту достигнут только в эскизной статической модели. Не допуск к работе и не расчёт ресурса.",
                "The selected torque reserve is reached only in the sketch static model. Not a release for service and not a life calculation.",
            ),
        ),
        _ => (summary, hint),
    }
}

fn material_hint(m: Material) -> String {
    let p = m.resolved();
    let f = |x: Option<f64>| {
        x.map_or_else(|| tr("не задано", "not set").to_owned(), |x| x.to_string())
    };
    let (name, condition, elastic, limit) = m.grade.map_or(
        (
            tr("Марка не задана", "Grade not set"),
            tr("без пресета", "no preset"),
            tr("нет справочных данных", "no reference data"),
            tr("нет справочных данных", "no reference data"),
        ),
        materials::Grade::display_text,
    );
    let source = |overridden: bool, baseline: &'static str| -> &'static str {
        if overridden {
            tr("введено пользователем", "user-entered")
        } else {
            baseline
        }
    };
    trf!(
        "{name} · {condition}. E={} ГПа ({}); ν={} ({}); предел текучести={} МПа ({}). Справочные данные не заменяют паспорт заготовки.",
        "{name} · {condition}. E={} GPa ({}); ν={} ({}); yield strength={} MPa ({}). Reference data do not replace the blank certificate.",
        f(p.elastic_gpa),
        source(m.overrides.elastic_gpa.is_some(), elastic),
        f(p.poisson),
        source(m.overrides.poisson.is_some(), elastic),
        f(p.yield_mpa),
        source(m.overrides.yield_mpa.is_some(), limit)
    )
}

fn parse(work: &str, params: &str) -> Result<Value, PluginError> {
    if work != "spur" {
        return Err(field(invalid(
            "entry",
            tr("Неизвестная команда GearLab.", "Unknown GearLab command."),
        )));
    }
    let value: Value =
        serde_json::from_str(params).map_err(|e| PluginError::Trap(e.to_string()))?;
    if !value.is_object() {
        return Err(field(invalid(
            "params",
            tr(
                "Ожидается объект параметров.",
                "A parameter object is expected.",
            ),
        )));
    }
    Ok(value)
}

fn field(error: Invalid) -> PluginError {
    PluginError::InvalidInput(FieldFailure {
        field: error.field.into(),
        reason: error.message,
    })
}

fn host(id: &str, payload: Value) -> Result<Value, PluginError> {
    let reply = commands::run(id, &payload.to_string())?;
    serde_json::from_str(&reply).map_err(|e| PluginError::Trap(format!("{id}: {e}")))
}

fn compare(value: &Value, input: Input, kind: Kind, current: &Solved) -> String {
    let baseline = value["reference_module_mm"].as_f64().unwrap_or(2.0);
    if !(tooth_catalog::MIN_MODULE_MM..=tooth_catalog::MAX_MODULE_MM).contains(&baseline) {
        return tr(
            "Для сравнения укажите базовый модуль от 0,5 до 20 мм.",
            "For comparison, enter a baseline module from 0.5 to 20 mm.",
        )
        .into();
    }
    let Ok((previous, _)) = solve_pair(
        Input {
            module: baseline,
            ..input
        },
        kind,
    ) else {
        return tr(
            "Базовый модуль несовместим с выбранными ограничениями. Смените базу сравнения.",
            "The baseline module is incompatible with the selected constraints. Change the comparison baseline.",
        )
        .into();
    };
    if (baseline - input.module).abs() < 1e-9 {
        return tr(
            "Текущий модуль равен базовому. Измените модуль или базу, чтобы увидеть разницу.",
            "The current module equals the baseline. Change the module or the baseline to see the difference.",
        )
        .into();
    }
    match input.layout {
        Layout::Teeth(_, _) => trf!(
            "Числа зубьев фиксированы. Межосевое {:.3} → {:.3} мм; торцовое перекрытие {:.3} → {:.3}. Меньший диаметр при том же моменте означает большую силу на зубьях.",
            "Tooth counts are fixed. Center distance {:.3} → {:.3} mm; transverse contact ratio {:.3} → {:.3}. A smaller diameter at the same torque means more force on the teeth.",
            previous.center, current.center, previous.contact_ratio, current.contact_ratio
        ),
        Layout::FixedCenter { .. } => trf!(
            "Межосевое фиксировано. Зубья {}/{} → {}/{}; торцовое перекрытие {:.3} → {:.3}. Меньший модуль даёт более мелкий зуб. Большее перекрытие не доказывает, что пара выдержит больший момент: изгиб зуба и контакт проверяются отдельно.",
            "Center distance is fixed. Teeth {}/{} → {}/{}; transverse contact ratio {:.3} → {:.3}. A smaller module gives a finer tooth. Higher contact ratio does not prove the pair carries more torque: tooth bending and contact are checked separately.",
            previous.pinion.z,
            previous.wheel.z,
            current.pinion.z,
            current.wheel.z,
            previous.contact_ratio,
            current.contact_ratio
        ),
    }
}

impl dialog_provider::Guest for Configurator {
    fn update_fields(work: String, params: String) -> Result<String, PluginError> {
        i18n::update_fields(&work, &params, Self::update_family_fields)
    }
}

impl Configurator {
    fn update_family_fields(work: &str, params: &str) -> Result<String, PluginError> {
        if workflow::target(work).is_some() {
            return workflow::launcher_fields(params);
        }
        if work == "axis-tools" {
            return panel::axis_fields();
        }
        if epicyclic_cad::handles(work) {
            return workflow::hide_context(work, epicyclic_cad::fields(work, params)?);
        }
        if rack::handles(work) {
            return workflow::hide_context(work, rack::fields(work, params)?);
        }
        if reference::handles(work) {
            return workflow::hide_context(work, reference::fields(work, params)?);
        }
        let value = parse(work, params)?;
        let shaft_center = workflow::attached(&value)
            .then(|| attachment::resolve_datums(&value, 2).and_then(|datums| datums.shaft_center()));
        let result = match &shaft_center {
            Some(Ok(mm)) => calculate(&value, Some(*mm)).map_err(|e| e.message),
            Some(Err(error)) => Err(match error {
                PluginError::InvalidInput(failure) => failure.reason.clone(),
                _ => format!("{error:?}"),
            }),
            None => calculate(&value, None).map_err(|e| e.message),
        };
        let by_shafts = value["layout"] == "shafts";
        let mut patch = match result {
            Ok(study) => {
                let Study {
                    input,
                    design,
                    strength,
                    ..
                } = &study;
                let force = design.forces.as_ref().map_or_else(
                    || {
                        tr(
                            "Момент не задан. Силы и прочность не оценены.",
                            "Torque not set. Forces and strength not assessed.",
                        )
                        .to_owned()
                    },
                    |f| trf!("Ft={:.1} Н; Fr={:.1} Н; Ft/суммарная активная ширина={:.2} Н/мм. Это номинальные нагрузки, не распределение по фланкам.",
                        "Ft={:.1} N; Fr={:.1} N; Ft/total active width={:.2} N/mm. These are nominal loads, not the distribution along the flanks.",
                        f.tangential, f.radial, f.line_load),
                );
                let normal = if design.forces.is_none() {
                    (
                        "—".into(),
                        tr(
                            "Задайте момент, чтобы оценить силу по нормали к зубу.",
                            "Set the torque to estimate the normal force on the tooth.",
                        ),
                    )
                } else if let Some(force) = nominal_normal_force(design, study.helix.as_ref()) {
                    (
                        trf!("{force:.1} Н", "{force:.1} N"),
                        tr(
                            "Номинальная сила по нормали к рабочей поверхности зуба, без учёта трения. Это не сила на отдельную пару зубьев.",
                            "Nominal force normal to the working tooth surface, ignoring friction. It is not the force on a single tooth pair.",
                        ),
                    )
                } else {
                    (
                        tr("Не оценено", "Not assessed").into(),
                        tr(
                            "Для силы на каждом венце нужно знать, как между ними распределяется нагрузка.",
                            "The force on each rim requires knowing how the load splits between them.",
                        ),
                    )
                };
                let one_pair = design.contact_ratio.floor();
                let overlap = trf!(
                    "В идеальной геометрии {:.0} или {:.0} пары зубьев; большее число пар — {:.1} % цикла. Изменение числа пар не равно изменению запаса прочности.",
                    "In ideal geometry {:.0} or {:.0} tooth pairs; the higher pair count lasts {:.1} % of the cycle. A change in pair count does not equal a change in strength reserve.",
                    one_pair,
                    design.contact_ratio.ceil(),
                    100.0 * design.contact_ratio.fract()
                );
                let (contact_value, contact_hint) = study.helix.as_ref().map_or_else(
                    || (format!("{:.3}", design.contact_ratio), overlap),
                    |h| (
                        format!("εα {:.3} · εβ {:.3}", design.contact_ratio, h.overlap),
                        trf!("Геометрическое перекрытие: торцовое + осевое = {:.3}. Для шеврона — на одну половину, не сумма двух.",
                            "Geometric contact ratio: transverse + axial = {:.3}. For herringbone — per half, not the sum of two.",
                            h.total_per_mesh),
                    ),
                );
                let axial = study.helix.as_ref().map_or(("—".to_owned(), String::new()), |h| {
                    if input.torque.is_none() {
                        ("—".into(), tr("Задайте момент, чтобы оценить осевую силу.", "Set the torque to estimate the axial force.").into())
                    } else if let Some(force) = h.axial_force_abs_n {
                        (trf!("{force:.1} Н", "{force:.1} N"), tr("Модуль осевой силы Ft·tanβ. Направление зависит от руки зубьев и вращения; силы на сопряжённых колёсах противоположны.", "Axial force magnitude Ft·tanβ. Direction depends on the tooth hand and rotation; forces on the mating gears are opposite.").into())
                    } else {
                        (tr("Не оценено", "Not assessed").into(), tr("Венцы создают встречные осевые силы. Компенсация возможна при равной нагрузке, но её распределение не рассчитано.", "The rims produce opposing axial forces. Balancing is possible under equal load, but its distribution is not computed.").into())
                    }
                });
                let (summary, hint) = dialog_strength_status(&study);
                let material_hints = study.steel.map(|s| s.pair.map(material_hint));
                let geometry_hint = trf!(
                    "Межосевое a = {:.3} мм. Предпросмотр показывает те же зубья, что и построение, без сопряжений и записи в документ.",
                    "Center distance a = {:.3} mm. The preview shows the same teeth as the build, without joints and without writing to the document.",
                    design.center
                );
                let geometry_result = if by_shafts {
                    let summary = trf!(
                        "{:.3} мм | m={} мм | {}/{} | i={:.5}",
                        "{:.3} mm | m={} mm | {}/{} | i={:.5}",
                        design.center, input.module, design.pinion.z, design.wheel.z, design.ratio
                    );
                    // The native form renders the hint in place of its disabled text input.
                    json!({"value": summary, "hint": summary})
                } else {
                    json!({
                        "value": format!("{}/{} · i={:.3}", design.pinion.z, design.wheel.z, design.ratio),
                        "hint": geometry_hint
                    })
                };
                let width_coefficient = input.width / design.center;
                json!({
                    "geometry_result": geometry_result,
                    "center_result": {"value": trf!("{:.3} мм", "{:.3} mm", design.center)},
                    "pitch_diameters_result": {"value": trf!("{:.3} / {:.3} мм", "{:.3} / {:.3} mm", 2.0 * design.pinion.pitch, 2.0 * design.wheel.pitch)},
                    "transverse_result": {"value": study.helix.as_ref().map_or_else(|| "—".into(), |h| trf!("{:.3} мм / {:.3}°", "{:.3} mm / {:.3}°", h.module_t, design.alpha.to_degrees()))},
                    "contact_result": {"value": contact_value, "hint": contact_hint},
                    "total_contact_result": {"value": study.helix.as_ref().map_or_else(|| "—".into(), |h| format!("{:.3}", h.total_per_mesh)), "hint": if matches!(study.kind, Kind::DoubleHelical { .. }) { tr("Сумма торцового и осевого перекрытия на одном венце. Перекрытия двух венцов не складываются.", "Sum of transverse and axial contact ratio on one rim. The ratios of the two rims do not add.") } else { tr("Сумма торцового и осевого перекрытия одной пары колёс. Большее перекрытие само по себе не подтверждает прочность.", "Sum of transverse and axial contact ratio of one gear pair. A higher ratio by itself does not confirm strength.") }},
                    "reference_module_mm": {"hint": compare(&value, *input, study.kind, design)},
                    "load_result": {"value": design.forces.as_ref().map_or_else(|| tr("Момент не задан", "Torque not set").into(),
                        |f| trf!("Ft={:.1} Н", "Ft={:.1} N", f.tangential)), "hint": force},
                    "axial_result": {"value": axial.0, "hint": axial.1},
                    "radial_result": {"value": design.forces.as_ref().map_or_else(|| "—".into(), |f| trf!("{:.1} Н", "{:.1} N", f.radial))},
                    "normal_result": {"value": normal.0, "hint": normal.1},
                    "width_mm": {"hint": trf!("b/m = {:.2}; b/a = {width_coefficient:.3}. Для типовых редукторов см. ряд ГОСТ 2185-66, п. 4.", "b/m = {:.2}; b/a = {width_coefficient:.3}. For typical gearboxes see the GOST 2185-66 series, cl. 4.", input.width / input.module)},
                    "strength_status": {"value": summary, "hint": hint},
                    "material_pinion": {"hint": material_hints.as_ref().map_or(tr("Выберите марку и состояние заготовки.", "Select the blank grade and condition."), |h| h[0].as_str())},
                    "material_wheel": {"hint": material_hints.as_ref().map_or(tr("По умолчанию материал как у шестерни.", "By default the material matches the pinion."), |h| h[1].as_str())},
                    "pinion_bending_result": {"value": format_stress(strength.checks[0].as_ref())},
                    "wheel_bending_result": {"value": format_stress(strength.checks[1].as_ref())},
                    "contact_pressure_result": {"value": format_stress(strength.checks[2].as_ref())},
                    "strength_torque_result": {"value":strength.governing.and_then(|i| Some(trf!("{:.1} Н·м · {}", "{:.1} N·m · {}", strength.checks[i].as_ref()?.torque_at_limit_nm?, tr(CHECK_LABELS[i].0, CHECK_LABELS[i].1)))).unwrap_or_else(|| "—".into())},
                    "reserve_result": {"value":study.static_estimate.as_ref().zip(study.steel).map_or_else(|| "—".into(), |(e,s)| format!("{:.2}× / {:.2}×",e.actual_reserve,s.target_reserve))}
                })
            }
            Err(e) => json!({
                "geometry_result": {"value": tr("Несовместимо", "Incompatible"), "hint": e},
                "center_result": {"value": "—"},
                "pitch_diameters_result": {"value": "—"},
                "transverse_result": {"value": "—"},
                "contact_result": {"value": "—"},
                "total_contact_result": {"value": "—"},
                "reference_module_mm": {"hint": tr("Сравнение недоступно, пока текущая геометрия не сходится.", "Comparison unavailable until the current geometry converges.")},
                "load_result": {"value": "—", "hint": tr("Сначала исправьте геометрию или входные данные.", "Fix the geometry or input data first.")},
                "axial_result": {"value": "—"},
                "radial_result": {"value": "—"},
                "normal_result": {"value": "—"},
                "strength_status": {"value": tr("Проверьте ввод", "Check the input"), "hint": tr("Исправьте входные данные, чтобы пересчитать прочность.", "Fix the input data to recompute strength.")},
                "material_pinion": {"hint": tr("Исправьте входные данные, чтобы пересчитать свойства.", "Fix the input data to recompute properties.")},
                "material_wheel": {"hint": tr("Исправьте входные данные, чтобы пересчитать свойства.", "Fix the input data to recompute properties.")},
                "pinion_bending_result": {"value": "—"},
                "wheel_bending_result": {"value": "—"},
                "contact_pressure_result": {"value": "—"},
                "strength_torque_result": {"value": "—"},
                "reserve_result": {"value": "—"}
            }),
        };
        if let Some(center) = &shaft_center {
            patch["attachment_picks"]["hint"] = json!(attachment::cylindrical_feedback(&value, center));
        }
        if by_shafts {
            for row in tooth_catalog::MODULE_ROWS {
                patch[row.field]["visible"] = json!(false);
            }
        }
        let legacy_manual_present = [
            "pinion_e_gpa",
            "wheel_e_gpa",
            "pinion_poisson",
            "wheel_poisson",
            "pinion_bending_limit_mpa",
            "wheel_bending_limit_mpa",
            "pair_contact_limit_mpa",
        ]
        .iter()
        .any(|key| value.get(key).is_some_and(|v| v.as_f64() != Some(0.0)));
        if value.get("material_mode").is_none() && !legacy_manual_present {
            patch["material_mode"] = json!({"value":"catalog"});
        }
        patch["axis_binding"] = json!({"visible":false});
        if value.get("axis_binding").is_some_and(|raw| raw != "") {
            patch["layout"] = json!({"enabled":false});
            patch["center_mm"] = json!({"enabled":false,"hint":tr("Расстояние измерено между выбранными осями; первая опора — шестерня, вторая — колесо.","Distance measured between the selected axes; the first support is the pinion, the second the wheel.")});
        }
        workflow::hide_context(work, patch.to_string())
    }
}

fn outline(g: Gear, alpha: f64, at: f64, phase: f64) -> Vec<[f64; 2]> {
    const FLANK_SEGMENTS: u32 = 6;
    let mut points = Vec::new();
    let start = g.root.max(g.base);
    let root_offset = g.half_angle(start, alpha);
    let angle = |index: u32| phase + TAU * f64::from(index) / f64::from(g.z);
    let polar = |radius: f64, angle: f64| [at + radius * angle.cos(), radius * angle.sin()];
    let sample =
        |index: u32| start + (g.tip - start) * f64::from(index) / f64::from(FLANK_SEGMENTS);
    for tooth in 0..g.z {
        let mid = angle(tooth);
        if g.root < g.base {
            points.push(polar(g.root, mid - root_offset));
        }
        for j in 0..=FLANK_SEGMENTS {
            let r = sample(j);
            points.push(polar(r, mid - g.half_angle(r, alpha)));
        }
        points.push(polar(g.tip, mid));
        for j in (0..=FLANK_SEGMENTS).rev() {
            let r = sample(j);
            points.push(polar(r, mid + g.half_angle(r, alpha)));
        }
        if g.root < g.base {
            points.push(polar(g.root, mid + root_offset));
        }
        points.push(polar(g.root, mid + PI / f64::from(g.z)));
    }
    points
}

fn profile_section(
    name: &str,
    gear: Gear,
    alpha: f64,
    x: f64,
    z: f64,
    phase: f64,
) -> Result<(), PluginError> {
    host(
        "sketch.create",
        json!({"plane":"XY","offset":z,"name":name}),
    )?;
    host(
        "sketch.line",
        json!({"points":outline(gear,alpha,x,phase),"closed":true,"connect":false}),
    )?;
    host("sketch.finish", json!({}))?;
    Ok(())
}

fn model_body(
    role: &str,
    gear: Gear,
    design: &Solved,
    x: f64,
    phase: f64,
    width: f64,
) -> Result<(), PluginError> {
    let profile = format!("{role} outline");
    profile_section(&profile, gear, design.alpha, x, 0.0, phase)?;
    host(
        "solid.extrude",
        json!({"sketch":profile,"distance":width,"operation":"new",
        "name":format!("{role} draft"),"body_name":role}),
    )?;
    Ok(())
}

fn model_helix(
    role: &str,
    gear: Gear,
    alpha: f64,
    phase: f64,
    sections: [Option<cylindrical::Section>; 2],
    gap: Option<f64>,
    progress: &Progress,
) -> Result<(), PluginError> {
    let relief = gap.filter(|g| *g > 0.0).map(|_| 0.95 * gear.root);
    let count = cylindrical::stage_count(sections[1].is_some(), relief.is_some());
    let mut completed = 0;
    cylindrical::twisted_outline(
        role, &outline(gear, alpha, 0.0, phase), None, sections, relief, |label| {
            let done = progress.done * count + completed;
            let total = progress.total * count;
            let part = if role == "Pinion" {
                tr("шестерня", "pinion")
            } else {
                tr("колесо", "wheel")
            };
            crate::craft::plugin::control::progress(
                f32::from(done) / f32::from(total),
                &format!("{}% · {part}: {label}", 100 * done / total),
            );
            completed += 1;
        },
    )
}

fn model_member(
    role: &str,
    study: &Study,
    index: usize,
    progress: &Progress,
) -> Result<(), PluginError> {
    let gear = if index == 0 {
        study.design.pinion
    } else {
        study.design.wheel
    };
    if let Some(helix) = &study.helix {
        model_helix(
            role,
            gear,
            study.design.alpha,
            0.0,
            helix.sections[index],
            helix.gap_mm,
            progress,
        )
    } else {
        model_body(role, gear, &study.design, 0.0, 0.0, study.input.width)
    }
}

fn validate_axis_target() -> Result<(), PluginError> {
    let tree = host("component.list", json!({"compact":true,"bodies":true}))?;
    if tree["active"].as_u64() != Some(0) {
        return Err(field(invalid(
            "document",
            tr(
                "Перед привязкой активируйте корень модели: передача добавляется в существующий документ без изменения других компонентов.",
                "Activate the model root before attaching: the pair is added to the existing document without changing other components.",
            ),
        )));
    }
    if !tree["pending_moves"].as_array().is_some_and(Vec::is_empty) {
        return Err(field(invalid(
            "document",
            tr(
                "В документе есть незафиксированные перемещения компонентов. Завершите или отмените их перед привязкой.",
                "The document has uncommitted component moves. Finish or cancel them before attaching.",
            ),
        )));
    }
    let collides =
        |name: &str| name.eq_ignore_ascii_case("pinion") || name.eq_ignore_ascii_case("wheel");
    if tree["components"].as_array().is_some_and(|components| {
        components.iter().any(|component| {
            component["name"].as_str().is_some_and(collides)
                || component["bodies"].as_array().is_some_and(|bodies| {
                    bodies
                        .iter()
                        .any(|body| body.as_str().is_some_and(collides))
                })
        })
    }) {
        return Err(field(invalid(
            "document",
            tr(
                "В документе уже есть компонент или тело Pinion/Wheel. GearLab не заменяет существующую геометрию.",
                "The document already has a Pinion/Wheel component or body. GearLab does not replace existing geometry.",
            ),
        )));
    }
    let stored = host("storage.get", json!({}))?;
    if !stored["document"].is_null() {
        return Err(field(invalid(
            "document",
            tr(
                "В документе уже сохранена пара GearLab. Используйте новый документ: вторая пара не заменяет сохранённую.",
                "A GearLab pair is already saved in the document. Use a new document: a second pair does not replace the saved one.",
            ),
        )));
    }
    Ok(())
}

fn blank_document(doc: &Value) -> bool {
    doc["dirty"].as_bool() == Some(false)
        && ["bodies", "timeline", "sketches", "params"]
            .iter()
            .all(|key| doc[*key].as_array().is_some_and(Vec::is_empty))
}

fn require_blank_document() -> Result<(), PluginError> {
    let doc = host(
        "document.inspect",
        json!({"bodies":"names","timeline":"summary"}),
    )?;
    if !blank_document(&doc) {
        return Err(field(invalid(
            "document",
            tr(
                "Для черновика пары откройте новый пустой документ.",
                "Open a new empty document for the pair draft.",
            ),
        )));
    }
    Ok(())
}

fn move_placed_occurrence(occurrence: u64, matrix: axes::Matrix) -> Result<(), PluginError> {
    let reply = host(
        "occurrence.move",
        json!({"occurrence":occurrence,"space":"world","to_matrix":matrix}),
    )?;
    let warned = reply
        .get("warning")
        .is_some_and(|warning| !warning.is_null());
    if reply["pending"].as_bool() != Some(false)
        || reply["reverted"].as_bool() == Some(true)
        || warned
        || !axes::transform_matches(matrix, &reply["transform"])
    {
        return Err(PluginError::Trap(format!(
            "axis placement was not accepted exactly: {reply}"
        )));
    }
    Ok(())
}

fn frame_of_placement(
    placement: Option<axes::Matrix>,
    default_center: [f64; 3],
) -> ([f64; 3], [f64; 3]) {
    placement.map_or((default_center, [0.0, 0.0, 1.0]), |m| {
        ([m[0][3], m[1][3], m[2][3]], [m[0][2], m[1][2], m[2][2]])
    })
}

fn require_clean_joint(reply: &Value, what: &str) -> Result<(), PluginError> {
    if reply["errors"].as_array().is_some_and(Vec::is_empty)
        && reply["conflicts"].as_array().is_some_and(Vec::is_empty)
    {
        Ok(())
    } else {
        Err(PluginError::Trap(format!(
            "{what} was created with errors or conflicts: {reply}"
        )))
    }
}

fn make_motion_link(
    pinion: (&str, u64, [f64; 3], [f64; 3]),
    wheel: (&str, u64, [f64; 3], [f64; 3]),
    pitch_radii: [f64; 2],
    reverse: bool,
    parents: [u64; 2],
) -> Result<(), PluginError> {
    let (pinion_name, pinion_occurrence, pinion_center, pinion_axis) = pinion;
    let (wheel_name, wheel_occurrence, wheel_center, wheel_axis) = wheel;
    let [ra, rb] = pitch_radii;
    let shaft = |name: &str, parent, occurrence, center, axis| {
        host(
            "joint.as_built",
            json!({"type":"revolute","name":name,"a":parent,"b":occurrence,
                "at":{"occurrence":occurrence,"point":center,"z":axis},"quiet":true}),
        )
    };
    let pinion_joint = shaft(pinion_name, parents[0], pinion_occurrence, pinion_center, pinion_axis)?;
    require_clean_joint(&pinion_joint, &format!("{pinion_name} joint"))?;
    let wheel_joint = shaft(wheel_name, parents[1], wheel_occurrence, wheel_center, wheel_axis)?;
    require_clean_joint(&wheel_joint, &format!("{wheel_name} joint"))?;
    let pinion_joint = pinion_joint["joint"]
        .as_u64()
        .ok_or_else(|| PluginError::Trap(format!("{pinion_name} joint has no id")))?;
    let wheel_joint = wheel_joint["joint"]
        .as_u64()
        .ok_or_else(|| PluginError::Trap(format!("{wheel_name} joint has no id")))?;
    let link = host(
        "joint.gear",
        json!({"a":pinion_joint,"b":wheel_joint,
            "ra":ra,"rb":rb,"reverse":reverse,"quiet":true}),
    )?;
    require_clean_joint(&link, "Gear motion link")?;
    let expected = if reverse { ra / rb } else { -ra / rb };
    if !link["ratio"]
        .as_f64()
        .is_some_and(|ratio| (ratio - expected).abs() <= 1e-9)
    {
        return Err(PluginError::Trap(format!(
            "gear motion link ratio differs from the pitch radii: {link}"
        )));
    }
    Ok(())
}

fn model_kinematics(
    pinion: (u64, [f64; 3], [f64; 3]),
    wheel: (u64, [f64; 3], [f64; 3]),
    pitch_radii: [f64; 2],
    parents: [u64; 2],
) -> Result<(), PluginError> {
    let (pinion_occurrence, pinion_center, pinion_axis) = pinion;
    let (wheel_occurrence, wheel_center, wheel_axis) = wheel;
    make_motion_link(
        (
            "Pinion shaft",
            pinion_occurrence,
            pinion_center,
            pinion_axis,
        ),
        ("Wheel shaft", wheel_occurrence, wheel_center, wheel_axis),
        pitch_radii,
        false,
        parents,
    )
}

fn model_components(
    study: &Study,
    phase: f64,
    placement: Option<[axes::Matrix; 2]>,
    skip_joints: bool,
    attachment: Option<&attachment::Attachment>,
    progress: &mut Progress,
) -> Result<(), PluginError> {
    let pinion = host(
        "component.create",
        json!({"name":"Pinion","parent":0,"activate":true,"grounded":false}),
    )?;
    model_member("Pinion", study, 0, progress)?;
    progress.complete(tr("колесо", "wheel"));
    let wheel = host(
        "component.create",
        json!({"name":"Wheel","parent":0,"activate":true,"grounded":false}),
    )?;
    let pinion_occurrence = pinion["occurrence"]
        .as_u64()
        .ok_or_else(|| PluginError::Trap("Pinion component has no occurrence".into()))?;
    let wheel_occurrence = wheel["occurrence"]
        .as_u64()
        .ok_or_else(|| PluginError::Trap("Wheel component has no occurrence".into()))?;
    model_member("Wheel", study, 1, progress)?;
    progress.complete(tr("компоновка", "layout"));
    host("component.activate", json!({"component":0}))?;
    if let Some(matrices) = placement {
        move_placed_occurrence(pinion_occurrence, matrices[0])?;
        move_placed_occurrence(wheel_occurrence, matrices[1])?;
    } else {
        let (sin, cos) = phase.sin_cos();
        host(
            "occurrence.move",
            json!({"occurrence":wheel_occurrence,"to_matrix":[[cos,-sin,0.0,study.design.center],[sin,cos,0.0,0.0],[0.0,0.0,1.0,0.0]]}),
        )?;
    }
    progress.complete(if skip_joints {
        tr("проверка", "check")
    } else {
        tr("связи", "joints")
    });
    if skip_joints {
        return Ok(());
    }
    {
        let (pinion_center, pinion_axis) =
            frame_of_placement(placement.map(|m| m[0]), [0.0, 0.0, 0.0]);
        let (wheel_center, wheel_axis) =
            frame_of_placement(placement.map(|m| m[1]), [study.design.center, 0.0, 0.0]);
        model_kinematics(
            (pinion_occurrence, pinion_center, pinion_axis),
            (wheel_occurrence, wheel_center, wheel_axis),
            [study.design.pinion.pitch, study.design.wheel.pitch],
            workflow::parents(attachment)?,
        )?;
    }
    Ok(())
}

fn insert_axis_placement(data: &mut Value, placement: &Option<[axes::Matrix; 2]>) {
    if let Some(matrices) = placement {
        data["axis_placement"] = json!({"mode":"parallel_axes_at_build","pinion_matrix":matrices[0],"wheel_matrix":matrices[1]});
    }
}

fn closed_pair_valid(measured: &Value) -> bool {
    let Some(bodies) = measured["bodies"].as_array() else {
        return false;
    };
    bodies.len() == 2
        && ["Pinion", "Wheel"].iter().all(|name| {
            bodies.iter().any(|body| {
                body["name"].as_str() == Some(*name)
                    && body["closed"].as_bool() == Some(true)
                    && body["volume_mm3"]
                        .as_f64()
                        .is_some_and(|v| v.is_finite() && v > 0.0)
            })
        })
}

fn report(v: &Value, study: &Study) -> Value {
    let input = study.input;
    let d = &study.design;
    let gear = |g: Gear| {
        json!({"teeth":g.z, "pitch_diameter_mm":2.0*g.pitch,
        "tip_diameter_mm":2.0*g.tip,"root_diameter_mm":2.0*g.root,"base_diameter_mm":2.0*g.base})
    };
    let report_type = match study.kind {
        Kind::Spur => "external_spur_pair",
        Kind::Helical { .. } => "external_helical_pair",
        Kind::DoubleHelical { gap_mm: 0.0, .. } => "external_herringbone_pair",
        Kind::DoubleHelical { .. } => "external_double_helical_pair",
    };
    let helix_report = study.helix.as_ref().map_or(Value::Null, |h| {
        let sections: Vec<Vec<Value>> = h
            .sections
            .iter()
            .map(|member| {
                member
                    .iter()
                    .map(|section| {
                        section.map_or(Value::Null, |s| {
                            json!({"start_mm":s.start_mm,"length_mm":s.length_mm,"phase_rad":s.phase_rad,"turn_deg":s.turn_deg})
                        })
                    })
                    .collect()
            })
            .collect();
        json!({"method":cylindrical::HELICAL_METHOD,"beta_deg":h.beta_deg,"pinion_hand_at_z0":if h.hand>0.0 {"right"}else{"left"},"module_t_mm":h.module_t,"pressure_angle_t_deg":d.alpha.to_degrees(),"center_gap_mm":h.gap_mm,"overlap_per_mesh":h.overlap,"total_contact_ratio_per_mesh":h.total_per_mesh,"axial_force_abs_n":h.axial_force_abs_n,"sections":sections})
    });
    json!({
        "format":1, "type":report_type, "status":"geometry_draft_not_rated",
        "profile":v["profile"].as_str().unwrap_or("iso53"), "module_source":v["series"].as_str().unwrap_or("iso"),
        "module_mm":input.module, "center_mm":d.center, "ratio":d.ratio, "contact_ratio":d.contact_ratio,
        "pressure_angle_deg":input.angle_deg, "addendum_coeff":input.addendum, "clearance_coeff":input.clearance,
        "width_mm":input.width, "nominal_backlash_mm":input.backlash, "pinion":gear(d.pinion), "wheel":gear(d.wheel),
        "pinion_torque_nm":input.torque,
        "nominal_load":d.forces.as_ref().map(|f| json!({"tangential_n":f.tangential,"radial_n":f.radial,"normal_n":nominal_normal_force(d, study.helix.as_ref()),"n_per_mm":f.line_load})),
        "helix": helix_report,
        "strength": strength_report(study),
        "standards": standards::cylindrical(input.width, d.center),
        "rated":false
    })
}

impl entry::Guest for Configurator {
    fn execute(work: String, params: String) -> Result<String, PluginError> {
        i18n::execute(&work, &params, Self::run_family)
    }
}

impl Configurator {
    fn run_family(work: &str, params: &str) -> Result<String, PluginError> {
        if work == "open-player" { return playback::open(); }
        if work == "capture-datums" {
            return Ok(attachment::capture_context()?.to_string());
        }
        if let Some(target) = workflow::target(work) {
            return workflow::open(target, params);
        }
        if rack::handles(work) {
            return rack::run(work, params);
        }
        if epicyclic_cad::handles(work) {
            return epicyclic_cad::run(work, params);
        }
        if reference::handles(work) {
            return reference::run(work, params);
        }
        if work != "spur" {
            if serde_json::from_str::<Value>(params).is_ok_and(|v| manufacture::enabled(&v)) {
                return Err(manufacture::unsupported());
            }
            return panel::run(work, params);
        }
        let v = parse(work, params)?;
        workflow::validate(&v)?;
        let datums = workflow::attached(&v)
            .then(|| attachment::resolve_datums(&v, 2))
            .transpose()?;
        let shaft_center = datums.as_ref().map(attachment::ResolvedDatums::shaft_center).transpose()?;
        let study = calculate(&v, shaft_center).map_err(field)?;
        let design = &study.design;
        let preview = preview::active()?;
        let phase = PI - PI / f64::from(design.wheel.z);
        let legacy = if let Some(b) = binding(&v).map_err(field)? {
            b.check_revision(&design_token()?).map_err(field)?;
            validate_axis_target()?;
            Some(b.parallel().map_err(field)?.matrices(phase))
        } else {
            workflow::guard(&v, &["Pinion", "Wheel"], preview)?;
            None
        };
        let z = [0., 0., 1.];
        let shafts = [
            attachment::Shaft { point: [0.; 3], axis: z },
            attachment::Shaft { point: [design.center, 0., 0.], axis: z },
        ];
        let att = if let Some(datums) = datums {
            Some(datums.bind_seated(&v, &shafts, &[Some([0., study.input.width]); 2])?)
        } else { None };
        let manufacturing = att.as_ref()
            .map(|att| manufacture::target(&v, att, &[Some("Pinion"), Some("Wheel")]))
            .transpose()?
            .flatten();
        let placement = att.as_ref().map(|frame| {
            let (s, c) = phase.sin_cos();
            [frame.pose(attachment::IDENTITY), frame.pose([
                [c, -s, 0., design.center], [s, c, 0., 0.], [0., 0., 1., 0.],
            ])]
        }).or(legacy);
        let mut data = report(&v, &study);
        insert_axis_placement(&mut data, &legacy);
        if workflow::parts(&v) || att.is_some() {
            data["build_mode"] = v["build_mode"].clone();
        }
        if preview && let Some(target) = manufacturing.as_ref() {
            return Ok(manufacture::preview_report(target, data));
        }
        let mut progress = Progress::new(4, tr("шестерня", "pinion"));
        model_components(
            &study, phase, placement, preview || workflow::parts(&v) || manufacturing.is_some(),
            att.as_ref(), &mut progress,
        )?;
        if let Some(target) = manufacturing.as_ref() {
            return manufacture::finish(target, data, &mut progress, preview);
        }
        if preview {
            return preview::finish(data, &mut progress);
        }
        let measured = if placement.is_some() {
            host("inspect.measure", json!({"bodies":["Pinion","Wheel"]}))?
        } else {
            host("inspect.measure", json!({}))?
        };
        if !closed_pair_valid(&measured) {
            return Err(PluginError::Trap(format!(
                "gear pair draft did not produce exactly two closed positive-volume bodies: {measured}"
            )));
        }
        if att.is_some() {
            data["motion_study"] = attachment::study("Pinion shaft", 360.)?;
        }
        host("view.fit", json!({}))?;
        host("storage.set", json!({"document":data}))?;
        progress.complete(tr("готово", "done"));
        data["preview"] = json!(false);
        Ok(data.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Lang;
    use crate::spur::with_lang;

    fn calculate(value: &Value) -> Result<Study, Invalid> {
        super::calculate(value, None)
    }

    #[test]
    fn shaft_layout_uses_current_distance_and_preserves_manual_module() {
        let mut params = json!({
            "build_mode":"attached", "layout":"shafts", "center_mm":72,
            "target_ratio":1.94, "standard_module":"2", "with_load":true, "torque_nm":3
        });
        let study = super::calculate(&params, Some(50.)).unwrap();
        assert_eq!(study.input.torque, Some(3.));
        assert_eq!(study.design.center, 50.);
        assert_eq!(study.input.module, 1.);
        assert_eq!((study.design.pinion.z, study.design.wheel.z), (34, 66));

        params["layout"] = json!("center");
        let wrong_distance = super::calculate(&params, Some(50.)).err().unwrap();
        assert_eq!(wrong_distance.field, "center_mm");
        params["center_mm"] = json!(50);
        let manual_failure = with_lang(Lang::En, || {
            super::calculate(&params, Some(50.)).err().unwrap()
        });
        assert!(manual_failure.message.contains("17/33"));
        assert!(manual_failure.message.contains("undercut"));
        assert!(manual_failure.message.contains("By selected shafts (auto module)"));

        params["layout"] = json!("shafts");
        params["series"] = json!("custom");
        params["custom_module_mm"] = json!(2);
        assert!(super::calculate(&params, Some(50.)).is_err());
        params["custom_module_mm"] = json!(1);
        assert_eq!(super::calculate(&params, Some(50.)).unwrap().input.module, 1.);
    }

    fn calculation_fields(entry: &str, params: &str, lang: Lang) -> Value {
        with_lang(lang, || {
            let raw = match entry {
                "spur" => <Configurator as dialog_provider::Guest>::update_fields(
                    entry.into(),
                    params.into(),
                ),
                "bevel-family" | "worm-family" => reference::fields(entry, params),
                "rack-pinion" => rack::fields(entry, params),
                "planetary-draft" | "cycloidal-draft" => {
                    epicyclic_cad::fields_with_inspection(entry, params, || {
                        Ok(
                            json!({"dirty":false,"bodies":[],"timeline":[],"sketches":[],"params":[]}),
                        )
                    })
                }
                _ => panic!("unexpected family {entry}"),
            };
            serde_json::from_str(&raw.unwrap()).unwrap()
        })
    }

    #[test]
    fn english_calculation_forms_show_results_and_specific_failures_in_every_family() {
        let cases = [
            (
                "spur",
                "center_result",
                "{}",
                ["72.000 мм", "72.000 mm"],
                "geometry_result",
                r#"{"transmission_type":"helical","layout":"center","center_mm":72}"#,
                "Incompatible",
                "72.36408853 mm",
            ),
            (
                "bevel-family",
                "reference_result",
                "{}",
                ["R=67.082 мм", "R=67.082 mm"],
                "reference_result",
                r#"{"face_width_mm":40}"#,
                "Check the input",
                "R = 67.082 mm",
            ),
            (
                "worm-family",
                "reference_result",
                "{}",
                ["a=67.000 мм", "a=67.000 mm"],
                "reference_result",
                r#"{"worm_length_mm":5}"#,
                "3D unavailable",
                "Increase the length or reduce the rim width",
            ),
            (
                "rack-pinion",
                "stroke_result",
                "{}",
                ["-59.61 … 59.61 мм", "-59.61 … 59.61 mm"],
                "rack_result",
                r#"{"pinion_teeth":12}"#,
                "Check the input",
                "at least 18 teeth",
            ),
            (
                "planetary-draft",
                "reference_result",
                "{}",
                ["i=4.000 · zк=72", "i=4.000 · zr=72"],
                "reference_result",
                r#"{"planet_count":5}"#,
                "Check the input",
                "choose a planet count",
            ),
            (
                "cycloidal-draft",
                "reference_result",
                r#"{"stator_style":"housing"}"#,
                ["i=11 · 11 выступов", "i=11 · 11 lobes"],
                "reference_result",
                r#"{"eccentricity_mm":4}"#,
                "Check the input",
                "so N·e < R",
            ),
        ];
        for (entry, field, good, [expected_ru, expected_en], invalid_field, bad, status, reason) in
            cases
        {
            let ru = calculation_fields(entry, good, Lang::Ru);
            assert_eq!(ru[field]["value"], expected_ru, "{entry}");
            let en = calculation_fields(entry, good, Lang::En);
            assert_eq!(en[field]["value"], expected_en, "{entry}");
            let error = calculation_fields(entry, bad, Lang::En);
            assert_eq!(error[invalid_field]["value"], status, "{entry}");
            assert!(
                error[invalid_field]["hint"]
                    .as_str()
                    .unwrap()
                    .contains(reason),
                "{entry}: {error}"
            );

            for mut patch in [en, error] {
                patch.as_object_mut().unwrap().remove("attachment_picks");
                assert!(
                    !patch
                        .to_string()
                        .chars()
                        .any(|c| ('\u{0400}'..='\u{052f}').contains(&c)),
                    "{entry}: {patch}"
                );
            }
        }
    }

    #[test]
    fn english_material_hint_keeps_strength_values_and_saved_report() {
        let params = json!({"with_load":true,"torque_nm":30,"material_pinion":"steel45_n"});
        let raw = params.to_string();
        let ru = calculation_fields("spur", &raw, Lang::Ru);
        let en = calculation_fields("spur", &raw, Lang::En);
        assert_eq!(en["reserve_result"], ru["reserve_result"]);
        assert_eq!(en["strength_status"]["value"], "Yield risk");
        let hint = en["material_pinion"]["hint"].as_str().unwrap();
        assert!(
            hint.starts_with("Steel 45 · normalized specimen. E=206 GPa"),
            "{hint}"
        );
        assert!(
            hint.contains("yield strength=355 MPa (GOST 1050-2013"),
            "{hint}"
        );
        assert_eq!(
            with_lang(Lang::Ru, || report(&params, &calculate(&params).unwrap())),
            with_lang(Lang::En, || report(&params, &calculate(&params).unwrap())),
        );
    }

    #[test]
    fn dialog_material_screen_updates_readonly_fields() {
        let patch: Value = serde_json::from_str(
            &<Configurator as dialog_provider::Guest>::update_fields(
                "spur".into(),
                json!({"with_load":true,"torque_nm":30,"material_pinion":"steel45_n"}).to_string(),
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(patch["strength_status"]["value"], "Риск текучести");
        assert_eq!(patch["reserve_result"]["value"], "0.40× / 2.00×");
        assert!(
            patch["material_pinion"]["hint"]
                .as_str()
                .unwrap()
                .contains("ГОСТ 1050-2013")
        );

        let patch: Value = serde_json::from_str(
            &<Configurator as dialog_provider::Guest>::update_fields(
                "spur".into(),
                json!({"with_load":true,"torque_nm":30,"material_pinion":"steel45_n","pinion_teeth":12})
                    .to_string(),
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(patch["reserve_result"]["value"], "—");
    }

    #[test]
    fn dialog_displays_the_same_dimensions_and_load_as_the_report() {
        for (kind, total, radial, axial, normal) in [
            ("spur", "—", "455.0 Н", "—", "1330.2 Н"),
            ("helical", "2.081", "455.0 Н", "427.5 Н", "1330.2 Н"),
            (
                "double_helical",
                "1.754",
                "455.0 Н",
                "Не оценено",
                "Не оценено",
            ),
        ] {
            let params = json!({"transmission_type":kind,"with_load":true,"torque_nm":30,"material_pinion":"steel45_n"});
            let patch: Value = serde_json::from_str(
                &<Configurator as dialog_provider::Guest>::update_fields(
                    "spur".into(),
                    params.to_string(),
                )
                .unwrap(),
            )
            .unwrap();
            assert_eq!(patch["total_contact_result"]["value"], total);
            assert_eq!(patch["radial_result"]["value"], radial);
            assert_eq!(patch["axial_result"]["value"], axial);
            assert_eq!(patch["normal_result"]["value"], normal);
            let data = report(&params, &calculate(&params).unwrap());
            if kind == "spur" {
                assert_eq!(
                    patch["pitch_diameters_result"]["value"],
                    "48.000 / 96.000 мм"
                );
                assert_eq!(patch["transverse_result"]["value"], "—");
            } else {
                assert_eq!(
                    patch["pitch_diameters_result"]["value"],
                    "51.081 / 102.161 мм"
                );
                assert_eq!(patch["transverse_result"]["value"], "2.128 мм / 21.173°");
                assert_eq!(patch["strength_status"]["value"], "Прочность не оценена");
                assert_eq!(data["strength"]["status"], "outside_scope");
            }
            if kind == "double_helical" {
                assert!(data["nominal_load"]["normal_n"].is_null());
            } else {
                assert!(
                    (data["nominal_load"]["normal_n"].as_f64().unwrap() - 1330.22221559489).abs()
                        < 1e-9
                );
            }
        }
    }

    #[test]
    fn invalid_helical_inputs_clear_the_dialog_results() {
        for (params, field_name) in [
            (
                json!({"transmission_type":"helical","helix_angle_deg":0}),
                "helix_angle_deg",
            ),
            (
                json!({"transmission_type":"helical","pinion_hand":"same"}),
                "pinion_hand",
            ),
            (
                json!({"transmission_type":"helical","layout":"center","center_mm":72}),
                "center_mm",
            ),
            (
                json!({"transmission_type":"double_helical","width_mm":10,"center_gap_mm":9}),
                "center_gap_mm",
            ),
        ] {
            let Err(err) = calculate(&params) else {
                panic!("invalid input accepted: {params}");
            };
            assert_eq!(err.field, field_name);
            let patch: Value = serde_json::from_str(
                &<Configurator as dialog_provider::Guest>::update_fields(
                    "spur".into(),
                    params.to_string(),
                )
                .unwrap(),
            )
            .unwrap();
            for key in [
                "pitch_diameters_result",
                "transverse_result",
                "total_contact_result",
                "radial_result",
                "normal_result",
            ] {
                assert_eq!(patch[key]["value"], "—", "{key}");
            }
        }
    }

    #[test]
    fn catalog_profiles_change_cylindrical_geometry_and_report_source() {
        let base = calculate(&json!({})).unwrap();
        let full25 = calculate(&json!({"profile":"project25full"})).unwrap();
        assert!(full25.design.pinion.base < base.design.pinion.base);
        assert!((full25.design.pinion.tip - base.design.pinion.tip).abs() < 1e-12);
        let stub = calculate(&json!({"profile":"project20stub"})).unwrap();
        assert!(stub.design.pinion.tip < base.design.pinion.tip);
        assert!(stub.design.pinion.root > base.design.pinion.root);
        let params = json!({"series":"din2","din2_module":"2.75","profile":"project25full"});
        let study = calculate(&params).unwrap();
        assert!((study.input.module - 2.75).abs() < 1e-12);
        assert_eq!((study.input.angle_deg, study.input.addendum, study.input.clearance), (25.0, 1.0, 0.25));
        let data = report(&params, &study);
        assert_eq!(data["module_source"], "din2");
        assert_eq!(data["profile"], "project25full");
        assert!((data["module_mm"].as_f64().unwrap() - 2.75).abs() < 1e-12);
    }

    #[test]
    fn extended_module_bounds_apply_to_cylindrical_input() {
        for (series, field, value) in [
            ("gost", "standard_module", "20"),
            ("din", "standard_module", "1"),
            ("gost1_small", "gost_module", "0.5"),
            ("din1_small", "din_module", "0.9"),
            ("iso", "standard_module", "20"),
            ("gost2", "gost2_module", "0.55"),
            ("din2", "din2_module", "0.95"),
            ("iso2", "iso2_module", "18"),
        ] {
            assert!(calculate(&json!({"series":series,field:value})).is_ok(), "{series} {value}");
        }
        assert_eq!(
            calculate(&json!({"series":"iso","standard_module":"0.5"})).err().unwrap().field,
            "standard_module"
        );
        assert_eq!(
            calculate(&json!({"series":"gost","standard_module":"0.8"})).err().unwrap().field,
            "standard_module"
        );
        assert_eq!(
            calculate(&json!({"series":"gost1_small","gost_module":"0.7"})).err().unwrap().field,
            "gost_module"
        );
        assert!(calculate(&json!({"series":"custom","custom_module_mm":0.5})).is_ok());
        assert!(calculate(&json!({"series":"custom","custom_module_mm":20})).is_ok());
        assert_eq!(
            calculate(&json!({"series":"custom","custom_module_mm":20.01})).err().unwrap().field,
            "custom_module_mm"
        );
    }

    #[test]
    fn axial_width_and_gap_boundaries() {
        for kind in ["spur", "helical", "double_helical", "herringbone"] {
            let solve = |w| calculate(&json!({"transmission_type":kind,"width_mm":w}));
            assert_eq!(solve(160.0).unwrap().input.width, 160.0);
            assert_eq!(solve(160.01).err().unwrap().field, "width_mm");
        }
        let gap = |g| calculate(&json!({"transmission_type":"double_helical","width_mm":160,"center_gap_mm":g}));
        assert_eq!(gap(158.0).unwrap().helix.unwrap().sections[0][0].unwrap().length_mm, 1.0);
        assert_eq!(gap(158.01).err().unwrap().field, "center_gap_mm");
        assert_eq!(rack::Rack::solve(&json!({"width_mm":160})).unwrap().width, 160.0);
        assert_eq!(rack::Rack::solve(&json!({"width_mm":160.01})).err().unwrap().field, "width_mm");
    }
}

export!(Configurator);
