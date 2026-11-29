//! Docked launcher and one-shot axis measurement actions.

use serde_json::{Value, json};

use crate::craft::plugin::forms;
use crate::craft::plugin::types::{Datum, PluginError, Value as UiValue};
use crate::craft::plugin::ui;
use crate::{axes, design_token, host};

fn center_datum(value: String) -> Datum {
    Datum {
        path: "/result/center".into(),
        value: UiValue::Text(value),
    }
}

pub(crate) fn run(entry: &str, params: &str) -> Result<String, PluginError> {
    match entry {
        "configure" => {
            forms::open("spur", "{}")?;
            Ok("{}".into())
        }
        "measure-axes" | "configure-from-axes" => {
            let center = axes::parallel_center(&host("selection.get", json!({"detail":true}))?);
            match center {
                Err(err) => {
                    ui::set_data("gearlab", &[center_datum(err.message.clone())])?;
                    // Return success with explicit failure so the panel does not keep old results.
                    Ok(json!({"ok":false,"reason":err.message}).to_string())
                }
                Ok(center) => {
                    ui::set_data("gearlab", &[center_datum(format!("{center:.6} мм"))])?;
                    if entry == "configure-from-axes" {
                        forms::open(
                            "spur",
                            &json!({"layout":"center","center_mm":center}).to_string(),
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
            let captured = axes::Binding::capture(
                &host("selection.get", json!({"detail":true}))?,
                design_token()?,
            )
            .and_then(|binding| binding.parallel().map(|placement| (binding, placement)));
            match captured {
                Err(err) => {
                    ui::set_data("gearlab", &[center_datum(err.message.clone())])?;
                    Ok(json!({"ok":false,"reason":err.message}).to_string())
                }
                Ok((binding, placement)) => {
                    let params = json!({"layout":"center","center_mm":placement.center,"axis_binding":binding.encode()});
                    ui::set_data(
                        "gearlab",
                        &[center_datum(format!("{:.6} мм", placement.center))],
                    )?;
                    if !capture_only {
                        forms::open("spur", &params.to_string())?;
                    }
                    Ok(json!({"ok":true,"params":params}).to_string())
                }
            }
        }
        _ => Err(PluginError::Trap("Unknown GearLab entry".into())),
    }
}
