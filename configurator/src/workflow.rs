//! Launcher context and read-only preflight shared by the family builders.
use crate::spur::{tr, trf};
use crate::{PluginError, attachment, field, host, invalid, preview, reference};
use serde_json::{Value, json};

pub(super) use crate::attachment::binding_feedback;

const TARGETS: [(&str, &str); 6] = [
    ("new-cylindrical", "spur"),
    ("new-bevel", "bevel-family"),
    ("new-worm", "worm-family"),
    ("new-planetary", "planetary-draft"),
    ("new-cycloidal", "cycloidal-draft"),
    ("new-rack", "rack-pinion"),
];

pub(super) fn target(entry: &str) -> Option<&'static str> {
    TARGETS.iter().find(|(id, _)| *id == entry).map(|p| p.1)
}

pub(super) fn parts(v: &Value) -> bool {
    v["build_mode"] == "parts"
}

pub(super) fn attached(v: &Value) -> bool {
    v["build_mode"] == "attached"
}

pub(super) fn seat_limit(entry: &str) -> Option<usize> {
    match entry {
        "spur" | "bevel-family" | "worm-family" => Some(2),
        "rack-pinion" | "planetary-draft" | "cycloidal-draft" => Some(1),
        _ => None,
    }
}

fn selection_picks(v: &Value, key: &str, kinds: &[&str]) -> Option<usize> {
    let Some(value) = v.get(key) else {
        return Some(0);
    };
    let picks = value.as_array()?;
    picks
        .iter()
        .all(|pick| {
            pick["type"]
                .as_str()
                .or_else(|| pick["kind"].as_str())
                .is_some_and(|kind| kinds.contains(&kind))
                && pick["body"]
                    .as_str()
                    .is_some_and(|name| !name.trim().is_empty())
                && pick["index"].as_u64().is_some()
        })
        .then_some(picks.len())
}

pub(super) fn seat_count(v: &Value, limit: usize) -> Result<usize, PluginError> {
    selection_picks(v, "seat_picks", &["face", "edge"])
        .filter(|count| *count <= limit)
        .ok_or_else(|| {
            field(invalid(
                "seat_picks",
                trf!(
                    "Очистите выбор и укажите до {limit} плоских уступов, торцов или круглых кромок.",
                    "Clear the list and pick up to {limit} planar shoulders, ends or round rims."
                ),
            ))
        })
}

pub(super) fn validate(v: &Value) -> Result<(), PluginError> {
    // The GUI may serialize an unseeded hidden string as "".
    let mode = v.get("build_mode").map_or(Some(""), Value::as_str);
    if !matches!(mode, Some("" | "parts" | "attached")) {
        return Err(field(invalid(
            "build_mode",
            tr("Неизвестный режим построения.", "Unknown build mode."),
        )));
    }
    if mode != Some("") && v.get("axis_binding").is_some_and(|b| b != "") {
        return Err(field(invalid(
            "axis_binding",
            tr(
                "Старую привязку к осям нельзя совмещать с режимом построения.",
                "The legacy axis binding cannot be combined with a build mode.",
            ),
        )));
    }
    if !attached(v)
        && (["attachment_binding", "attachment_revision"]
            .iter()
            .any(|key| v.get(key).is_some_and(|value| value != ""))
            || v.get("attachment_picks")
                .is_some_and(|value| !value.as_array().is_some_and(Vec::is_empty)))
    {
        return Err(field(invalid(
            "build_mode",
            tr(
                "Выбранные базы требуют режима установки на валы.",
                "Selected references require Attach to model mode.",
            ),
        )));
    }
    let seats = seat_count(v, 2)?;
    let join = v
        .get("join_selected")
        .map_or(Some(false), Value::as_bool)
        .ok_or_else(|| {
            field(invalid(
                "join_selected",
                tr(
                    "Укажите Да или Нет для объединения.",
                    "Set the join checkbox to true or false.",
                ),
            ))
        })?;
    let targets = selection_picks(v, "join_target", &["face"])
        .filter(|count| *count <= 1)
        .ok_or_else(|| {
            field(invalid(
                "join_target",
                tr(
                    "Укажите одну грань существующего вала.",
                    "Pick a single face on an existing shaft.",
                ),
            ))
        })?;
    if !attached(v) && (seats > 0 || join || targets > 0) {
        return Err(field(invalid(
            "build_mode",
            tr(
                "Осевые упоры и объединение доступны в режиме «Привязать к модели».",
                "Axial seats and joining require Attach to model mode.",
            ),
        )));
    }
    if join && targets != 1 {
        return Err(field(invalid(
            "join_target",
            tr(
                "Для объединения выберите одну грань существующего вала.",
                "To join, pick one face on the existing shaft.",
            ),
        )));
    }
    if !join && targets != 0 && v.get("join_selected").is_none() {
        return Err(field(invalid(
            "join_selected",
            tr(
                "Для выбранного тела явно включите объединение или передайте пустой список.",
                "Explicitly enable joining for the picked body or omit the target.",
            ),
        )));
    }
    Ok(())
}

