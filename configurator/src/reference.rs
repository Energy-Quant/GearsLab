use crate::spur::{tr, trf};
use crate::{Invalid, PluginError, bevel, field, invalid, standards, workflow, worm};
use serde_json::{Value, json};

pub(super) fn handles(entry: &str) -> bool {
    matches!(
        entry,
        "bevel-family"
            | "worm-family"
            | "bevel-reference"
            | "spatial-layout"
            | "bevel-draft"
            | "bevel-octoid"
            | "worm-reference"
            | "worm-za-draft"
            | "worm-za-pair"
    )
}

pub(super) fn input(text: &str) -> Result<Value, PluginError> {
    let v: Value = serde_json::from_str(text).map_err(|e| PluginError::Trap(e.to_string()))?;
    if !v.is_object() {
        return Err(field(invalid(
            "params",
            tr("Ожидается объект параметров.", "A parameter object is expected."),
        )));
    }
    Ok(v)
}

pub(super) fn number(v: &Value, key: &'static str, default: f64) -> Result<f64, Invalid> {
    v.get(key)
        .map_or(Some(default), Value::as_f64)
        .ok_or_else(|| invalid(key, tr("Ожидается число.", "A number is expected.")))
}

pub(super) fn whole(v: &Value, key: &'static str, default: u32) -> Result<u32, Invalid> {
    v.get(key)
        .map_or(Some(f64::from(default)), Value::as_f64)
        .filter(|n| n.fract() == 0. && (0.0..=f64::from(u32::MAX)).contains(n))
        .map(|n| n as u32)
        .ok_or_else(|| invalid(key, tr("Ожидается целое число.", "A whole number is expected.")))
}

fn choice(
    v: &Value,
    key: &'static str,
    default: &str,
    allowed: &[&str],
    guidance: &'static str,
) -> Result<String, Invalid> {
    match v.get(key).map_or(Some(default), Value::as_str) {
        Some(value) if allowed.contains(&value) => Ok(value.to_owned()),
        _ => Err(invalid(
            key,
            tr("Выберите допустимый вариант.", guidance),
        )),
    }
}

fn depth_system(v: &Value) -> Result<worm::DepthSystem, Invalid> {
    match v
        .get("worm_depth_system")
        .map_or(Some("khk"), Value::as_str)
    {
        Some("gost") => Ok(worm::DepthSystem::Gost),
        Some("khk") => Ok(worm::DepthSystem::Khk),
        _ => Err(invalid(
            "worm_depth_system",
            tr(
                "Выберите систему высот зуба: ГОСТ или KHK.",
                "Select the tooth depth system: GOST or KHK.",
            ),
        )),
    }
}

fn worm_selectors(v: &Value) -> Result<(String, String), Invalid> {
    let form = choice(
        v,
        "worm_form",
        "cylindrical",
        &["cylindrical", "globoid"],
        "Select a cylindrical or globoid worm.",
    )?;
    let profile = if form == "cylindrical" {
        choice(
            v,
            "worm_profile",
            "za",
            &["za", "zn", "zi", "zk", "zc"],
            "Select a ZA, ZN, ZI, ZK, or ZC profile.",
        )?
    } else {
        // A hidden stale cylindrical profile is not meaningful for the Hindley form.
        "za".into()
    };
    Ok((form, profile))
}

