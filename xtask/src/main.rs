use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    env,
    error::Error,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::Command,
};
use zip::{write::FileOptions, CompressionMethod, DateTime, ZipWriter};

type Result<T> = std::result::Result<T, Box<dyn Error>>;
fn fail(message: impl Into<String>) -> Box<dyn Error> {
    io::Error::other(message.into()).into()
}
fn run(c: &mut Command) -> Result<()> {
    let status = c.status()?;
    if !status.success() {
        return Err(fail(format!("command {c:?} failed: {status}")));
    }
    Ok(())
}
fn field<'a>(v: &'a serde_json::Value, key: &str) -> Result<&'a str> {
    v.get(key)
        .and_then(|v| v.as_str())
        .ok_or_else(|| fail(format!("missing string {key}")))
}
fn package(output: &Path) -> Result<()> {
    if !output.is_absolute() {
        return Err(fail("output directory must be absolute"));
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .ok_or_else(|| fail("missing repository root"))?;
    let config = root.join("configurator");
    let package = config.join("package");
    let manifest_bytes = fs::read(package.join("plugin.json"))?;
    let manifest: serde_json::Value = serde_json::from_slice(&manifest_bytes)?;
    let cargo_bytes = fs::read_to_string(config.join("Cargo.toml"))?;
    let cargo: toml::Value = cargo_bytes.parse()?;
    let crate_info = cargo
        .get("package")
        .ok_or_else(|| fail("missing Cargo package"))?;
    let name = field(&manifest, "id")?;
    let version = field(&manifest, "version")?;
    if crate_info.get("name").and_then(|x| x.as_str()) != Some(name)
        || crate_info.get("version").and_then(|x| x.as_str()) != Some(version)
    {
        return Err(fail("Cargo and plugin identity/version differ"));
    }
    if name.is_empty()
        || version.is_empty()
        || !name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
        || !version
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b".-+".contains(&c))
    {
        return Err(fail("unsafe package identity"));
    }
    let module = field(
        manifest
            .get("runtime")
            .ok_or_else(|| fail("missing runtime"))?,
        "module",
    )?;
    if module.is_empty()
        || Path::new(module).file_name().and_then(|x| x.to_str()) != Some(module)
        || !module.ends_with(".wasm")
    {
        return Err(fail("runtime.module must be a WASM filename"));
    }
    fs::create_dir_all(output)?;
    let stage = tempfile::Builder::new()
        .prefix(".gearlab-")
        .tempdir_in(output)?;
    let target = stage.path().join("target");
    run(Command::new("cargo")
        .args([
            "build",
            "--locked",
            "--release",
            "--target",
            "wasm32-unknown-unknown",
            "--target-dir",
        ])
        .arg(&target)
        .arg("--manifest-path")
        .arg(config.join("Cargo.toml")))?;
    if fs::read(package.join("plugin.json"))? != manifest_bytes
        || fs::read_to_string(config.join("Cargo.toml"))? != cargo_bytes
    {
        return Err(fail("package identity files changed during build; retry"));
    }
    let wasm = target
        .join("wasm32-unknown-unknown/release")
        .join(format!("{}.wasm", name.replace('-', "_")));
    let component = stage.path().join(module);
    run(Command::new("wasm-tools")
        .args(["component", "new"])
        .arg(wasm)
        .arg("-o")
        .arg(&component))?;
    let mut files = BTreeMap::new();
    files.insert("plugin.json".to_owned(), manifest_bytes);
    if files
        .insert(module.to_owned(), fs::read(&component)?)
        .is_some()
    {
        return Err(fail("duplicate module name"));
    }
    for entry in fs::read_dir(package.join("icons"))? {
        let entry = entry?;
        let path = entry.path();
        if path.extension().and_then(|x| x.to_str()) == Some("svg") && entry.file_type()?.is_file()
        {
            let name = format!(
                "icons/{}",
                entry
                    .file_name()
                    .into_string()
                    .map_err(|_| fail("non-UTF-8 icon filename"))?
            );
            files.insert(name, fs::read(path)?);
        }
    }
    let candidate = stage.path().join("candidate.zip");
    let mut zip = ZipWriter::new(fs::File::create(&candidate)?);
    let options = FileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .last_modified_time(DateTime::default())
        .unix_permissions(0o644);
    for (name, data) in files {
        zip.start_file(name, options)?;
        zip.write_all(&data)?;
    }
    zip.finish()?;
    let home = stage.path().join("home");
    fs::create_dir(&home)?;
    let mut check = Command::new("solidcraft-cli");
    check
        .arg("--plugins-dir")
        .arg(stage.path().join("plugins"))
        .args(["plugin", "check"])
        .arg(&candidate)
        .arg("--json");
    check
        .env("HOME", &home)
        .env("SOLIDCRAFT_SETTINGS_DIR", home.join("settings"));
    for key in ["DATA", "CACHE", "CONFIG", "STATE"] {
        check.env(format!("XDG_{key}_HOME"), home.join(key.to_lowercase()));
    }
    check.env("XDG_RUNTIME_DIR", &home);
    let result = check.output()?;
    let report: serde_json::Value = serde_json::from_slice(&result.stdout).map_err(|e| {
        fail(format!(
            "invalid host check JSON: {e}; stderr: {}",
            String::from_utf8_lossy(&result.stderr)
        ))
    })?;
    if !result.status.success()
        || report.get("ok").and_then(|v| v.as_bool()) != Some(true)
        || report
            .get("problems")
            .and_then(|v| v.as_array())
            .map(|x| !x.is_empty())
            != Some(false)
    {
        return Err(fail(format!(
            "SolidCraft package check failed: {}; {}",
            report.get("problems").unwrap_or(&report),
            String::from_utf8_lossy(&result.stderr)
        )));
    }
    let bytes = fs::read(&candidate)?;
    let final_path = output.join(format!("{name}-{version}.zip"));
    match fs::hard_link(&candidate, &final_path) {
        Ok(()) => (),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
            if fs::read(&final_path)? != bytes {
                return Err(fail(format!(
                    "refusing to replace different ZIP: {}",
                    final_path.display()
                )));
            }
        }
        Err(e) => return Err(e.into()),
    }
    println!(
        "{}\nSHA-256 {:x}",
        final_path.display(),
        Sha256::digest(&bytes)
    );
    Ok(())
}
fn main() {
    let args: Vec<_> = env::args_os().collect();
    let result = if args.len() == 3 && args[1] == "package" {
        package(&PathBuf::from(&args[2]))
    } else {
        Err(fail("usage: cargo run --locked --manifest-path xtask/Cargo.toml -- package <absolute-output-dir>"))
    };
    if let Err(e) = result {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}