pub(super) fn open(entry: &str, params: &str) -> Result<String, PluginError> {
    if preview::active()? {
        return Ok(json!({"preview":true,"preview_geometry":false}).to_string());
    }
    let v = reference::input(params)?;
    validate(&v)?;
    let mut seed = json!({"build_mode":if attached(&v) { "attached" } else { "parts" }});
    if attached(&v) {
        attachment::seed_context(&mut seed, entry)?;
        if entry == "spur" {
            seed["layout"] = json!("shafts");
        }
    }
    crate::i18n::open_family(entry, &seed)?;
    Ok(json!({"opened":entry}).to_string())
}

pub(super) fn launcher_fields(params: &str) -> Result<String, PluginError> {
    let v = reference::input(params)?;
    Ok(if attached(&v) {
        json!({"build_mode":{"hint":tr(
            "Активируйте корень сборки. Выделите базы по порядку или выберите их в форме передачи.",
            "Activate the assembly root. Preselect references in order or pick them in the family form.",
        )}}).to_string()
    } else {
        "{}".into()
    })
}

pub(super) fn hide_context(entry: &str, patch: String) -> Result<String, PluginError> {
    if !TARGETS.iter().any(|(_, family)| *family == entry) {
        return Ok(patch);
    }
    let mut patch = reference::input(&patch)?;
    for key in ["build_mode", "attachment_revision", "attachment_binding"] {
        patch[key]["visible"] = json!(false);
    }
    Ok(patch.to_string())
}

fn items<'a>(v: &'a Value, key: &str) -> Result<&'a [Value], PluginError> {
    v[key]
        .as_array()
        .map(Vec::as_slice)
        .ok_or_else(|| PluginError::Trap(format!("GearLab preflight: missing {key}")))
}

fn reserved_names(names: &[&str]) -> Vec<String> {
    let mut reserved: Vec<_> = names.iter().map(|name| name.to_string()).collect();
    reserved.push("GearLab mount 1".into());
    if !names.contains(&"Sun") && !names.contains(&"Stator") {
        reserved.push("GearLab mount 2".into());
    }
    for &name in names {
        match name {
            "Ring" | "Stator" => reserved.push(format!("{name} fixed")),
            "Rack" => reserved.push("Rack slide".into()),
            "Cycloid disk" => reserved.push("Disk spin".into()),
            "Worm ZA" => {}
            _ => reserved.push(format!("{name} shaft")),
        }
    }
    reserved
}

fn free_names(tree: &Value, joints: &Value, names: &[&str]) -> Result<(), PluginError> {
    let reserved = reserved_names(names);
    let check = |name: &Value, occurrence: bool| {
        let name = name
            .as_str()
            .ok_or_else(|| PluginError::Trap("GearLab preflight: missing name".into()))?;
        // Occurrence labels default to "Component:1", independently of the definition name.
        let base = if occurrence {
            name.rsplit_once(':')
                .filter(|(_, n)| n.parse::<u64>().is_ok())
                .map_or(name, |p| p.0)
        } else {
            name
        };
        if reserved.iter().any(|r| r.eq_ignore_ascii_case(base)) {
            Err(field(invalid(
                "document",
                trf!(
                    "Имя «{name}» уже занято. GearLab не заменяет существующие объекты.",
                    "The name ‘{name}’ is already in use. GearLab does not replace existing objects."
                ),
            )))
        } else {
            Ok(())
        }
    };
    for c in items(tree, "components")? {
        check(&c["name"], false)?;
        for b in items(c, "bodies")? {
            check(b, false)?;
        }
        for occ in items(c, "occurrences")? {
            check(&occ["name"], true)?;
        }
    }
    for joint in items(joints, "joints")? {
        check(&joint["name"], false)?;
    }
    Ok(())
}

