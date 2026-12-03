//! Scratch mode detection, preview completion and reusable native layout primitives.
use crate::{PluginError, Progress, host};
use serde_json::{Value, json};

pub(super) fn active() -> Result<bool, PluginError> {
    host("plugin.preview", json!({}))?["preview"]
        .as_bool()
        .ok_or_else(|| PluginError::Trap("plugin.preview returned no mode".into()))
}

pub(super) fn finish(mut report: Value, progress: &mut Progress) -> Result<String, PluginError> {
    host("view.fit", json!({}))?;
    progress.complete("готово");
    report["preview"] = json!(true);
    report["preview_geometry"] = json!(true);
    report["preview_kind"] = json!("exact_brep");
    report["geometry_generated"] = json!(false);
    Ok(report.to_string())
}

pub(super) fn section(
    name: &str,
    z: f64,
    points: &[[f64; 2]],
    circles: &[([f64; 2], f64)],
) -> Result<(), PluginError> {
    host(
        "sketch.create",
        json!({"plane":"XY","offset":z,"name":name}),
    )?;
    if !points.is_empty() {
        host(
            "sketch.line",
            json!({"points":points,"closed":true,"connect":false}),
        )?;
    }
    for &(center, radius) in circles {
        host(
            "sketch.circle.center",
            json!({"center":center,"radius":radius,"connect":false}),
        )?;
    }
    host("sketch.finish", json!({}))?;
    Ok(())
}

pub(super) fn member(name: &str) -> Result<u64, PluginError> {
    host(
        "component.create",
        json!({"parent":0,"activate":true,"grounded":false,"name":format!("Layout {name}")}),
    )?["occurrence"]
        .as_u64()
        .ok_or_else(|| PluginError::Trap(format!("Layout {name}: no occurrence")))
}