fn normalize(entry: &str, v: &Value) -> Result<(String, Value), Invalid> {
    let mut v = v.clone();
    match entry {
        "bevel-family" => {
            let style = choice(
                &v,
                "bevel_style",
                "octoid",
                &["octoid", "spherical", "oblique", "circular", "hypoid"],
                "Select an octoid, spherical involute, tangential, circular-trace, or hypoid gearset.",
            )?;
            v["bevel_style"] = json!(style);
            let effective = match style.as_str() {
                "octoid" => "bevel-octoid",
                "spherical" => "bevel-draft",
                _ => "bevel-spatial",
            };
            if effective == "bevel-spatial" {
                v["family"] = json!(style);
                if let Some(object) = v.as_object_mut() {
                    object.remove("torque_nm");
                }
            }
            Ok((effective.into(), v))
        }
        "worm-family" => {
            let style = choice(
                &v,
                "worm_style",
                "pair",
                &["pair", "worm"],
                "Select the worm pair or the worm alone.",
            )?;
            let (form, profile) = worm_selectors(&v)?;
            v["worm_style"] = json!(style);
            v["worm_form"] = json!(form);
            v["worm_profile"] = json!(profile);
            if v.get("worm_depth_system").is_none() {
                v["worm_depth_system"] = json!("gost");
            }
            depth_system(&v)?;
            Ok((
                if style == "pair" {
                    "worm-za-pair"
                } else {
                    "worm-za-draft"
                }
                .into(),
                v,
            ))
        }
        "worm-reference" | "worm-za-draft" | "worm-za-pair" => {
            let incompatible = |key: &str, expected: &str| {
                v.get(key)
                    .and_then(Value::as_str)
                    .is_some_and(|value| value != expected)
            };
            if incompatible("worm_form", "cylindrical") || incompatible("worm_profile", "za") {
                return Err(invalid(
                    "worm_profile",
                    tr(
                        "Старые команды worm-za-* поддерживают только цилиндрический ZA. Используйте consolidated worm-family.",
                        "The legacy worm-za-* commands support only cylindrical ZA. Use the consolidated worm-family.",
                    ),
                ));
            }
            v["worm_form"] = json!("cylindrical");
            v["worm_profile"] = json!("za");
            Ok((entry.into(), v))
        }
        _ => Ok((entry.into(), v)),
    }
}

pub(super) fn bevel_input(v: &Value) -> Result<bevel::Input, Invalid> {
    Ok(bevel::Input {
        teeth: [whole(v, "pinion_teeth", 20)?, whole(v, "wheel_teeth", 40)?],
        outer_module: number(v, "outer_module_mm", 3.0)?,
        shaft_angle_deg: number(v, "shaft_angle_deg", 90.0)?,
        face_width: number(v, "face_width_mm", 20.0)?,
        pressure_angle_deg: number(v, "pressure_angle_deg", 20.0)?,
        torque_nm: v
            .get("torque_nm")
            .map(|_| number(v, "torque_nm", 20.0))
            .transpose()?,
    })
}

fn worm_input(v: &Value) -> Result<worm::Input, Invalid> {
    Ok(worm::Input {
        starts: whole(v, "starts", 2)?,
        wheel_teeth: whole(v, "wheel_teeth", 30)?,
        axial_module: number(v, "axial_module_mm", 3.0)?,
        worm_ref_diameter: number(v, "worm_reference_diameter_mm", 44.0)?,
        axial_pressure_angle_deg: number(v, "axial_pressure_angle_deg", 20.0)?,
        depth_system: depth_system(v)?,
    })
}

