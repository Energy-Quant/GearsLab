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
    progress.complete(crate::spur::tr("готово", "done"));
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
) -> Result<u64, PluginError> {
    let id = host(
        "sketch.create",
        json!({"plane":"XY","offset":z,"name":name}),
    )?["sketch"]
        .as_u64()
        .ok_or_else(|| PluginError::Trap("sketch.create missing sketch id".into()))?;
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
    Ok(id)
}
