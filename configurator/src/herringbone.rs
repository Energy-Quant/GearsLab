//! Native twisted rims. The two herringbone flanks meet at a real B-rep edge,
//! without asking a Boolean to intersect every coincident tooth at the seam.
use super::Section;
use crate::spur::{tr, trf};
use crate::{PluginError, craft::plugin::control, host};
use serde_json::{Value, json};

pub(crate) fn stage_count(double: bool, relieved: bool) -> u16 {
    match (double, relieved) {
        (false, _) => 4,     // outline, axis, sweep, verify
        (true, true) => 8,   // two sweeps and a cylindrical bridge
        (true, false) => 10, // two sweeps, two uncaps, stitch, verify
    }
}

fn only_created(reply: &Value) -> Result<&str, PluginError> {
    match reply["created_bodies"].as_array().map(Vec::as_slice) {
        Some([body]) if body.is_string() => Ok(body.as_str().unwrap()),
        _ => Err(PluginError::Trap(format!("Expected one new body: {reply}"))),
    }
}

fn cap_x(points: &[[f64; 2]], circle: Option<f64>) -> Result<f64, PluginError> {
    let Some(radius) = circle else { return Ok(0.0) };
    let (lo, hi) = points
        .iter()
        .map(|p| p[0].hypot(p[1]))
        .fold((f64::INFINITY, 0.0_f64), |(lo, hi), r| {
            (lo.min(r), hi.max(r))
        });
    if radius < lo {
        Ok((radius + lo) / 2.0)
    } else if radius > hi {
        Ok((hi + radius) / 2.0)
    } else {
        Err(PluginError::Trap(
            "Coaxial circle intersects toothed outline".into(),
        ))
    }
}

/// Builds one body in the active component. Both the toothed loop and optional
/// circular bore / ring OD are centered on local Z. `stage` runs *before* each
/// unit of work; it does not itself complete a unit in the caller's progress.
pub(crate) fn twisted_outline(
    role: &str,
    points: &[[f64; 2]],
    coaxial_circle: Option<f64>,
    sections: [Option<Section>; 2],
    relief: Option<f64>,
    mut stage: impl FnMut(&str),
) -> Result<(), PluginError> {
    let first = sections[0].ok_or_else(|| PluginError::Trap("Missing first helix".into()))?;
    let seam = first.start_mm + first.length_mm;
    let stitch = sections[1].is_some() && relief.is_none();
    let cap_x = cap_x(points, coaxial_circle)?;
    let mut checkpoint = |label: &str| -> Result<(), PluginError> {
        if control::cancelled() {
            return Err(PluginError::Cancelled);
        }
        stage(label);
        Ok(())
    };
    let mut halves = Vec::new();
    for (i, section) in sections.into_iter().flatten().enumerate() {
        if let (1, Some(radius)) = (i, relief) {
            checkpoint(tr("цилиндр центральной канавки", "center groove cylinder"))?;
            host(
                "solid.cylinder",
                json!({
                    "radius":radius, "height":section.start_mm-seam, "base":[0,0,seam],
                    "operation":"join", "targets":[role], "name":format!("{role} central relief"),
                }),
            )?;
        }
        let k = i + 1;
        let profile = format!("{role} outline {k}");
        let path = format!("{role} axis {k}");
        checkpoint(&trf!("профиль венца {k}", "rim profile {k}"))?;
        let (s, c) = section.phase_rad.sin_cos();
        let rotated: Vec<_> = points
            .iter()
            .map(|&[x, y]| [c * x - s * y, s * x + c * y])
            .collect();
        host(
            "sketch.create",
            json!({"plane":"XY","offset":section.start_mm,"name":profile}),
        )?;
        host(
            "sketch.line",
            json!({"points":rotated,"closed":true,"connect":false}),
        )?;
        if let Some(radius) = coaxial_circle {
            host(
                "sketch.circle.center",
                json!({"center":[0,0],"radius":radius,"connect":false}),
            )?;
        }
        host("sketch.finish", json!({}))?;
        checkpoint(&trf!("ось венца {k}", "rim axis {k}"))?;
        host(
            "sketch.create",
            json!({
                "plane":{"origin":[0,0,section.start_mm],"x_dir":[1,0,0],"y_dir":[0,0,1]},
                "frame":"component","name":path,
            }),
        )?;
        host(
            "sketch.line",
            json!({"points":[[0,0],[0,section.length_mm]]}),
        )?;
        host("sketch.finish", json!({}))?;
        checkpoint(&trf!("винтовая поверхность {k}", "helical surface {k}"))?;
        let mut sweep = json!({
            "sketch":profile,"path_sketch":path,"path":["l1"],"twist":section.turn_deg,
            "name":format!("{role} helical face {k}"),
        });
        let join = i == 1 && relief.is_some();
        if join {
            sweep["operation"] = json!("join");
            sweep["targets"] = json!([role]);
        } else {
            sweep["operation"] = json!("new");
            sweep["body_name"] = if i == 0 {
                json!(role)
            } else {
                json!(format!("{role} upper rim"))
            };
        }
        let built = host("solid.sweep", sweep)?;
        if stitch {
            let body = only_created(&built)?.to_owned();
            checkpoint(&trf!("открытие торца {k} на линии стыка", "opening face {k} at the seam"))?;
            let cap = host(
                "surface.unstitch",
                json!({"body":body,"faces":[[cap_x,0,seam]]}),
            )?;
            host("solid.remove", json!({"bodies":[only_created(&cap)?]}))?;
            halves.push(body);
        }
    }
    if stitch {
        checkpoint(tr("сшивка встречных венцов", "stitching the mating rims"))?;
        host("surface.stitch", json!({"bodies":halves}))?;
    }
    checkpoint(tr("проверка замкнутого тела", "closed-body check"))?;
    let measured = host("inspect.measure", json!({"bodies":[role]}))?;
    let valid = measured["bodies"].as_array().is_some_and(|bodies| matches!(
        bodies.as_slice(), [b] if b["name"] == role && b["closed"] == true
            && b["kernel"]["shells"] == 1 && b["volume_mm3"].as_f64().is_some_and(|v| v.is_finite() && v > 0.0)
    ));
    if !valid {
        return Err(PluginError::Trap(format!(
            "{role}: expected one closed shell: {measured}"
        )));
    }
    Ok(())
}