fn solve(entry: &str, v: &Value) -> Result<(Value, String, String), Invalid> {
    match entry {
        "bevel-reference" | "bevel-draft" | "bevel-octoid" => {
            let spec = bevel_input(v)?;
            let spec_json = json!({"teeth":spec.teeth,"outer_module_mm":spec.outer_module,"shaft_angle_deg":spec.shaft_angle_deg,"face_width_mm":spec.face_width,"pressure_angle_deg":spec.pressure_angle_deg,"torque_nm":spec.torque_nm});
            let r = bevel::solve(spec)?;
            let load = r.load.as_ref().map(|f| {
                json!({"tangential_n":f.tangential_n,"radial_abs_n":f.radial_abs_n,"axial_abs_n":f.axial_abs_n,"normal_n":f.normal_n})
            });
            let [d1, d2] = r.outer_diameter;
            let [a1, a2] = r.pitch_angle_deg;
            let hint = trf!(
                "δ₁/δ₂: {a1:.3}° / {a2:.3}° · d₁/d₂: {d1:.3} / {d2:.3} мм. Только расчёт: без зубьев и оценки прочности.",
                "δ₁/δ₂: {a1:.3}° / {a2:.3}° · d₁/d₂: {d1:.3} / {d2:.3} mm. Calculation only: no teeth and no strength rating."
            );
            Ok((
                json!({"format":1,"type":"straight_bevel_reference","method":"khk_pitch_cones_midface_v1","geometry_generated":false,"rated":false,"input":spec_json,"ratio":r.ratio,"pitch_angles_deg":r.pitch_angle_deg,"outer_cone_distance_mm":r.outer_distance,"outer_pitch_diameters_mm":r.outer_diameter,"mean_pitch_diameters_mm":r.mean_diameter,"inner_pitch_diameters_mm":r.inner_diameter,"nominal_load":load,"standards":standards::straight_bevel(spec, &r)}),
                trf!("R={:.3} мм", "R={:.3} mm", r.outer_distance),
                hint,
            ))
        }
        "bevel-spatial" => {
            let layout = crate::spatial_layout::Layout::solve(v)?;
            let backlash = number(v, "backlash_mm", 0.15)?;
            if !(0.0..=1.0).contains(&backlash) {
                return Err(invalid(
                    "backlash_mm",
                    tr("Допустимый боковой зазор: 0–1 мм.", "Allowed backlash: 0–1 mm."),
                ));
            }
            Ok(layout.toothed_report(backlash))
        }
        "worm-reference" | "worm-za-draft" | "worm-za-pair" => {
            let spec = worm_input(v)?;
            let form = v["worm_form"].as_str().unwrap_or("cylindrical");
            let profile = v["worm_profile"].as_str().unwrap_or("za");
            let spec_json = json!({"starts":spec.starts,"wheel_teeth":spec.wheel_teeth,"axial_module_mm":spec.axial_module,"worm_reference_diameter_mm":spec.worm_ref_diameter,"axial_pressure_angle_deg":spec.axial_pressure_angle_deg,"worm_depth_system":spec.depth_system.name(),"worm_form":form,"worm_profile":(form=="cylindrical").then_some(profile),"shaft_angle_deg":90,"wheel_profile_shift":0});
            let r = worm::solve(spec)?;
            let hint = trf!(
                "i={:.3} · pₓ={:.3}, ход={:.3} мм · γ={:.3}° · mₙ={:.3} мм, αₙ={:.3}° · Ø впадин {:.3}/{:.3} мм. Только расчёт: без зубьев, КПД и оценки прочности.",
                "i={:.3} · pₓ={:.3}, lead={:.3} mm · γ={:.3}° · mₙ={:.3} mm, αₙ={:.3}° · root Ø {:.3}/{:.3} mm. Calculation only: no teeth, no efficiency, no strength rating.",
                r.ratio,
                r.axial_pitch,
                r.lead,
                r.lead_angle_deg,
                r.normal_module,
                r.normal_pressure_angle_deg,
                r.root_diameter[0],
                r.root_diameter[1]
            );
            let cylindrical_za = form == "cylindrical" && profile == "za";
            let report_type = if form == "globoid" {
                "globoid_worm_reference"
            } else {
                "cylindrical_worm_reference"
            };
            let method = if form == "globoid" {
                "hindley_hourglass_zero_shift_numeric_draft_v1"
            } else if cylindrical_za {
                "axial_module_zero_shift_v1"
            } else {
                "cylindrical_form_class_zero_shift_numeric_draft_v1"
            };
            let standards = if cylindrical_za {
                standards::za(spec, &r)
            } else {
                json!({"status":"not_applicable_to_selected_form_class","basis":"ZA applicability is not inherited"})
            };
            Ok((
                json!({"format":1,"type":report_type,"method":method,"geometry_generated":false,"rated":false,"input":spec_json,"ratio":r.ratio,"diameter_factor":r.diameter_factor,"lead_angle_deg":r.lead_angle_deg,"axial_pitch_mm":r.axial_pitch,"lead_mm":r.lead,"normal_module_mm":r.normal_module,"normal_pressure_angle_deg":r.normal_pressure_angle_deg,"center_mm":r.center,"reference_diameters_mm":r.reference_diameter,"root_diameters_mm":r.root_diameter,"worm_tip_diameter_mm":r.worm_tip_diameter,"wheel_throat_diameter_mm":r.wheel_throat_diameter,"wheel_throat_radius_mm":r.wheel_throat_radius,"standards":standards}),
                trf!("a={:.3} мм", "a={:.3} mm", r.center),
                hint,
            ))
        }
        _ => Err(invalid(
            "entry",
            tr("Неизвестная команда GearLab.", "Unknown GearLab command."),
        )),
    }
}

