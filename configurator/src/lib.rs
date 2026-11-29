mod axes;
mod cylindrical;
mod materials;
mod panel;
mod spur;
mod strength;

wit_bindgen::generate!({ path: "../spike/wit", world: "panel-dialog-plugin" });

use craft::plugin::types::{FieldFailure, PluginError};
use craft::plugin::{commands, design_state};
use cylindrical::{Helix, Kind, nominal_normal_force, solve_pair};
use exports::craft::plugin::{dialog_provider, entry, ui_provider};
use materials::{Material, Properties, StaticEstimate};
use serde_json::{Value, json};
use spur::{Gear, Input, Invalid, Layout, Solved, invalid};
use std::f64::consts::{PI, TAU};
use strength::{Assessment, Case, Status};

struct Configurator;

fn read(value: &Value) -> Result<Input, Invalid> {
    let number = |key: &'static str, default: f64, min: f64, max: f64| {
        let x = value.get(key).map_or(Some(default), Value::as_f64);
        x.filter(|x| (min..=max).contains(x))
            .ok_or_else(|| invalid(key, format!("Допустимый диапазон: {min}–{max}.")))
    };
    let whole = |key, default| match number(
        key,
        default,
        f64::from(spur::MIN_TEETH),
        f64::from(spur::MAX_TEETH),
    )? {
        x if x.fract() == 0.0 => Ok(x as u32),
        _ => Err(invalid(key, "Введите целое число зубьев.")),
    };
    let module = match value["series"].as_str().unwrap_or("iso") {
        "custom" => number("custom_module_mm", 2.0, 1.0, 10.0)?,
        "iso" | "gost" | "din" => {
            let m = value["standard_module"]
                .as_str()
                .unwrap_or("2")
                .parse::<f64>()
                .ok();
            m.filter(|m| spur::STANDARD_MODULES.contains(m))
                .ok_or_else(|| invalid("standard_module", "Выберите модуль из доступного ряда."))?
        }
        _ => return Err(invalid("series", "Неизвестный источник модуля.")),
    };
    let (angle_deg, addendum, clearance) = match value["profile"].as_str().unwrap_or("iso53") {
        "iso53" | "gost13755" => (20.0, 1.0, 0.25),
        "custom" => (
            number("pressure_angle_deg", 20.0, 15.0, 25.0)?,
            number("addendum_coeff", 1.0, 0.8, 1.2)?,
            number("clearance_coeff", 0.25, 0.2, 0.4)?,
        ),
        _ => return Err(invalid("profile", "Неизвестный исходный профиль.")),
    };
    let layout = match value["layout"].as_str().unwrap_or("teeth") {
        "teeth" => Layout::Teeth(whole("pinion_teeth", 24.0)?, whole("wheel_teeth", 48.0)?),
        "center" => Layout::FixedCenter {
            mm: number("center_mm", 72.0, 12.0, 1000.0)?,
            ratio: number("target_ratio", 2.0, 1.0, 8.0)?,
            error_pct: number("ratio_tolerance_pct", 0.1, 0.0, 5.0)?,
        },
        _ => return Err(invalid("layout", "Неизвестный способ задания передачи.")),
    };
    Ok(Input {
        module,
        layout,
        angle_deg,
        addendum,
        clearance,
        width: number("width_mm", 10.0, 1.0, 100.0)?,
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
            "Выберите тип цилиндрической передачи.",
        ));
    }
    let number = |key: &'static str, default, min, max| {
        v.get(key)
            .map_or(Some(default), Value::as_f64)
            .filter(|x| (min..=max).contains(x))
            .ok_or_else(|| invalid(key, format!("Допустимый диапазон: {min}–{max}.")))
    };
    let beta_deg = number("helix_angle_deg", 20.0, 5.0, 35.0)?;
    let hand = match v.get("pinion_hand").map_or(Some("right"), Value::as_str) {
        Some("right") => 1.0,
        Some("left") => -1.0,
        _ => {
            return Err(invalid(
                "pinion_hand",
                "Выберите направление зубьев шестерни.",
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
                number("center_gap_mm", 2.0, 0.5, 98.0)?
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
                    format!("Оставьте 0 (не задано) или введите значение от {min} до {max}."),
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
                    "Неизвестный способ задания материала.",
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
            .ok_or_else(|| invalid(key, "Выберите материал из списка.")),
    };
    let grade = |key: &'static str, id: &str| match id {
        "unknown" => Ok(None),
        _ => materials::lookup(id)
            .map(Some)
            .ok_or_else(|| invalid(key, "Выберите материал из списка.")),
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
                        "Введите запас по моменту от 1 до 10.",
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

fn calculate(value: &Value) -> Result<Study, Invalid> {
    let input = read(value)?;
    if let Some(b) = binding(value)? {
        let center = b.parallel()?.center;
        if !matches!(input.layout, Layout::FixedCenter { mm, .. } if (mm-center).abs() <= 1e-9) {
            return Err(invalid(
                "center_mm",
                "При привязке межосевое задают выбранные оси. Закройте форму для выбора других осей.",
            ));
        }
    }
    let kind = read_kind(value)?;
    let (design, helix) = solve_pair(input, kind)?;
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

const CHECK_KEYS: [&str; 3] = ["pinion_bending", "wheel_bending", "pitch_contact"];
const CHECK_LABELS: [&str; 3] = ["изгиб z₁", "изгиб z₂", "контакт"];

fn strength_status(status: &Status) -> (&'static str, &'static str, &'static str) {
    match status {
        Status::OutsideScope => (
            "outside_scope",
            "Вне метода",
            "Вне метода: нужны 20°, головка 1m, зазор 0,25m и нулевой боковой люфт модели.",
        ),
        Status::MissingTorque => (
            "missing_torque",
            "Задайте момент",
            "Задайте момент на шестерне.",
        ),
        Status::MissingElasticData => (
            "missing_elastic_data",
            "Нужны E и ν",
            "Для контакта нужны E и ν обоих материалов.",
        ),
        Status::MissingLimits => (
            "missing_limits",
            "Задайте пределы",
            "Напряжения рассчитаны; для сравнения задайте пределы.",
        ),
        Status::LimitExceeded => (
            "limit_exceeded",
            "Предел превышен",
            "Введённый предел превышен (номинальная модель).",
        ),
        Status::WithinSuppliedLimits => (
            "within_supplied_limits",
            "В пределах (эскиз)",
            "Номинальные напряжения в заданных пределах. Не допуск к работе.",
        ),
    }
}

fn format_stress(check: Option<&strength::Check>) -> String {
    let Some(check) = check else {
        return "—".into();
    };
    match check.limit_mpa {
        Some(limit) => format!("{:.1} / {:.1} МПа", check.stress_mpa, limit),
        None => format!("{:.1} МПа", check.stress_mpa),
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
        json!({
            "grade_id": m.grade.map(|g| g.id), "condition": m.grade.map(|g| g.condition),
            "elastic_gpa": p.elastic_gpa, "poisson": p.poisson, "yield_mpa": p.yield_mpa,
            "applied_overrides": {"elastic_gpa":m.overrides.elastic_gpa,"poisson":m.overrides.poisson,"yield_mpa":m.overrides.yield_mpa},
            "sources": {"elastic":m.grade.map(|g| g.elastic_source),"yield":m.grade.map(|g| g.yield_source)}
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
            "Прочность не оценена",
            if study.input.torque.is_some() {
                "Доступны геометрия и номинальные силы. Метод прочности прямозубой пары здесь неприменим."
            } else {
                "Без момента доступны только размеры и перекрытие. Метод прочности прямозубой пары здесь неприменим."
            },
        );
    }
    let (_, summary, hint) = strength_status(&study.strength.status);
    if study.steel.is_none() {
        return (summary, hint);
    }
    match study.strength.status {
        Status::MissingElasticData if study.material_mode == "catalog" => (
            "Выберите материал",
            "Выберите марку и состояние заготовок. Пока нет свойств обоих материалов, запас пары не рассчитан.",
        ),
        Status::MissingLimits
            if study
                .steel
                .is_some_and(|s| s.pair.iter().any(|m| m.resolved().yield_mpa.is_none())) =>
        {
            (
                "Нужна текучесть",
                "Укажите предел текучести обеих заготовок в режиме уточнения; без него запас пары не рассчитан.",
            )
        }
        Status::MissingLimits if !materials::static_contact_supported(study.load_case.poisson) => (
            "Контакт: нет предела",
            "Давление рассчитано. Автоматический критерий текучести контакта проверен только при ν=0,30 для обоих тел. Для другого ν можно задать обоснованные пределы вручную.",
        ),
        Status::MissingLimits => (
            "Нужна текучесть",
            "Укажите предел текучести обеих заготовок; без него запас пары не рассчитан.",
        ),
        Status::LimitExceeded
            if study
                .static_estimate
                .as_ref()
                .is_some_and(|e| e.actual_reserve < 1.0) =>
        {
            (
                "Риск текучести",
                "Момент выше расчётного начала текучести в эскизной статической модели. Проверьте, что ограничивает пару, и пересчитайте геометрию или материал.",
            )
        }
        Status::LimitExceeded => (
            "Мало запаса",
            "Не достигнут выбранный запас по моменту хотя бы для одной проверки. Это статическая оценка, не расчёт ресурса.",
        ),
        Status::WithinSuppliedLimits => (
            "В пределах (эскиз)",
            "Выбранный запас по моменту достигнут только в эскизной статической модели. Не допуск к работе и не расчёт ресурса.",
        ),
        _ => (summary, hint),
    }
}

fn material_hint(m: Material) -> String {
    let p = m.resolved();
    let f = |x: Option<f64>| x.map_or_else(|| "не задано".into(), |x| x.to_string());
    let (name, condition, elastic, limit) = m.grade.map_or(
        (
            "Марка не задана",
            "без пресета",
            "нет справочных данных",
            "нет справочных данных",
        ),
        |g| (g.name, g.condition, g.elastic_source, g.yield_source),
    );
    let source = |overridden: bool, baseline: &'static str| -> &'static str {
        if overridden {
            "введено пользователем"
        } else {
            baseline
        }
    };
    format!(
        "{name} · {condition}. E={} ГПа ({}); ν={} ({}); предел текучести={} МПа ({}). Справочные данные не заменяют паспорт заготовки.",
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
        return Err(field(invalid("entry", "Неизвестная команда GearLab.")));
    }
    let value: Value =
        serde_json::from_str(params).map_err(|e| PluginError::Trap(e.to_string()))?;
    if !value.is_object() {
        return Err(field(invalid("params", "Ожидается объект параметров.")));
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
    if !(1.0..=10.0).contains(&baseline) {
        return "Для сравнения укажите базовый модуль от 1 до 10 мм.".into();
    }
    let Ok((previous, _)) = solve_pair(
        Input {
            module: baseline,
            ..input
        },
        kind,
    ) else {
        return "Базовый модуль несовместим с выбранными ограничениями. Смените базу сравнения."
            .into();
    };
    if (baseline - input.module).abs() < 1e-9 {
        return "Текущий модуль равен базовому. Измените модуль или базу, чтобы увидеть разницу."
            .into();
    }
    match input.layout {
        Layout::Teeth(_, _) => format!(
            "Числа зубьев фиксированы. Межосевое {:.3} → {:.3} мм; торцовое перекрытие {:.3} → {:.3}. Меньший диаметр при том же моменте означает большую силу на зубьях.",
            previous.center, current.center, previous.contact_ratio, current.contact_ratio
        ),
        Layout::FixedCenter { .. } => format!(
            "Межосевое фиксировано. Зубья {}/{} → {}/{}; торцовое перекрытие {:.3} → {:.3}. Меньший модуль даёт более мелкий зуб. Большее перекрытие не доказывает, что пара выдержит больший момент: изгиб зуба и контакт проверяются отдельно.",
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
        let value = parse(&work, &params)?;
        let mut patch = match calculate(&value) {
            Ok(study) => {
                let Study {
                    input,
                    design,
                    strength,
                    ..
                } = &study;
                let force = design.forces.as_ref().map_or_else(
                    || "Момент не задан. Силы и прочность не оценены.".to_owned(),
                    |f| format!("Ft={:.1} Н; Fr={:.1} Н; Ft/суммарная активная ширина={:.2} Н/мм. Это номинальные нагрузки, не распределение по фланкам.",
                        f.tangential, f.radial, f.line_load),
                );
                let normal = if design.forces.is_none() {
                    (
                        "—".into(),
                        "Задайте момент, чтобы оценить силу по нормали к зубу.",
                    )
                } else if let Some(force) = nominal_normal_force(design, study.helix.as_ref()) {
                    (
                        format!("{force:.1} Н"),
                        "Номинальная сила по нормали к рабочей поверхности зуба, без учёта трения. Это не сила на отдельную пару зубьев.",
                    )
                } else {
                    (
                        "Не оценено".into(),
                        "Для силы на каждом венце нужно знать, как между ними распределяется нагрузка.",
                    )
                };
                let one_pair = design.contact_ratio.floor();
                let overlap = format!(
                    "В идеальной геометрии {:.0} или {:.0} пары зубьев; большее число пар — {:.1} % цикла. Изменение числа пар не равно изменению запаса прочности.",
                    one_pair,
                    design.contact_ratio.ceil(),
                    100.0 * design.contact_ratio.fract()
                );
                let (contact_value, contact_hint) = study.helix.as_ref().map_or_else(
                    || (format!("{:.3}", design.contact_ratio), overlap),
                    |h| (
                        format!("εα {:.3} · εβ {:.3}", design.contact_ratio, h.overlap),
                        format!("Геометрическое перекрытие: торцовое + осевое = {:.3}. Для шеврона — на одну половину, не сумма двух.", h.total_per_mesh),
                    ),
                );
                let axial = study.helix.as_ref().map_or(("—".to_owned(), String::new()), |h| {
                    if input.torque.is_none() {
                        ("—".into(), "Задайте момент, чтобы оценить осевую силу.".into())
                    } else if let Some(force) = h.axial_force_abs_n {
                        (format!("{force:.1} Н"), "Модуль осевой силы Ft·tanβ. Направление зависит от руки зубьев и вращения; силы на сопряжённых колёсах противоположны.".into())
                    } else {
                        ("Не оценено".into(), "Венцы создают встречные осевые силы. Компенсация возможна при равной нагрузке, но её распределение не рассчитано.".into())
                    }
                });
                let (summary, hint) = dialog_strength_status(&study);
                let material_hints = study.steel.map(|s| s.pair.map(material_hint));
                let mut geometry_result = json!({"value": format!("{} / {} · i={:.4}", design.pinion.z, design.wheel.z, design.ratio)});
                if study.helix.as_ref().is_some_and(|h| h.gap_mm == Some(0.0)) {
                    geometry_result["hint"] = json!(
                        "Цельный шеврон строится только по кнопке запуска: соединение венцов может занять несколько минут. Расчёт обновляется сразу."
                    );
                }
                json!({
                    "geometry_result": geometry_result,
                    "center_result": {"value": format!("{:.3} мм", design.center)},
                    "pitch_diameters_result": {"value": format!("{:.3} / {:.3} мм", 2.0 * design.pinion.pitch, 2.0 * design.wheel.pitch)},
                    "transverse_result": {"value": study.helix.as_ref().map_or_else(|| "—".into(), |h| format!("{:.3} мм / {:.3}°", h.module_t, design.alpha.to_degrees()))},
                    "contact_result": {"value": contact_value, "hint": contact_hint},
                    "total_contact_result": {"value": study.helix.as_ref().map_or_else(|| "—".into(), |h| format!("{:.3}", h.total_per_mesh)), "hint": if matches!(study.kind, Kind::DoubleHelical { .. }) { "Сумма торцового и осевого перекрытия на одном венце. Перекрытия двух венцов не складываются." } else { "Сумма торцового и осевого перекрытия одной пары колёс. Большее перекрытие само по себе не подтверждает прочность." }},
                    "reference_module_mm": {"hint": compare(&value, *input, study.kind, design)},
                    "load_result": {"value": design.forces.as_ref().map_or_else(|| "Момент не задан".into(),
                        |f| format!("Ft={:.1} Н", f.tangential)), "hint": force},
                    "axial_result": {"value": axial.0, "hint": axial.1},
                    "radial_result": {"value": design.forces.as_ref().map_or_else(|| "—".into(), |f| format!("{:.1} Н", f.radial))},
                    "normal_result": {"value": normal.0, "hint": normal.1},
                    "width_mm": {"hint": format!("При этой ширине b/m={:.2}. Большая ширина при той же силе снижает Ft/b, но усилия по ширине могут распределяться неравномерно.", input.width / input.module)},
                    "strength_status": {"value": summary, "hint": hint},
                    "material_pinion": {"hint": material_hints.as_ref().map_or("Выберите марку и состояние заготовки.", |h| h[0].as_str())},
                    "material_wheel": {"hint": material_hints.as_ref().map_or("По умолчанию материал как у шестерни.", |h| h[1].as_str())},
                    "pinion_bending_result": {"value": format_stress(strength.checks[0].as_ref())},
                    "wheel_bending_result": {"value": format_stress(strength.checks[1].as_ref())},
                    "contact_pressure_result": {"value": format_stress(strength.checks[2].as_ref())},
                    "strength_torque_result": {"value":strength.governing.and_then(|i| Some(format!("{:.1} Н·м · {}", strength.checks[i].as_ref()?.torque_at_limit_nm?, CHECK_LABELS[i]))).unwrap_or_else(|| "—".into())},
                    "reserve_result": {"value":study.static_estimate.as_ref().zip(study.steel).map_or_else(|| "—".into(), |(e,s)| format!("{:.2}× / {:.2}×",e.actual_reserve,s.target_reserve))}
                })
            }
            Err(e) => json!({
                "geometry_result": {"value": "Несовместимо", "hint": e.message},
                "center_result": {"value": "—"},
                "pitch_diameters_result": {"value": "—"},
                "transverse_result": {"value": "—"},
                "contact_result": {"value": "—"},
                "total_contact_result": {"value": "—"},
                "reference_module_mm": {"hint": "Сравнение недоступно, пока текущая геометрия не сходится."},
                "load_result": {"value": "—", "hint": "Сначала исправьте геометрию или входные данные."},
                "axial_result": {"value": "—"},
                "radial_result": {"value": "—"},
                "normal_result": {"value": "—"},
                "strength_status": {"value": "Проверьте ввод", "hint": "Исправьте входные данные, чтобы пересчитать прочность."},
                "material_pinion": {"hint": "Исправьте входные данные, чтобы пересчитать свойства."},
                "material_wheel": {"hint": "Исправьте входные данные, чтобы пересчитать свойства."},
                "pinion_bending_result": {"value": "—"},
                "wheel_bending_result": {"value": "—"},
                "contact_pressure_result": {"value": "—"},
                "strength_torque_result": {"value": "—"},
                "reserve_result": {"value": "—"}
            }),
        };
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
        if value.get("axis_binding").is_some() {
            patch["layout"] = json!({"enabled":false});
            patch["center_mm"] = json!({"enabled":false,"hint":"Расстояние измерено между выбранными осями; первая опора — шестерня, вторая — колесо."});
        }
        Ok(patch.to_string())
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
    x: f64,
    phase: f64,
    sections: [Option<cylindrical::Section>; 2],
    gap: Option<f64>,
) -> Result<(), PluginError> {
    if let Some(gap) = gap.filter(|gap| *gap > 0.0) {
        let start = sections[0].unwrap().length_mm;
        host(
            "solid.cylinder",
            json!({"radius":0.95*gear.root,"height":gap+0.2,"base":[x,0.0,start-0.1],"name":format!("{role} central relief"),"body_name":role}),
        )?;
    }
    for (i, s) in sections.into_iter().flatten().enumerate() {
        let profile = format!("{role} outline {}", i + 1);
        let path = format!("{role} axis {}", i + 1);
        profile_section(&profile, gear, alpha, x, s.start_mm, phase + s.phase_rad)?;
        host(
            "sketch.create",
            json!({"plane":{"origin":[x,0.0,s.start_mm],"x_dir":[1,0,0],"y_dir":[0,0,1]},"frame":"component","name":path}),
        )?;
        host(
            "sketch.line",
            json!({"points":[[0.0,0.0],[0.0,s.length_mm]]}),
        )?;
        host("sketch.finish", json!({}))?;
        let mut sweep = json!({"sketch":profile,"path_sketch":path,"path":["l1"],"twist":s.turn_deg,"name":format!("{role} helical face {}",i+1)});
        if gap.is_some_and(|gap| gap > 0.0 || i > 0) {
            sweep["operation"] = json!("join");
            sweep["targets"] = json!([role]);
        } else {
            sweep["operation"] = json!("new");
            sweep["body_name"] = json!(role);
        }
        host("solid.sweep", sweep)?;
    }
    Ok(())
}

fn model_member(
    role: &str,
    study: &Study,
    index: usize,
    x: f64,
    phase: f64,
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
            x,
            phase,
            helix.sections[index],
            helix.gap_mm,
        )
    } else {
        model_body(role, gear, &study.design, x, phase, study.input.width)
    }
}

fn validate_axis_target() -> Result<(), PluginError> {
    let tree = host("component.list", json!({"compact":true,"bodies":true}))?;
    if tree["active"].as_u64() != Some(0) {
        return Err(field(invalid(
            "document",
            "Перед привязкой активируйте корень модели: передача добавляется в существующий документ без изменения других компонентов.",
        )));
    }
    if !tree["pending_moves"].as_array().is_some_and(Vec::is_empty) {
        return Err(field(invalid(
            "document",
            "В документе есть незафиксированные перемещения компонентов. Завершите или отмените их перед привязкой.",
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
            "В документе уже есть компонент или тело Pinion/Wheel. GearLab не заменяет существующую геометрию.",
        )));
    }
    let stored = host("storage.get", json!({}))?;
    if !stored["document"].is_null() {
        return Err(field(invalid(
            "document",
            "В документе уже сохранена пара GearLab. Используйте новый документ: вторая пара не заменяет сохранённую.",
        )));
    }
    Ok(())
}

fn move_placed_occurrence(
    occurrence: u64,
    matrix: axes::Matrix,
    move_grounded: bool,
) -> Result<(), PluginError> {
    let mut payload = json!({"occurrence":occurrence,"space":"world","to_matrix":matrix});
    if move_grounded {
        payload["move_grounded"] = json!(true);
    }
    let reply = host("occurrence.move", payload)?;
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

fn model_components(
    study: &Study,
    phase: f64,
    placement: Option<[axes::Matrix; 2]>,
) -> Result<(), PluginError> {
    let pinion = host(
        "component.create",
        json!({"name":"Pinion","parent":0,"activate":true,"grounded":true}),
    )?;
    model_member("Pinion", study, 0, 0.0, 0.0)?;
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
    model_member("Wheel", study, 1, 0.0, 0.0)?;
    host("component.activate", json!({"component":0}))?;
    if let Some(matrices) = placement {
        move_placed_occurrence(pinion_occurrence, matrices[0], true)?;
        move_placed_occurrence(wheel_occurrence, matrices[1], false)?;
    } else {
        let (sin, cos) = phase.sin_cos();
        host(
            "occurrence.move",
            json!({"occurrence":wheel_occurrence,"to_matrix":[[cos,-sin,0.0,study.design.center],[sin,cos,0.0,0.0],[0.0,0.0,1.0,0.0]]}),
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
        "rated":false
    })
}

impl ui_provider::Guest for Configurator {
    fn describe() -> craft::plugin::ui::Declarations {
        use craft::plugin::ui::{
            ButtonSpec, Declarations, DockZone, Field, FieldKind, FormSpec, Layout, Node,
            PanelSpec, SplitSpec, Widget,
        };
        Declarations {
            ui_version: 1,
            panels: vec![PanelSpec {
                id: "gearlab".into(),
                title: "GearLab".into(),
                zones: vec![DockZone::Bottom],
                layout: Layout {
                    root: 0,
                    nodes: vec![
                        Node {
                            widget: Widget::Split(SplitSpec {
                                vertical: false,
                                first: 1,
                                second: 2,
                            }),
                        },
                        Node {
                            widget: Widget::Group(vec![3, 4]),
                        },
                        Node {
                            widget: Widget::Group(vec![5, 6, 7]),
                        },
                        Node {
                            widget: Widget::Text("Цилиндрические передачи".into()),
                        },
                        Node {
                            widget: Widget::Button(ButtonSpec {
                                label: "Настроить передачу".into(),
                                entry: "configure".into(),
                                icon: None,
                            }),
                        },
                        Node {
                            widget: Widget::Text(
                                "Выделите две оси, цилиндрические грани или круглые кромки, затем измерьте."
                                    .into(),
                            ),
                        },
                        Node {
                            widget: Widget::Toolbar(vec![
                                ButtonSpec {
                                    label: "Измерить".into(),
                                    entry: "measure-axes".into(),
                                    icon: None,
                                },
                                ButtonSpec {
                                    label: "Подставить в настройки".into(),
                                    entry: "configure-from-axes".into(),
                                    icon: None,
                                },
                                ButtonSpec {
                                    label: "Привязка к осям".into(),
                                    entry: "bind-axes".into(),
                                    icon: None,
                                },
                            ]),
                        },
                        Node {
                            widget: Widget::Form(FormSpec {
                                bind: "/result".into(),
                                fields: vec![Field {
                                    key: "center".into(),
                                    label: "Межосевое".into(),
                                    kind: FieldKind::Text,
                                    choices: vec![],
                                    on_change: None,
                                }],
                            }),
                        },
                    ],
                },
            }],
            workspaces: vec![],
        }
    }

    fn on_event(_event: craft::plugin::ui::UiEvent) -> Result<(), PluginError> {
        Ok(())
    }

    fn on_enter(_workspace: String) -> Result<(), PluginError> {
        Ok(())
    }

    fn on_exit(_workspace: String) -> Result<(), PluginError> {
        Ok(())
    }
}

impl entry::Guest for Configurator {
    fn execute(work: String, params: String) -> Result<String, PluginError> {
        if work != "spur" {
            return panel::run(&work, &params);
        }
        let v = parse(&work, &params)?;
        let study = calculate(&v).map_err(field)?;
        let design = &study.design;
        let preview = host("plugin.preview", json!({}))?["preview"]
            .as_bool()
            .ok_or_else(|| PluginError::Trap("plugin.preview returned no mode".into()))?;
        let phase = PI - PI / f64::from(design.wheel.z);
        let placement = if let Some(b) = binding(&v).map_err(field)? {
            b.check_revision(&design_token()?).map_err(field)?;
            Some(b.parallel().map_err(field)?.matrices(phase))
        } else {
            None
        };
        if placement.is_some() {
            validate_axis_target()?;
        }
        let mut data = report(&v, &study);
        insert_axis_placement(&mut data, &placement);
        if preview && study.helix.as_ref().is_some_and(|h| h.gap_mm == Some(0.0)) {
            data["preview"] = json!(true);
            data["preview_geometry"] = json!(false);
            return Ok(data.to_string());
        }
        if placement.is_none() && !preview {
            let doc = host(
                "document.inspect",
                json!({"bodies":"names","timeline":"summary"}),
            )?;
            if doc["dirty"].as_bool() != Some(false)
                || ["bodies", "timeline", "sketches", "params"]
                    .iter()
                    .any(|key| !doc[*key].as_array().is_some_and(Vec::is_empty))
            {
                return Err(field(invalid(
                    "document",
                    "Для черновика пары откройте новый пустой документ.",
                )));
            }
        }
        if preview && placement.is_none() {
            model_member("Pinion", &study, 0, 0.0, 0.0)?;
            model_member("Wheel", &study, 1, design.center, phase)?;
        } else {
            model_components(&study, phase, placement)?;
            if placement.is_some() || !preview {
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
            }
        }
        host("view.fit", json!({}))?;
        if !preview {
            host("storage.set", json!({"document":data}))?;
        }
        data["preview"] = json!(preview);
        Ok(data.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}

export!(Configurator);
