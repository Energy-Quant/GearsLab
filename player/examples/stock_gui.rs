//! Interactive acceptance driver. Never connect to the user's normal CAD profile.
use serde_json::{json, Value};
use solidcraft_control::{auth::App, client::Connection};
use std::{
    env,
    error::Error,
    ffi::OsString,
    fs,
    io::{Read, Write},
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

type Result<T> = std::result::Result<T, Box<dyn Error>>;
const PLUGIN: &str = "gearlab-configurator";
const APP: App = App {
    name: "SolidCraft",
    data_dir: || {
        env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .map(|p| p.join("solidcraft"))
    },
    env: |_: &str| None::<OsString>,
    utc: |t| t.to_string(),
    default_port: 27878,
};

struct Probe(Connection);
impl Probe {
    fn call(&mut self, method: &str, args: Value) -> Result<Value> {
        self.0
            .quick(method, args, Duration::from_secs(20))
            .map_err(|e| format!("{method}: {e}").into())
    }
    fn engine(&mut self, command: &str, args: Value) -> Result<Value> {
        self.call("engine.execute", json!({"command":command, "params":args}))
    }
    fn click(&mut self, xy: &Value) -> Result<()> {
        // Input comes from this fixture's private compositor, not the player's control client.
        let socket = PathBuf::from(env::var("GEARLAB_GUI_TEST_DIR")?).join("runtime/probe.rfb");
        let mut conn = UnixStream::connect(socket)?;
        conn.set_read_timeout(Some(Duration::from_secs(3)))?;
        let mut ver = [0; 12];
        conn.read_exact(&mut ver)?;
        if !ver.starts_with(b"RFB 003.") {
            return Err("not RFB".into());
        }
        conn.write_all(b"RFB 003.008\n")?;
        let mut n = [0; 1];
        conn.read_exact(&mut n)?;
        let mut types = vec![0; n[0] as usize];
        conn.read_exact(&mut types)?;
        if !types.contains(&1) {
            return Err("not a local no-auth test display".into());
        }
        conn.write_all(&[1])?;
        let mut status = [0; 4];
        conn.read_exact(&mut status)?;
        if status != [0; 4] {
            return Err("display handshake failed".into());
        }
        conn.write_all(&[1])?;
        let mut init = [0; 24];
        conn.read_exact(&mut init)?;
        if init[0..4] != [5, 0, 2, 208] {
            return Err("expected private 1280x720 output".into());
        }
        let x = xy["x"].as_f64().ok_or("missing x")?.round() as u16;
        let y = xy["y"].as_f64().ok_or("missing y")?.round() as u16;
        for mask in [0, 1, 0] {
            let [xh, xl] = x.to_be_bytes();
            let [yh, yl] = y.to_be_bytes();
            conn.write_all(&[5, mask, xh, xl, yh, yl])?;
            thread::sleep(Duration::from_millis(120));
        }
        Ok(())
    }
    fn button(&mut self, name: &str) -> Result<()> {
        let until = Instant::now() + Duration::from_secs(5);
        let mut previous = None;
        loop {
            let handles = self.call("ui.handles", json!({"prefix":name}))?;
            if let Some(h) = handles
                .as_array()
                .and_then(|hs| hs.iter().find(|h| h["name"] == name))
            {
                // egui can move the window while sizing its first frames.
                let point = json!({"x":h["x"],"y":h["y"]});
                if previous.as_ref() == Some(&point) {
                    return self.click(&point);
                }
                previous = Some(point);
            }
            if Instant::now() >= until {
                return Err(format!("button {name} not visible").into());
            }
            thread::sleep(Duration::from_millis(100));
        }
    }
    fn study(&mut self) -> Result<Value> {
        Ok(
            self.engine("storage.get", json!({"plugin":PLUGIN}))?["document"]["motion_study"]
                .clone(),
        )
    }
    fn dialog(&mut self) -> Result<Value> {
        Ok(self.call("ui.inspect", json!({}))?["dialog"].clone())
    }
    fn wait_for_player(&mut self) -> Result<Value> {
        let until = Instant::now() + Duration::from_secs(35);
        loop {
            let study = self.study()?;
            let dialog = self.dialog()?;
            if let Some(id) = study["study"].as_u64() {
                if dialog["command"] == "motion.study"
                    && dialog["commands"]
                        .as_array()
                        .is_some_and(|cmds| cmds.iter().any(|c| c["params"]["study"] == id))
                {
                    return Ok(json!({"native_dialog":dialog["command"],"study":study}));
                }
            }
            if Instant::now() >= until {
                return Err(format!("no matching player; study={study}, dialog={dialog}").into());
            }
            thread::sleep(Duration::from_millis(200));
        }
    }
}

fn run(probe: &mut Probe, root: &Path, args: &[String]) -> Result<Value> {
    let plugin_dir = root.join("data/solidcraft/plugins").join(PLUGIN);
    let approval = fs::read_to_string(root.join("approval"))?;
    match args.first().map(String::as_str) {
        Some("state") => Ok(
            json!({"ui":probe.call("ui.inspect",json!({}))?, "tabs":probe.engine("document.list",json!({}))?, "jobs":probe.call("control.running",json!({}))?}),
        ),
        Some("apply") => {
            probe.engine("select.set", json!({"items":[{"type":"face","body":"Support A","index":0},{"type":"face","body":"Support B","index":0}]}))?;
            let captured = probe.engine("plugin.run", json!({"path":plugin_dir,"approval":approval.trim(),"entry":"capture-datums","params":{}}))?;
            probe.call("ui.start", json!({"command":"plugin.edit","params":{"plugin":PLUGIN,"entry":"spur","params":captured["result"]}}))?;
            probe.button("plugin_dialog:run")?;
            probe.wait_for_player()
        }
        Some("confirm-form") => {
            probe.button("plugin_dialog:run")?;
            probe.wait_for_player()
        }
        Some("wait") => probe.wait_for_player(),
        Some("inspect-play") => Ok(
            json!({"dialog":probe.dialog()?, "pending_moves":probe.engine("component.list",json!({}))?["pending_moves"]}),
        ),
        Some("play") if args.len() == 3 => {
            probe.wait_for_player()?;
            let x: f64 = args[1].parse()?;
            let y: f64 = args[2].parse()?;
            let before = probe.engine("component.list", json!({}))?;
            if before["pending_moves"] != json!([]) {
                return Err("study not at initial placement".into());
            }
            let shot = |p: &mut Probe, name: &str| {
                p.call("ui.screenshot", json!({"path":root.join(name)}))
            };
            shot(probe, "step-zero.png")?;
            probe.click(&json!({"x":x,"y":y}))?;
            thread::sleep(Duration::from_millis(340));
            let first = probe.engine("component.list", json!({}))?;
            shot(probe, "step-first.png")?;
            thread::sleep(Duration::from_millis(420));
            let second = probe.engine("component.list", json!({}))?;
            shot(probe, "step-second.png")?;
            // component.list returns the affected IDs, not the animation poses. Read the
            // three native step labels in the screenshots to verify timeline advancement.
            if ![&first, &second]
                .iter()
                .all(|v| v["pending_moves"].as_array().is_some_and(|a| !a.is_empty()))
            {
                return Err("no placement preview after Play".into());
            }
            Ok(
                json!({"one_native_click":true,"before":before,"first":first,"second":second,"study":probe.study()?}),
            )
        }
        Some("reopen") => {
            probe.button("dialog:cancel")?;
            let model = root.join("attached.sc");
            let original = probe.call("document.revision", json!({}))?;
            probe.engine("file.save", json!({"path":model}))?;
            probe.engine("file.new", json!({"name":"Blank after save"}))?;
            probe.engine("doc.open", json!({"path":model}))?;
            let reopened = probe.call("document.revision", json!({}))?;
            if original["document_id"] == reopened["document_id"] {
                return Err("expected a new document identity after reopen".into());
            }
            thread::sleep(Duration::from_millis(500));
            if !probe.dialog()?.is_null() {
                return Err("reopen unexpectedly opened a dialog".into());
            }
            probe.call("ui.start",json!({"command":"plugin.edit","params":{"plugin":PLUGIN,"entry":"open-player","params":{}}}))?;
            probe.button("plugin_dialog:run")?;
            Ok(json!({"original":original,"reopened":reopened,"player":probe.wait_for_player()?}))
        }
        Some("ribbon") => {
            if !probe.dialog()?.is_null() {
                return Err("start with an idle model".into());
            }
            probe.click(&json!({"x":144,"y":55}))?;
            probe.button("family:plugin_group:gearlab-configurator:0")?;
            probe.call(
                "ui.screenshot",
                json!({"path":root.join("open-player-ribbon.png")}),
            )?;
            probe.button("menu:Открыть плеер")?;
            probe.button("plugin_dialog:run")?;
            probe.wait_for_player()
        }
        Some("negative") => {
            probe.button("dialog:cancel")?;
            let original = probe.call("document.revision", json!({}))?["document_id"].clone();
            probe.call("ui.start", json!({"command":"solid.box"}))?;
            probe.engine("plugin.run",json!({"path":plugin_dir,"approval":approval.trim(),"entry":"open-player","params":{}}))?;
            thread::sleep(Duration::from_millis(1300));
            let foreign = probe.dialog()?;
            if foreign["command"] != "solid.box" {
                return Err("a foreign tool was displaced".into());
            }
            probe.button("dialog:cancel")?;
            probe.engine("file.new", json!({"name":"Other tab","new_tab":true}))?;
            let other = probe.call("document.revision", json!({}))?["document_id"].clone();
            probe.engine("document.activate", json!({"document_id":original}))?;
            probe.engine("plugin.run",json!({"path":plugin_dir,"approval":approval.trim(),"entry":"open-player","params":{}}))?;
            thread::sleep(Duration::from_millis(1300));
            if !probe.dialog()?.is_null() {
                return Err("opened with two tabs".into());
            }
            probe.engine("document.activate", json!({"document_id":other}))?;
            probe.call("document.close", json!({"document_id":other}))?;
            thread::sleep(Duration::from_millis(600));
            if !probe.dialog()?.is_null() {
                return Err("request replayed after closing second tab".into());
            }
            Ok(
                json!({"foreign_tool_preserved":true,"two_tabs_refused":true,"no_deferred_open":true}),
            )
        }
        Some("new-fixture") => {
            if !probe.dialog()?.is_null() {
                probe.button("dialog:cancel")?;
            }
            probe.engine("file.new", json!({"name":"Fresh test"}))?;
            probe.engine("doc.open", json!({"path":root.join("bearings.sc")}))?;
            Ok(json!({"new":probe.call("document.revision",json!({}))?}))
        }
        _ => Err("choose state | apply | wait | play X Y | inspect-play | reopen".into()),
    }
}

fn main() -> Result<()> {
    let root = fs::canonicalize(env::var("GEARLAB_GUI_TEST_DIR")?)?;
    let home = fs::canonicalize(env::var("HOME")?)?;
    let data = fs::canonicalize(env::var("XDG_DATA_HOME")?)?;
    if root.parent() != Some(Path::new("/tmp"))
        || !root
            .file_name()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.starts_with("gearlab-gui-016."))
        || home != root.join("home")
        || data != root.join("data")
    {
        return Err("an isolated acceptance profile is required".into());
    }
    let port = APP
        .read_current_port()
        .ok_or("test desktop is not listening")?;
    let mut p = Probe(Connection::new(APP, &format!("127.0.0.1:{port}"), None));
    let out = run(&mut p, &root, &env::args().skip(1).collect::<Vec<_>>())?;
    println!("{}", serde_json::to_string_pretty(&out)?);
    Ok(())
}
