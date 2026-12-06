//! Launcher context and read-only preflight shared by the family builders.
use crate::craft::plugin::forms;
use crate::{PluginError, attachment, design_token, field, host, invalid, preview, reference};
use serde_json::{Value, json};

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

pub(super) fn validate(v: &Value) -> Result<(), PluginError> {
    // The GUI may serialize an unseeded hidden string as "".
    let mode = v.get("build_mode").map_or(Some(""), Value::as_str);
    if !matches!(mode, Some("" | "parts" | "attached")) {
        return Err(field(invalid(
            "build_mode",
            "Неизвестный режим построения.",
        )));
    }
    if mode != Some("") && v.get("axis_binding").is_some_and(|b| b != "") {
        return Err(field(invalid(
            "axis_binding",
            "Старую привязку к осям нельзя совмещать с режимом построения.",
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
            "Выбранные базы требуют режима установки на валы.",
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
        seed["attachment_revision"] = json!(design_token()?.to_string());
        let doc = host("document.inspect", json!({"bodies":false,"timeline":false}))?;
        if doc["selection"]
            .as_array()
            .is_some_and(|items| items.iter().any(|p| p["type"] == "axis"))
        {
            seed["attachment_binding"] = json!(attachment::capture()?);
        }
    }
    forms::open(entry, &seed.to_string())?;
    Ok(json!({"opened":entry}).to_string())
}

pub(super) fn launcher_fields(params: &str) -> Result<String, PluginError> {
    let v = reference::input(params)?;
    Ok(if attached(&v) {
        json!({"build_mode":{"hint":"Активируйте корень сборки. Если базы заданы конструкционными осями, выделите их в нужном порядке до запуска семейства. Грани, кромки и точки можно выбрать в следующей форме."}}).to_string()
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
    let order = match entry {
        "spur" => "Сначала шестерня, затем колесо: параллельные оси на расчётном межосевом.",
        "bevel-family" => {
            "Сначала шестерня, затем колесо: у конической пары оси пересекаются в вершине конусов, у гипоидной — скрещиваются со знаковым смещением."
        }
        "worm-family" => {
            "Сначала червяк, затем колесо: оси скрещиваются под 90° на расчётном межосевом."
        }
        "planetary-draft" => "Одна общая ось солнца/короны, не ось сателлита.",
        "cycloidal-draft" => "Одна общая ось входа и выхода, не ось эксцентрика.",
        "rack-pinion" => {
            "Сначала ось шестерни, затем ось хода рейки на расстоянии делительного радиуса."
        }
        _ => "",
    };
    if !order.is_empty() {
        patch["attachment_picks"]["hint"] = json!(format!(
            "Нажмите «Выбрать», затем укажите базы в 3D. {order} Цилиндр — ось, круглая кромка — также торец, точка эскиза — ось по нормали. Для заранее выделенных осей оставьте поле пустым; очистите его, если порядок неверен. Затем включите «Предпросмотр» и нажмите «Применить»."
        ));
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
                format!("Имя «{name}» уже занято. GearLab не заменяет существующие объекты."),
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
    if tree["active"].as_u64() != Some(0) || !items(&tree, "pending_moves")?.is_empty() {
        return Err(field(invalid(
            "document",
            "Активируйте корень и завершите перемещения перед привязкой.",
        )));
    }
    free_names(&tree, &host("joint.list", json!({}))?, names)?;
    if !host("storage.get", json!({}))?["document"].is_null() {
        return Err(field(invalid(
            "document",
            "В документе уже сохранена передача GearLab.",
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
    fn family_hook_preserves_values_and_picks() {
        let patch =
            r#"{"attachment_revision":{"hint":"test"},"attachment_picks":{"visible":true}}"#;
        let v = reference::input(&hide_context("spur", patch.into()).unwrap()).unwrap();
        assert_eq!(
            v["attachment_revision"],
            json!({"hint":"test","visible":false})
        );
        assert_eq!(v["attachment_picks"]["visible"], true);
        assert!(
            v["attachment_picks"]["hint"]
                .as_str()
                .unwrap()
                .contains("Сначала шестерня")
        );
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
