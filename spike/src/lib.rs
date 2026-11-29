wit_bindgen::generate!({ path: "wit", world: "command-plugin" });

use exports::craft::plugin::entry::Guest;
use craft::plugin::{commands, files};
use craft::plugin::types::{FieldFailure, PluginError};
use serde_json::{json, Value};

const WIDTH: &str = "face_width";
const MODULE: &str = "gear_module";
const PINION: usize = 24;
const WHEEL: usize = 48;
const OUTPUT_GRANT: &str = "output";

fn flank_points(z: usize) -> Vec<[f64; 2]> {
    use std::f64::consts::PI;
    let pitch = z as f64 / 2.0;
    let alpha = 20.0_f64.to_radians();
    let base = pitch * alpha.cos();
    let root = pitch - 1.25;
    let tip = pitch + 1.0;
    let involute = |a: f64| a.tan() - a;
    let polar = |r: f64, a: f64| [r * a.cos(), r * a.sin()];
    let mut out = Vec::new();
    for n in 0..z {
        let a = n as f64 * 2.0 * PI / z as f64;
        let half = |r: f64| PI / (2.0 * z as f64) + involute(alpha) - involute((base / r).min(1.0).acos());
        for k in 0..=5 { let r = root + (tip-root) * k as f64 / 5.0; out.push(polar(r,a-half(r))); }
        out.push(polar(tip,a));
        for k in (0..=5).rev() { let r = root + (tip-root) * k as f64 / 5.0; out.push(polar(r,a+half(r))); }
        out.push(polar(root,a+PI/z as f64));
    }
    out
}

struct GearlabSpike;

impl Guest for GearlabSpike {
    fn execute(entry: String, params: String) -> Result<String, PluginError> {
        if entry != "pair" {
            return Err(invalid_input("entry", "unknown entry; expected pair"));
        }
        let params: Value = serde_json::from_str(&params)
            .map_err(|e| invalid_input("params", &format!("invalid JSON: {e}")))?;
        execute_pair(&params).and_then(|value| json_string(value))
    }
}

export!(GearlabSpike);

fn execute_pair(params: &Value) -> Result<Value, PluginError> {
    let object = params.as_object().ok_or_else(|| invalid_input("params", "expected an object"))?;
    for key in object.keys() {
        if key != "module_mm" && key != "revision" {
            return Err(invalid_input(key, "unknown field"));
        }
    }
    let module = match object.get("module_mm") {
        None => 2.0,
        Some(Value::Number(n)) if n.as_f64() == Some(2.0) => 2.0,
        Some(Value::Number(n)) if n.as_f64() == Some(2.5) => 2.5,
        _ => return Err(invalid_input("module_mm", "expected 2 or 2.5")),
    };
    let revision = match object.get("revision") {
        None => "r001",
        Some(Value::String(s)) if s == "r001" => "r001",
        Some(Value::String(s)) if s == "r002" => "r002",
        _ => return Err(invalid_input("revision", "expected r001 or r002")),
    };

    let preview_reply = host("plugin.preview", json!({}))?;
    let preview = preview_reply.get("preview").and_then(Value::as_bool).unwrap_or(false);
    if preview {
        build_preview_pair(module)?;
        host("view.fit", json!({}))?;
        return Ok(json!({"preview": true, "center_mm": 36.0 * module}));
    }

    ensure_blank_document()?;
    ensure_outputs_absent(revision)?;
    if revision == "r001" {
        build_r001(module)?;
    } else {
        build_r002(module)?;
    }
    Ok(json!({
        "preview": false,
        "revision": revision,
        "module_mm": module,
        "status": "sdk-spike-not-rated",
        "files": [
            format!("{revision}/Pinion.sc"),
            format!("{revision}/Wheel.sc"),
            format!("{revision}/Assembly.sc"),
            format!("{revision}/manifest.ready.json")
        ]
    }))
}

fn build_preview_pair(module: f64) -> Result<(), PluginError> {
    add_parameters(module)?;
    create_gear_body("Pinion", PINION, false, 0.0)?;
    let phi = std::f64::consts::PI / WHEEL as f64;
    create_gear_body("Wheel", WHEEL, true, phi)?;
    Ok(())
}

fn build_r001(module: f64) -> Result<(), PluginError> {
    build_part_document("Pinion", PINION, module, "r001")?;
    host("file.new", json!({}))?;
    build_part_document("Wheel", WHEEL, module, "r001")?;
    host("file.new", json!({}))?;
    build_assembly(module, "r001")?;
    write_marker("r001")?;
    Ok(())
}

fn build_r002(module: f64) -> Result<(), PluginError> {
    ensure_required_inputs()?;
    for role in ["Pinion", "Wheel"] {
        open_rebuild_source(role)?;
    }
    rebuild_part_copy("Pinion", PINION, module)?;
    host("file.new", json!({}))?;
    rebuild_part_copy("Wheel", WHEEL, module)?;
    host("file.new", json!({}))?;
    build_assembly(module, "r002")?;
    write_marker("r002")?;
    Ok(())
}