pub(super) fn fields(entry: &str, params: &str) -> Result<String, PluginError> {
    let original = input(params)?;
    let normalized = normalize(entry, &original);
    let patch = match normalized {
        Err(error) => json!({"reference_result":{"value":tr("Проверьте ввод", "Check the input"),"hint":error.message}}),
        Ok((effective, v)) if effective == "spatial-layout" => {
            match crate::spatial_layout::Layout::solve(&v) {
                Ok(layout) => {
                    let (_, value, hint) = layout.report();
                    let action = if workflow::attached(&v) {
                        return Ok(json!({"reference_result":{"value":tr("Только расчёт", "Calculation only"),"hint":tr("Команда совместимости не строит документ и не использует базы привязки.", "The compatibility command does not build a document and does not use attachment datums.")}}).to_string());
                    } else if entry == "spatial-layout" {
                        tr("Только расчёт, без построения.", "Calculation only, no build.")
                    } else {
                        tr("Команда совместимости возвращает только расчёт.", "The compatibility command returns only the calculation.")
                    };
                    json!({"reference_result":{"value":value,"hint":format!("{hint} {action}")}})
                }
                Err(error) => {
                    json!({"reference_result":{"value":tr("Проверьте ввод", "Check the input"),"hint":error.message}})
                }
            }
        }
        Ok((effective, v)) => match solve(&effective, &v) {
            Ok((report, value, hint)) => {
                let mut hint = if effective == "bevel-draft" {
                    hint.replace(
                        tr(
                            "Только расчёт: без зубьев и оценки прочности.",
                            "Calculation only: no teeth and no strength rating.",
                        ),
                        tr(
                            "3D-черновик по сферической эвольвенте. Прочность и изготовляемость не проверяются.",
                            "3D draft on the spherical involute. Strength and manufacturability are not verified.",
                        ),
                    )
                } else if effective == "bevel-octoid" {
                    hint.replace(
                        tr(
                            "Только расчёт: без зубьев и оценки прочности.",
                            "Calculation only: no teeth and no strength rating.",
                        ),
                        tr(
                            "Октоидная боковая поверхность; переход к впадине приближённый. Без оценки прочности.",
                            "Octoid flank surface; the transition to the root is approximate. No strength rating.",
                        ),
                    )
                } else if effective == "worm-za-draft" {
                    let text = if v["worm_form"].as_str() == Some("globoid") {
                        tr(
                            "3D только для правого глобоидного червяка; численная форма-класс модель без TCA.",
                            "3D only for a right-hand globoid worm; numeric form-class model without TCA.",
                        )
                    } else if v["worm_profile"].as_str() == Some("za") {
                        tr(
                            "3D только для правого червяка ZA; колесо — точки огибающей в отчёте.",
                            "3D only for a right-hand ZA worm; the wheel is envelope points in the report.",
                        )
                    } else {
                        tr(
                            "3D только для правого цилиндрического червяка выбранного класса; колесо — точки огибающей в отчёте.",
                            "3D only for a right-hand cylindrical worm of the selected class; the wheel is envelope points in the report.",
                        )
                    };
                    hint.replace(
                        tr(
                            "Только расчёт: без зубьев, КПД и оценки прочности.",
                            "Calculation only: no teeth, no efficiency, no strength rating.",
                        ),
                        text,
                    )
                } else if effective == "worm-za-pair" {
                    let text = if v["worm_form"].as_str() == Some("globoid") {
                        tr(
                            "3D-пара глобоидного червяка и колеса по численной огибающей; без TCA, КПД и прочности.",
                            "3D pair of a globoid worm and wheel on the numeric envelope; no TCA, efficiency, or strength.",
                        )
                    } else if v["worm_profile"].as_str() == Some("za") {
                        tr(
                            "3D-пара ZA: правая нарезка и колесо по огибающей; прочность не рассчитывается.",
                            "ZA 3D pair: right-hand thread and wheel on the envelope; strength is not computed.",
                        )
                    } else {
                        tr(
                            "3D-пара цилиндрического червяка выбранного класса и колеса по численной огибающей; прочность не рассчитывается.",
                            "3D pair of a cylindrical worm of the selected class and wheel on the numeric envelope; strength is not computed.",
                        )
                    };
                    hint.replace(
                        tr(
                            "Только расчёт: без зубьев, КПД и оценки прочности.",
                            "Calculation only: no teeth, no efficiency, no strength rating.",
                        ),
                        text,
                    )
                } else {
                    hint
                };
                if effective.starts_with("worm-za") {
                    let mut check = report.clone();
                    let pair = effective == "worm-za-pair";
                    let validation = if v["worm_form"].as_str() == Some("globoid") {
                        crate::globoid_cad::prepare(&v, &mut check, pair).map(|_| ())
                    } else {
                        crate::za_cad::validate_for_dialog(&v, &mut check, pair)
                    };
                    if let Err(error) = validation {
                        let reason = match error {
                            PluginError::InvalidInput(failure) => failure.reason,
                            other => other.to_string(),
                        };
                        return Ok(
                            json!({"reference_result":{"value":tr("3D недоступно", "3D unavailable"),"hint":reason}})
                                .to_string(),
                        );
                    }
                }
                if let Some(limit) =
                    report["standards"]["face_width"]["recommended_max_mm"].as_f64()
                {
                    let status =
                        if report["standards"]["face_width"]["status"] == "above_recommendation" {
                            tr("Выше рекомендации", "Above the recommendation")
                        } else {
                            tr("Проверена рекомендация", "Recommendation checked")
                        };
                    hint.push_str(&trf!(
                        " {status} ГОСТ 19624-74: ширина до {limit:.3} мм.",
                        " {status} GOST 19624-74: width up to {limit:.3} mm."
                    ));
                } else if matches!(
                    effective.as_str(),
                    "bevel-reference" | "bevel-draft" | "bevel-octoid"
                ) {
                    hint.push_str(tr(
                        " Рекомендация ГОСТ 19624-74 для этой ширины не применена: вне области стандарта.",
                        " The GOST 19624-74 recommendation was not applied for this width: outside the standard's scope.",
                    ));
                } else if effective.starts_with("worm") {
                    let shift = &report["standards"]["profile_shift"];
                    if shift["status"] == "outside_calculated_limits" {
                        hint.push_str(&trf!(
                            " При введённом αₓ нулевое смещение вне расчётных границ: x_min={:.3}.",
                            " At the entered αₓ zero shift is outside the computed bounds: x_min={:.3}.",
                            shift["minimum_no_undercut"].as_f64().unwrap_or(f64::NAN)
                        ));
                    }
                }
                hint.push_str(if effective.ends_with("-reference") {
                    tr(
                        " Запуск возвращает только расчёт, без предпросмотра и изменения документа.",
                        " Run returns only the calculation, without a preview or document change.",
                    )
                } else if workflow::attached(&v) && effective == "worm-za-draft" {
                    tr(
                        " Отдельный червяк нельзя привязать как передачу. Выберите построение пары или режим отдельных деталей.",
                        " A lone worm cannot be attached as a transmission. Choose the pair build or the separate-parts mode.",
                    )
                } else if workflow::attached(&v) {
                    tr(
                        " Предпросмотр показывает детали на выбранных базах без связей. При построении будут созданы опоры, сопряжения и исследование движения.",
                        " The preview shows parts on the selected datums without joints. Building will create mounts, joints, and a motion study.",
                    )
                } else if workflow::parts(&v) {
                    tr(
                        " Отдельные детали в новом пустом документе: без сопряжений, связи и исследования движения.",
                        " Separate parts in a new empty document: no joints, mates, or motion study.",
                    )
                } else {
                    tr(
                        " Предпросмотр: точная B-rep геометрия во временном документе. Для построения нужен новый пустой документ.",
                        " Preview: exact B-rep geometry in a temporary document. Building needs a new empty document.",
                    )
                });
                json!({"reference_result":{"value":value,"hint":hint}})
            }
            Err(error) => {
                json!({"reference_result":{"value":tr("Проверьте ввод", "Check the input"),"hint":error.message}})
            }
        },
    };
    Ok(patch.to_string())
}

