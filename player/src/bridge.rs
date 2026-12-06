use crate::{
    receipt::{self, Receipt},
    Origin,
};
use serde_json::{json, Value};
use solidcraft_control::{
    auth::App,
    client::{CallError, Connection},
};
use std::{ffi::OsString, path::PathBuf, time::Duration};
fn data_dir() -> Option<PathBuf> {
    receipt::data_dir().ok()
}
fn env(name: &str) -> Option<OsString> {
    if name == "CONTROL_DIR" {
        std::env::var_os("SOLIDCRAFT_CONTROL_DIR")
    } else {
        None
    }
}
fn utc(t: u64) -> String {
    t.to_string()
}
const APP: App = App {
    name: "SolidCraft",
    data_dir,
    env,
    utc,
    default_port: 27878,
};
struct Api(Connection);
impl Api {
    fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.0
            .quick(method, params, Duration::from_secs(2))
            .map_err(|e| {
                let reason = match e {
                    CallError::NotRunning(_) => "not reachable",
                    CallError::Lost(_) => "connection lost or timed out",
                    CallError::StillRunning(_) => "request still running",
                    CallError::Refused(_) => "request refused",
                    CallError::BadReply(_) => "invalid reply",
                };
                format!("SolidCraft {method}: {reason}")
            })
    }
    fn engine(&mut self, cmd: &str, params: Value) -> Result<Value, String> {
        self.call("engine.execute", json!({"command":cmd,"params":params}))
    }
    fn identity(&mut self, doc: &str) -> Result<Value, String> {
        let v = self.call("document.revision", json!({}))?;
        if v["document_id"].as_str() != Some(doc) || v["revision"].as_u64().is_none() {
            return Err("document identity unavailable or changed".into());
        }
        Ok(v["revision"].clone())
    }
    fn tab(&mut self, doc: &str) -> Result<(), String> {
        let v = self.engine("document.list", json!({}))?;
        let docs = v["documents"].as_array().ok_or("invalid documents")?;
        if v["start_page"] != false
            || v["active_document_id"] != doc
            || docs.len() != 1
            || docs[0]["document_id"] != doc
        {
            return Err("active document or tab changed".into());
        }
        Ok(())
    }
    fn idle(&mut self) -> Result<(), String> {
        let jobs = self.call("control.running", json!({}))?;
        if jobs["running"].as_array().is_none_or(|a| !a.is_empty())
            || jobs
                .get("background")
                .is_some_and(|v| v != false && v != &json!([]))
        {
            return Err("control busy or ambiguous".into());
        }
        let v = self.call("ui.inspect", json!({}))?;
        if v["documents"] != 1
            || v["windows"] != json!([])
            || !v.get("tool").is_some_and(Value::is_null)
            || !v.get("dialog").is_some_and(Value::is_null)
            || [
                "home",
                "quitting",
                "quit_requested",
                "file_busy",
                "file_picker_busy",
            ]
            .iter()
            .any(|k| v[*k] != false)
            || v["ui"]["paletteOpen"] != false
            || v["preview"]["busy"] != false
            || v["preview"]["active"] != false
        {
            return Err("UI busy or ambiguous".into());
        }
        let w = self.engine("tab.window.list", json!({}))?;
        let vs = self.engine("tab.view.list", json!({}))?;
        let ws = w["windows"].as_array().ok_or("invalid windows")?;
        let views = vs["views"].as_array().ok_or("invalid views")?;
        if ws.len() != 1
            || ws[0]["id"] != 0
            || views.len() != 1
            || views[0]["kind"] != "model"
            || self.call("ui.menu", json!({}))?["open"] != false
        {
            return Err("UI window or menu busy".into());
        }
        let handles = self.call("ui.handles", json!({}))?;
        let handles = handles.as_array().ok_or("invalid UI handles")?;
        for h in handles {
            let name = h["name"].as_str().ok_or("invalid UI handle")?;
            if [
                "plugin_dialog:",
                "sketch_palette:",
                "prefs:",
                "operation:stop",
            ]
            .iter()
            .any(|p| name.starts_with(p))
            {
                return Err("UI tool is active".into());
            }
        }
        Ok(())
    }
    fn storage(&mut self, r: &Receipt) -> Result<(), String> {
        let s = self.engine("storage.get", json!({"plugin":"gearlab-configurator"}))?;
        let d = &s["document"];
        let m = &d["motion_study"];
        if s["plugin"] != "gearlab-configurator"
            || d["build_mode"] != "attached"
            || m["study"].as_u64() != Some(r.request.study)
            || m["name"] != r.request.name
            || (r.request.origin == Origin::Attached
                && m["request_seq"].as_u64() != Some(r.request.seq))
        {
            return Err("committed GearLab study mismatch".into());
        }
        let l = self.engine("motion.list", json!({}))?;
        let studies = l["studies"].as_array().ok_or("invalid motion list")?;
        if studies
            .iter()
            .filter(|s| s["id"].as_u64() == Some(r.request.study) && s["name"] == r.request.name)
            .count()
            != 1
        {
            return Err("motion study missing or ambiguous".into());
        }
        Ok(())
    }
}
pub fn handle() -> Result<(), String> {
    let r = Receipt::claim()?;
    let path = APP
        .current_port_path()
        .ok_or("control directory unavailable")?;
    let (port, token) = receipt::read_control(path.parent().ok_or("invalid control path")?)?;
    r.recheck()?;
    let mut api = Api(Connection::new(
        APP,
        &format!("127.0.0.1:{port}"),
        Some(&token),
    ));
    let doc = &r.request.document_id;
    let rev = api.identity(doc)?;
    api.tab(doc)?;
    std::thread::sleep(Duration::from_millis(450));
    r.recheck()?;
    if api.identity(doc)? != rev {
        return Err("document revision changed while settling".into());
    }
    api.tab(doc)?;
    api.idle()?;
    api.storage(&r)?;
    api.tab(doc)?;
    api.idle()?;
    api.storage(&r)?;
    if api.identity(doc)? != rev {
        return Err("document revision changed".into());
    }
    r.recheck()?;
    let result = api.call(
        "ui.start",
        json!({"command":"motion.study","params":{"study":r.request.study}}),
    )?;
    let dialog = &result["dialog"];
    if dialog["command"] != "motion.study"
        || !dialog["commands"].as_array().is_some_and(|a| {
            a.iter()
                .any(|c| c["params"]["study"].as_u64() == Some(r.request.study))
        })
    {
        return Err("SolidCraft did not confirm the requested study; do not retry".into());
    }
    Ok(())
}