fn build_part_document(role: &str, teeth: usize, module: f64, revision: &str) -> Result<(), PluginError> {
    add_parameters(module)?;
    create_gear_body(role, teeth, false, 0.0)?;
    verify_fixture_body(role, teeth, module)?;
    host("file.save_as", json!({"path": grant_path(revision, &format!("{role}.sc"))}))?;
    Ok(())
}

fn open_rebuild_source(role: &str) -> Result<(), PluginError> {
    host("doc.open", json!({"path": grant_path("r001", &format!("{role}.sc"))}))?;
    let parameters = host("parameters.list", json!({"filter": "user"}))?;
    if !parameters["parameters"].as_array().is_some_and(|rows| {
        rows.iter().any(|row| row["name"].as_str() == Some(MODULE))
    }) {
        return Err(invalid_input(MODULE, &format!("{role}: r001 is missing the user parameter {MODULE}")));
    }
    Ok(())
}

fn rebuild_part_copy(role: &str, teeth: usize, module: f64) -> Result<(), PluginError> {
    open_rebuild_source(role)?;
    host("parameters.change", json!({"name": MODULE, "expression": format!("{module} mm")}))?;
    verify_rebuilt_timeline(role)?;
    verify_fixture_body(role, teeth, module)?;
    host("file.save_as", json!({"path": grant_path("r002", &format!("{role}.sc"))}))?;
    Ok(())
}

fn verify_rebuilt_timeline(role: &str) -> Result<(), PluginError> {
    let inspect = host("document.inspect", json!({"bodies": "names", "timeline": "summary"}))?;
    let timeline = inspect["timeline"].as_array().filter(|rows| !rows.is_empty())
        .ok_or_else(|| trap("document.inspect returned no rebuilt timeline"))?;
    // A cut that stops touching its target is only a warning in SolidCraft.
    for row in timeline {
        if row["suppressed"].as_bool() == Some(true) || row["rolled_back"].as_bool() == Some(true) {
            continue;
        }
        let feature = row["name"].as_str().ok_or_else(|| trap("rebuilt timeline feature has no name"))?;
        if let Some(reason) = row["error"].as_str().or_else(|| row["warning"].as_str()) {
            return Err(invalid_input(MODULE, &format!("{role}: {feature}: {reason}")));
        }
    }
    Ok(())
}

fn verify_fixture_body(role: &str, teeth: usize, module: f64) -> Result<(), PluginError> {
    let measure = host("inspect.measure", json!({}))?;
    let body = &measure["bodies"][0];
    let outer = (teeth as f64 / 2.0 + 1.0) * module;
    // Both fixture tooth counts are multiples of four, so tooth tips lie on both axes.
    let span_ok = [0, 1].into_iter().all(|axis: usize| {
        body["bbox"]["min"][axis].as_f64().is_some_and(|min| (min + outer).abs() < 0.01)
            && body["bbox"]["max"][axis].as_f64().is_some_and(|max| (max - outer).abs() < 0.01)
    });
    if measure["body_count"].as_u64() != Some(1)
        || body["name"].as_str() != Some(role)
        || body["closed"].as_bool() != Some(true)
        || !span_ok
    {
        return Err(invalid_input(MODULE, &format!("{role}: rebuilt fixture body does not match module {module} mm")));
    }
    Ok(())
}

fn build_assembly(module: f64, revision: &str) -> Result<(), PluginError> {
    let phi = std::f64::consts::PI / WHEEL as f64;
    let (sin, cos) = phi.sin_cos();
    let center = 36.0 * module;
    let pinion = host("component.insert_design", json!({
        "path": grant_path(revision, "Pinion.sc"),
        "name": "Pinion",
        "translate": [0, 0, 0]
    }))?;
    let wheel = host("component.insert_design", json!({
        "path": grant_path(revision, "Wheel.sc"),
        "name": "Wheel",
        "matrix": [[cos, -sin, 0.0, center], [sin, cos, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]]
    }))?;
    let pinion_occurrence = pinion.get("occurrence").and_then(Value::as_u64)
        .ok_or_else(|| trap("component.insert_design Pinion returned no occurrence"))?;
    let wheel_occurrence = wheel.get("occurrence").and_then(Value::as_u64)
        .ok_or_else(|| trap("component.insert_design Wheel returned no occurrence"))?;

    host("joint.as_built", json!({
        "type": "revolute",
        "a": 0,
        "b": pinion_occurrence,
        "at": {"occurrence": pinion_occurrence, "point": [0, 0, 0], "z": [0, 0, 1]},
        "name": "Pinion shaft"
    }))?;
    host("joint.as_built", json!({
        "type": "revolute",
        "a": 0,
        "b": wheel_occurrence,
        "at": {"occurrence": wheel_occurrence, "point": [center, 0, 0], "z": [0, 0, 1]},
        "name": "Wheel shaft"
    }))?;
    host("joint.motion_link", json!({"a": "Pinion shaft", "b": "Wheel shaft", "ratio": -0.5}))?;
    host("storage.set", json!({"document": {
        "stage": 0,
        "module_mm": module,
        "teeth": [24, 48],
        "revision": revision,
        "check_status": "not_rated"
    }}))?;
    host("file.save_as", json!({
        "path": grant_path(revision, "Assembly.sc"),
        "linked_bodies": false
    }))?;
    Ok(())
}