pub(super) fn guard(v: &Value, names: &[&str], is_preview: bool) -> Result<(), PluginError> {
    validate(v)?;
    if !attached(v) {
        return if is_preview {
            Ok(())
        } else {
            crate::require_blank_document()
        };
    }
    let tree = host("component.list", json!({"compact":true,"bodies":true}))?;
    require_root(&tree)?;
    free_names(&tree, &host("joint.list", json!({}))?, names)?;
    require_no_mechanism(&host("storage.get", json!({}))?)
}

fn require_root(tree: &Value) -> Result<(), PluginError> {
    if tree["active"].as_u64() != Some(0) || !items(tree, "pending_moves")?.is_empty() {
        return Err(field(invalid(
            "document",
            tr(
                "Активируйте корень и завершите перемещения перед привязкой.",
                "Activate the assembly root and finish pending moves before attaching.",
            ),
        )));
    }
    Ok(())
}

fn require_no_mechanism(storage: &Value) -> Result<(), PluginError> {
    if !storage["document"].is_null() {
        return Err(field(invalid(
            "document",
            tr(
                "В документе уже сохранена передача GearLab.",
                "This document already contains a GearLab mechanism.",
            ),
        )));
    }
    Ok(())
}

pub(super) fn parents(att: Option<&attachment::Attachment>) -> Result<[u64; 2], PluginError> {
    match att {
        Some(att) => att
            .mounts()?
            .try_into()
            .map_err(|_| PluginError::Trap("Expected two shaft mounts".into())),
        None => Ok([0, 0]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modes_and_legacy_binding_do_not_fall_back_on_bad_input() {
        assert!(parts(&json!({"build_mode":"parts"})));
        assert!(attached(&json!({"build_mode":"attached"})));
        for v in [
            json!({}),
            json!({"axis_binding":"old"}),
            json!({"build_mode":"","axis_binding":""}),
            json!({"build_mode":"attached","axis_binding":""}),
        ] {
            validate(&v).unwrap();
        }
        for v in [
            json!({"build_mode":null}),
            json!({"build_mode":"part"}),
            json!({"build_mode":3}),
            json!({"build_mode":"parts","axis_binding":"old"}),
            json!({"attachment_binding":"lost mode"}),
        ] {
            assert!(validate(&v).is_err(), "{v}");
        }
    }

    #[test]
    fn seats_and_join_targets_require_explicit_attached_inputs() {
        let face = json!({"type":"face","body":"Shaft","index":1});
        let edge = json!({"type":"edge","body":"Shaft","index":2});
        for values in [
            json!({"build_mode":"parts","seat_picks":[],"join_selected":false,"join_target":[]}),
            json!({"build_mode":"attached","seat_picks":[edge]}),
            json!({"build_mode":"attached","join_selected":true,"join_target":[face]}),
            json!({"build_mode":"attached","join_selected":false,"join_target":[face]}),
        ] {
            validate(&values).unwrap();
        }
        for (values, key) in [
            (json!({"seat_picks":[face]}), "build_mode"),
            (
                json!({"build_mode":"parts","join_selected":true,"join_target":[face]}),
                "build_mode",
            ),
            (json!({"join_target":[face]}), "build_mode"),
            (
                json!({"build_mode":"attached","join_selected":"true"}),
                "join_selected",
            ),
            (
                json!({"build_mode":"attached","join_target":[face]}),
                "join_selected",
            ),
            (
                json!({"build_mode":"parts","join_selected":false,"join_target":[face]}),
                "build_mode",
            ),
            (
                json!({"build_mode":"attached","join_selected":false,"join_target":[edge]}),
                "join_target",
            ),
            (
                json!({"build_mode":"attached","join_selected":false,"join_target":[face,face]}),
                "join_target",
            ),
            (
                json!({"build_mode":"attached","join_selected":true}),
                "join_target",
            ),
            (
                json!({"build_mode":"attached","join_selected":true,"join_target":[face,face]}),
                "join_target",
            ),
            (
                json!({"build_mode":"attached","join_selected":true,"join_target":[edge]}),
                "join_target",
            ),
            (
                json!({"build_mode":"attached","join_selected":true,"join_target":[{"type":"face"}]}),
                "join_target",
            ),
            (
                json!({"build_mode":"attached","seat_picks":null}),
                "seat_picks",
            ),
            (
                json!({"build_mode":"attached","seat_picks":[face,face,face]}),
                "seat_picks",
            ),
        ] {
            assert!(
                matches!(validate(&values), Err(PluginError::InvalidInput(error)) if error.field == key),
                "{values}"
            );
        }
        let pair = json!({"seat_picks":[face,edge]});
        assert_eq!(seat_count(&pair, seat_limit("spur").unwrap()).unwrap(), 2);
        assert!(seat_count(&pair, seat_limit("planetary-draft").unwrap()).is_err());
    }

    #[test]
    fn validation_and_preflight_use_the_active_language_and_original_fields() {
        use crate::i18n::{Lang, with_test_lang};

        let cases = [
            (
                "build_mode",
                "Неизвестный режим построения.",
                "Unknown build mode.",
            ),
            (
                "axis_binding",
                "Старую привязку к осям нельзя совмещать с режимом построения.",
                "The legacy axis binding cannot be combined with a build mode.",
            ),
            (
                "build_mode",
                "Выбранные базы требуют режима установки на валы.",
                "Selected references require Attach to model mode.",
            ),
            (
                "document",
                "Имя «pINion:1» уже занято. GearLab не заменяет существующие объекты.",
                "The name ‘pINion:1’ is already in use. GearLab does not replace existing objects.",
            ),
            (
                "document",
                "Активируйте корень и завершите перемещения перед привязкой.",
                "Activate the assembly root and finish pending moves before attaching.",
            ),
            (
                "document",
                "Активируйте корень и завершите перемещения перед привязкой.",
                "Activate the assembly root and finish pending moves before attaching.",
            ),
            (
                "document",
                "В документе уже сохранена передача GearLab.",
                "This document already contains a GearLab mechanism.",
            ),
        ];
        for lang in [Lang::Ru, Lang::En] {
            with_test_lang(lang, || {
                let failures = [
                    validate(&json!({"build_mode":"unknown"})),
                    validate(&json!({"build_mode":"parts","axis_binding":"existing"})),
                    validate(
                        &json!({"build_mode":"parts","attachment_picks":[{"type":"axis","name":"X"}]}),
                    ),
                    free_names(
                        &json!({"components":[{"name":"Housing","bodies":[],
                        "occurrences":[{"name":"pINion:1"}]}]}),
                        &json!({"joints":[]}),
                        &["Pinion", "Wheel"],
                    ),
                    require_root(&json!({"active":1,"pending_moves":[]})),
                    require_root(&json!({"active":0,"pending_moves":[2]})),
                    require_no_mechanism(&json!({"document":{"build_mode":"attached"}})),
                ];
                for (failure, (field, ru, en)) in failures.into_iter().zip(cases) {
                    let PluginError::InvalidInput(error) = failure.unwrap_err() else {
                        panic!("expected field error for {field}");
                    };
                    assert_eq!(error.field, field);
                    assert_eq!(error.reason, if lang == Lang::Ru { ru } else { en });
                }
            });
        }
    }

    #[test]
    fn family_hook_preserves_values_and_picks() {
        let patch =
            r#"{"attachment_revision":{"hint":"test"},"attachment_picks":{"visible":true}}"#;
        let v = reference::input(&hide_context("spur", patch.into()).unwrap()).unwrap();
        assert_eq!(
            v["attachment_revision"],
            json!({"hint":"test","visible":false})
        );
        assert_eq!(v["attachment_picks"]["visible"], true);
        assert!(v["attachment_picks"].get("hint").is_none());
        assert_eq!(
            hide_context("new-cylindrical", patch.into()).unwrap(),
            patch
        );
    }

    #[test]
    fn attached_preflight_checks_occurrence_labels_and_generated_joint_names() {
        let mut tree = json!({"components":[{"name":"Housing","bodies":["Bearing"],
            "occurrences":[{"name":"pINion:1"}]}]});
        let mut joints = json!({"joints":[]});
        assert!(free_names(&tree, &joints, &["Pinion", "Wheel"]).is_err());
        tree["components"][0]["occurrences"][0]["name"] = json!("Housing:1");
        let names = ["Sun", "Ring", "Carrier", "Planet 1", "Planet 2"];
        free_names(&tree, &joints, &names).unwrap();
        for name in ["Ring fixed", "Planet 2 shaft", "GearLab mount 1"] {
            joints["joints"] = json!([{"name":name}]);
            assert!(free_names(&tree, &joints, &names).is_err(), "{name}");
        }
    }
}
