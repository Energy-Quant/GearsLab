//! Ribbon command launchers and axis measurement/binding actions.

use serde_json::{Value, json};

use crate::craft::plugin::types::PluginError;
use crate::spur::{tr, trf};
use crate::{axes, design_token, host, i18n::open_family};

fn selection() -> Result<Value, PluginError> {
    host("selection.get", json!({"detail":true}))
}

fn field_selection() -> Result<Value, PluginError> {
    // Dialog hooks are read-only; selection.get is an edit command on SolidCraft 0.52.
    let document = host("document.inspect", json!({"bodies":false,"timeline":false}))?;
    let Some([first, second]) = document["selection"].as_array().map(Vec::as_slice) else {
        return Ok(json!({"items":[]}));
    };
    let mut supports = Vec::with_capacity(2);
    for item in [first, second] {
        if !matches!(item["type"].as_str(), Some("axis" | "face" | "edge")) {
            supports.push(Value::Null);
            continue;
        }
        // Measuring separately keeps the supporting lines, not the 3D distance between picks.
        let measured = host("inspect.measure", json!({"items":[item]}))?;
        let m = &measured["items"][0];
        supports.push(match (m["type"].as_str(), m["round"].as_str()) {
            (Some("axis"), _) => m.clone(),
            (Some("face"), Some("cylinder")) => json!({"type":"face","surface":{"type":"cylinder","origin":m["center"],"axis":m["axis"]}}),
            (Some("edge"), Some(curve @ ("circle" | "arc"))) => json!({"type":"edge","curve":curve,"center":m["center"],"axis":m["axis"]}),
            _ => Value::Null,
        });
    }
    Ok(json!({"items":supports}))
}

pub(crate) fn axis_fields() -> Result<String, PluginError> {
    let (value, hint) = match axes::parallel_center(&field_selection()?) {
        Ok(center) => (
            trf!("{center:.3} мм", "{center:.3} mm"),
            tr("Первая опора — шестерня, вторая — колесо.", "The first support is the pinion, the second the wheel.").to_owned(),
        ),
        Err(error) => ("—".to_owned(), error.message),
    };
    Ok(json!({"axis_result":{"value":value,"hint":hint}}).to_string())
}

fn axis_tools(params: &str) -> Result<String, PluginError> {
    let input: Value =
        serde_json::from_str(params).map_err(|e| PluginError::Trap(e.to_string()))?;
    let selected = selection()?;
    let center = axes::parallel_center(&selected).map_err(crate::field)?;
    let mut values = json!({"layout":"center","center_mm":center});
    match input["action"].as_str().unwrap_or("bind") {
        "bind" => {
            let binding =
                axes::Binding::capture(&selected, design_token()?).map_err(crate::field)?;
            values["axis_binding"] = json!(binding.encode());
        }
        "calculate" => {}
        _ => {
            return Err(crate::field(crate::spur::invalid(
                "action",
                tr("Неизвестный режим работы с осями.", "Unknown axis operation mode."),
            )));
        }
    }
    open_family("spur", &values)?;
    Ok(json!({"ok":true,"center_mm":center}).to_string())
}

pub(crate) fn run(entry: &str, params: &str) -> Result<String, PluginError> {
    match entry {
        "configure" => {
            open_family("spur", &json!({}))?;
            Ok("{}".into())
        }
        "axis-tools" => axis_tools(params),
        "measure-axes" | "configure-from-axes" => {
            let center = axes::parallel_center(&selection()?);
            match center {
                Err(err) => Ok(json!({"ok":false,"reason":err.message}).to_string()),
                Ok(center) => {
                    if entry == "configure-from-axes" {
                        open_family(
                            "spur",
                            &json!({"layout":"center","center_mm":center}),
                        )?;
                    }
                    Ok(json!({"ok":true,"center_mm":center}).to_string())
                }
            }
        }
        "bind-axes" => {
            let input: Value =
                serde_json::from_str(params).map_err(|e| PluginError::Trap(e.to_string()))?;
            let capture_only = input["capture_only"].as_bool() == Some(true);
            let captured = axes::Binding::capture(&selection()?, design_token()?)
                .and_then(|binding| binding.parallel().map(|placement| (binding, placement)));
            match captured {
                Err(err) => Ok(json!({"ok":false,"reason":err.message}).to_string()),
                Ok((binding, placement)) => {
                    let params = json!({"layout":"center","center_mm":placement.center,"axis_binding":binding.encode()});
                    if !capture_only {
                        open_family("spur", &params)?;
                    }
                    Ok(json!({"ok":true,"params":params}).to_string())
                }
            }
        }
        _ => Err(PluginError::Trap("Unknown GearLab entry".into())),
    }
}