pub(super) fn run(entry: &str, params: &str) -> Result<String, PluginError> {
    let original = input(params)?;
    workflow::validate(&original)?;
    let (effective, v) = normalize(entry, &original).map_err(field)?;
    if crate::manufacture::enabled(&v)
        && !matches!(effective.as_str(), "bevel-draft" | "bevel-octoid" | "bevel-spatial" | "worm-za-pair")
    {
        return Err(crate::manufacture::unsupported());
    }
    if effective == "spatial-layout" {
        let layout = crate::spatial_layout::Layout::solve(&v).map_err(field)?;
        return Ok(layout.report().0.to_string());
    }
    let (mut report, _, _) = solve(&effective, &v).map_err(field)?;
    if entry == "bevel-family" {
        report["input"]["bevel_style"] = v["bevel_style"].clone();
    }
    if entry == "worm-family" {
        report["input"]["worm_style"] = v["worm_style"].clone();
    }
    if effective == "bevel-spatial" {
        return crate::spatial_layout::run(&v, report);
    }
    if matches!(effective.as_str(), "bevel-draft" | "bevel-octoid") {
        return crate::bevel_cad::run(&v, report, effective == "bevel-octoid");
    }
    if matches!(effective.as_str(), "worm-za-draft" | "worm-za-pair") {
        let pair = effective == "worm-za-pair";
        return if v["worm_form"].as_str() == Some("globoid") {
            crate::globoid_cad::run(&v, report, pair)
        } else {
            crate::za_cad::run(&v, report, pair)
        };
    }
    Ok(report.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{Lang, with_test_lang};

    #[test]
    fn za_width_hook_gives_localized_recovery_and_full_prepare_keeps_the_estimate() {
        let params = json!({
            "worm_length_mm": 40,
            "wheel_face_width_mm": 38,
            "wheel_blank_width_mm": 40,
        });
        let (entry, normalized) = normalize("worm-family", &params).unwrap();
        for (lang, status, throat, rim, blank) in [
            (
                Lang::Ru,
                "3D недоступно",
                "ширина меньше диаметра горловины",
                "Уменьшите ширину зубчатого венца",
                "увеличьте ширину заготовки",
            ),
            (
                Lang::En,
                "3D unavailable",
                "width smaller than the throat diameter",
                "Reduce the toothed rim width",
                "increase the blank width",
            ),
        ] {
            with_test_lang(lang, || {
                let patch: Value =
                    serde_json::from_str(&fields("worm-family", &params.to_string()).unwrap())
                        .unwrap();
                let result = &patch["reference_result"];
                assert_eq!(result["value"], status);
                let hint = result["hint"].as_str().unwrap();
                for phrase in [throat, rim, blank] {
                    assert!(hint.contains(phrase), "{hint}");
                }
                let (mut report, _, _) = solve(&entry, &normalized).unwrap();
                let Err(PluginError::InvalidInput(failure)) =
                    crate::za_cad::validate_for_dialog(&normalized, &mut report, true)
                else {
                    panic!("expected an invalid width in the dialog validator");
                };
                assert_eq!(failure.field, "wheel_face_width_mm");
                assert_eq!(failure.reason, hint);
                assert!(report.get("wheel_max_face_width_mm").is_none());
            });
        }

        with_test_lang(Lang::Ru, || {
            let (mut report, _, _) = solve(&entry, &normalized).unwrap();
            let Err(PluginError::InvalidInput(failure)) =
                crate::za_cad::prepare(&normalized, &mut report, true)
            else {
                panic!("expected an invalid width in full preparation");
            };
            assert_eq!(failure.field, "wheel_face_width_mm");
            assert!(failure.reason.contains("около 25.3 мм"), "{}", failure.reason);
            assert_eq!(report["wheel_max_face_width_mm"], 25.3);
        });
    }

    #[test]
    fn bevel_width_uses_both_limits_without_blocking_draft() {
        let (default, _, _) = solve("bevel-reference", &json!({})).unwrap();
        assert_eq!(
            default["standards"]["face_width"]["status"],
            "within_recommendation"
        );
        let (report, _, _) = solve("bevel-reference", &json!({"face_width_mm":22})).unwrap();
        let width = &report["standards"]["face_width"];
        assert_eq!(width["status"], "above_recommendation");
        assert!((width["recommended_max_mm"].as_f64().unwrap() - 20.1246117975).abs() < 1e-9);
        let (report, _, _) = solve(
            "bevel-reference",
            &json!({"pinion_teeth": 40, "wheel_teeth": 80, "face_width_mm": 30}),
        )
        .unwrap();
        assert_eq!(
            report["standards"]["face_width"]["recommended_max_mm"],
            30.0
        );
        assert_eq!(
            report["standards"]["face_width"]["status"],
            "within_recommendation"
        );
        let (report, _, _) = solve(
            "bevel-reference",
            &json!({"outer_module_mm": 1, "face_width_mm": 5}),
        )
        .unwrap();
        assert_eq!(report["standards"]["face_width"]["status"], "out_of_scope");
        assert!(report["standards"]["face_width"]["recommended_max_mm"].is_null());
        let patch: Value =
            serde_json::from_str(&fields("bevel-octoid", "{\"face_width_mm\":22}").unwrap())
                .unwrap();
        assert!(
            patch["reference_result"]["hint"]
                .as_str()
                .unwrap()
                .contains("Выше рекомендации ГОСТ 19624-74")
        );
    }

    #[test]
    fn za_nominals_do_not_replace_draft_dimensions_or_set_threaded_length() {
        let (report, _, _) = solve("worm-reference", &json!({})).unwrap();
        let standards = &report["standards"];
        assert!(
            (standards["nominal_za"]["worm_root_diameter_mm"]
                .as_f64()
                .unwrap()
                - 36.8)
                .abs()
                < 1e-9
        );
        assert_eq!(report["root_diameters_mm"][0], 36.5);
        assert_eq!(
            standards["profile_shift"]["status"],
            "within_calculated_limits"
        );
        assert_eq!(standards["threaded_length"]["status"], "manual_review");
        assert!(standards["threaded_length"]["minimum_mm"].is_null());
        let (report, _, _) = solve(
            "worm-reference",
            &json!({"starts":3,"worm_reference_diameter_mm":15,"wheel_teeth":12}),
        )
        .unwrap();
        assert_eq!(
            report["standards"]["profile_shift"]["status"],
            "outside_calculated_limits"
        );
        assert!(
            (report["standards"]["nominal_za"]["root_clearance_worm_mm"]
                .as_f64()
                .unwrap()
                - 0.5144957554)
                .abs()
                < 1e-9
        );
    }

    #[test]
    fn za_profile_shift_uses_the_selected_axial_angle() {
        for (angle, expected, status) in [
            (15.0, 0.19615242, "outside_calculated_limits"),
            (20.0, -0.40373334, "within_calculated_limits"),
        ] {
            let (report, _, _) = solve(
                "worm-reference",
                &json!({"wheel_teeth":24,"axial_pressure_angle_deg":angle}),
            )
            .unwrap();
            let shift = &report["standards"]["profile_shift"];
            assert!((shift["minimum_no_undercut"].as_f64().unwrap() - expected).abs() < 1e-7);
            assert_eq!(shift["status"], status);
            assert_eq!(report["input"]["axial_pressure_angle_deg"], angle);
            assert_eq!(report["input"]["wheel_profile_shift"], 0);
            assert_eq!(
                report["standards"]["nominal_za"]["axial_pressure_angle_deg"],
                20.0
            );
        }
    }

    #[test]
    fn family_routes_defaults_and_invalid_selectors_are_explicit() {
        let (effective, v) = normalize("worm-family", &json!({})).unwrap();
        assert_eq!(effective, "worm-za-pair");
        assert_eq!(v["worm_depth_system"], "gost");
        assert_eq!(v["worm_style"], "pair");
        let (effective, v) = normalize("worm-family", &json!({"worm_style":"worm"})).unwrap();
        assert_eq!(effective, "worm-za-draft");
        assert_eq!(v["worm_style"], "worm");
        assert!(normalize("worm-family", &json!({"worm_style":"wheel"})).is_err());
        assert!(normalize("bevel-family", &json!({"bevel_style":"octoid"})).is_ok());
        assert!(normalize("bevel-family", &json!({"bevel_style":"spherical"})).is_ok());
        for style in ["oblique", "circular", "hypoid"] {
            let (effective, v) = normalize("bevel-family", &json!({"bevel_style":style})).unwrap();
            assert_eq!(effective, "bevel-spatial");
            assert_eq!(v["family"], style);
        }
        assert!(normalize("bevel-family", &json!({"bevel_style":"beveI"})).is_err());
        assert!(normalize("worm-family", &json!({"worm_depth_system":"iso"})).is_err());
    }

    #[test]
    fn worm_family_default_is_gost_while_legacy_default_remains_khk() {
        let (_, family) = normalize("worm-family", &json!({})).unwrap();
        let (_, _, _) = solve("worm-za-pair", &family).unwrap();
        let spec = worm_input(&family).unwrap();
        assert_eq!(spec.depth_system, worm::DepthSystem::Gost);
        let legacy = worm_input(&json!({})).unwrap();
        assert_eq!(legacy.depth_system, worm::DepthSystem::Khk);
    }

    #[test]
    fn reference_is_not_constrained_by_cad_start_or_tooth_limits() {
        let (report, _, _) =
            solve("worm-reference", &json!({"starts":5,"wheel_teeth":120})).unwrap();
        assert_eq!(report["input"]["starts"], 5);
        assert_eq!(report["input"]["wheel_teeth"], 120);
        let (_, v) = normalize("worm-family", &json!({"starts":5})).unwrap();
        let (mut draft, _, _) = solve("worm-za-pair", &v).unwrap();
        let Err(err) = crate::za_cad::prepare(&v, &mut draft, true) else {
            panic!("five-start CAD worm accepted");
        };
        assert!(err.to_string().contains("starts") || err.to_string().contains("заход"));
    }

    #[test]
    fn pure_cad_preparation_rejects_short_length_before_any_host_write() {
        let (_, v) = normalize("worm-family", &json!({"worm_length_mm":5})).unwrap();
        let (mut report, _, _) = solve("worm-za-pair", &v).unwrap();
        let Err(err) = crate::za_cad::prepare(&v, &mut report, true) else {
            panic!("short ZA length accepted");
        };
        assert!(err.to_string().contains(" worm_length_mm") || err.to_string().contains("длин"));
    }
    #[test]
    fn zc_default_pair_prepares_and_folded_curvature_names_the_tool_radius() {
        let (_, v) = normalize(
            "worm-family",
            &json!({"worm_profile":"zc","tool_arc_radius_mm":100.0}),
        )
        .unwrap();
        let (mut report, _, _) = solve("worm-za-pair", &v).unwrap();
        let prepared = crate::za_cad::prepare(&v, &mut report, true).unwrap();
        assert!(
            report["wheel_sections"]
                .as_array()
                .is_some_and(|s| s.len() >= 5)
        );
        drop(prepared);

        let (_, v) = normalize(
            "worm-family",
            &json!({"worm_profile":"zc","tool_arc_radius_mm":20.0}),
        )
        .unwrap();
        let (mut report, _, _) = solve("worm-za-pair", &v).unwrap();
        let err = crate::za_cad::prepare(&v, &mut report, true)
            .err()
            .expect("folded ZC pair accepted");
        let text = err.to_string();
        assert!(text.contains("tool_arc_radius_mm"), "{text}");
        assert!(text.contains("100"), "{text}");
    }

    #[test]
    fn worm_fields_report_unavailable_3d_with_the_specific_reason() {
        let patch: Value =
            serde_json::from_str(&fields("worm-family", r#"{"worm_length_mm":5}"#).unwrap())
                .unwrap();
        assert_eq!(patch["reference_result"]["value"], "3D недоступно");
        let hint = patch["reference_result"]["hint"].as_str().unwrap();
        assert!(
            hint.contains("длин") || hint.contains("Контакт выходит"),
            "{hint}"
        );
        assert!(!hint.contains("a=67"), "{hint}");
        assert!(!hint.contains("InvalidInput"), "{hint}");
    }

    #[test]
    fn worm_fields_show_selected_roots_and_actual_shift_warning() {
        let patch: Value = serde_json::from_str(
            &fields(
                "worm-reference",
                r#"{"wheel_teeth":24,"axial_pressure_angle_deg":15}"#,
            )
            .unwrap(),
        )
        .unwrap();
        let hint = patch["reference_result"]["hint"].as_str().unwrap();
        assert!(hint.contains("x_min=0.196"), "{hint}");
        assert!(hint.contains("Ø впадин 36.500/64.500"), "{hint}");

        let legacy: Value = serde_json::from_str(&fields("worm-reference", "{}").unwrap()).unwrap();
        let family: Value = serde_json::from_str(&fields("worm-family", "{}").unwrap()).unwrap();
        let legacy_hint = legacy["reference_result"]["hint"].as_str().unwrap();
        let family_hint = family["reference_result"]["hint"].as_str().unwrap();
        assert!(
            legacy_hint.contains("Ø впадин 36.500/82.500"),
            "{legacy_hint}"
        );
        assert!(
            family_hint.contains("Ø впадин 36.800/82.800"),
            "{family_hint}"
        );
    }

    #[test]
    fn whole_accepts_integral_numbers_and_rejects_fractional_or_out_of_range() {
        assert_eq!(whole(&json!({"x": 24}), "x", 2).unwrap(), 24);
        assert_eq!(whole(&json!({"x": 24.0}), "x", 2).unwrap(), 24);
        assert!(whole(&json!({"x": 24.5}), "x", 2).is_err());
        assert!(whole(&json!({"x": -1}), "x", 2).is_err());
        assert!(whole(&json!({"x": 4294967296u64}), "x", 2).is_err());
        assert!(whole(&json!({"x": "24"}), "x", 2).is_err());
    }
}