fn add_parameters(module: f64) -> Result<(), PluginError> {
    host("parameters.add", json!({"name": MODULE, "expression": format!("{module} mm"), "unit": "mm"}))?;
    host("parameters.add", json!({"name": WIDTH, "expression": "10 mm", "unit": "mm"}))?;
    Ok(())
}

fn create_gear_body(role: &str, teeth: usize, preview_wheel_transform: bool, phi: f64) -> Result<(), PluginError> {
    let profile = format!("{role} Profile");
    let extrude = format!("{role} Extrude");
    host("sketch.create", json!({"plane": "XY", "name": profile}))?;
    let mut points = Vec::new();
    let (sin, cos) = if preview_wheel_transform { phi.sin_cos() } else { (0.0, 1.0) };
    let x_offset = if preview_wheel_transform { 36.0 } else { 0.0 };
    for [x0, y0] in flank_points(teeth) {
        let x = cos * x0 - sin * y0 + x_offset;
        let y = sin * x0 + cos * y0;
        if !x.is_finite() || !y.is_finite() {
            return Err(trap("nonfinite fixture outline coefficient"));
        }
        points.push(json!([module_expression(x), module_expression(y)]));
    }
    host("sketch.line", json!({"closed": true, "points": points, "connect": false}))?;
    host("sketch.finish", json!({}))?;
    host("solid.extrude", json!({
        "sketch": profile,
        "distance": WIDTH,
        "operation": "new",
        "name": extrude,
        "body_name": role
    }))?;
    Ok(())
}

fn module_expression(coefficient: f64) -> String {
    format!("{coefficient:.12} * gear_module")
}

fn ensure_blank_document() -> Result<(), PluginError> {
    let inspect = host("document.inspect", json!({"bodies": "names", "timeline": "summary"}))?;
    let dirty = inspect.get("dirty").and_then(Value::as_bool).unwrap_or(false);
    let populated = ["bodies", "timeline", "sketches", "params"].iter().any(|key| {
        inspect.get(*key).and_then(Value::as_array).is_some_and(|items| !items.is_empty())
    });
    if dirty || populated {
        return Err(invalid_input("document", "commit requires an empty, clean document; preview and user documents are not replaced"));
    }
    Ok(())
}

fn ensure_outputs_absent(revision: &str) -> Result<(), PluginError> {
    for name in ["Pinion.sc", "Wheel.sc", "Assembly.sc", "manifest.ready.json"] {
        let path = format!("{revision}/{name}");
        match files::read_file(OUTPUT_GRANT, &path) {
            Ok(_) => return Err(invalid_input("path", &format!("{path} already exists; refusing to replace a revision"))),
            Err(PluginError::InvalidInput(failure)) if failure.field == "path" && failure.reason.contains("no such file") => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

fn ensure_required_inputs() -> Result<(), PluginError> {
    for name in ["Pinion.sc", "Wheel.sc"] {
        let path = format!("r001/{name}");
        match files::read_file(OUTPUT_GRANT, &path) {
            Ok(_) => {}
            Err(PluginError::InvalidInput(failure)) if failure.field == "path" && failure.reason.contains("no such file") => {
                return Err(invalid_input("path", &format!("{path} is required as the r002 source")))
            }
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

fn write_marker(revision: &str) -> Result<(), PluginError> {
    let marker = serde_json::to_vec(&json!({
        "status": "sdk-spike-not-rated",
        "stage": 0,
        "revision": revision,
        "manufacturing_design": false
    })).map_err(|e| trap(&format!("manifest JSON failed: {e}")))?;
    files::write_file(OUTPUT_GRANT, &format!("{revision}/manifest.ready.json"), &marker)
}

fn grant_path(revision: &str, name: &str) -> String {
    format!("grant:output/{revision}/{name}")
}

fn host(id: &str, args: Value) -> Result<Value, PluginError> {
    let args = serde_json::to_string(&args).map_err(|e| trap(&format!("encode {id}: {e}")))?;
    let reply = commands::run(id, &args)?;
    serde_json::from_str(&reply).map_err(|e| trap(&format!("decode {id}: {e}; reply was not JSON")))
}

fn json_string(value: Value) -> Result<String, PluginError> {
    serde_json::to_string(&value).map_err(|e| trap(&format!("encode result: {e}")))
}

fn invalid_input(field: &str, reason: &str) -> PluginError {
    PluginError::InvalidInput(FieldFailure { field: field.into(), reason: reason.into() })
}

fn trap(reason: &str) -> PluginError {
    PluginError::Trap(reason.into())
}
