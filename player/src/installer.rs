//! Explicit, per-user Linux installation. This module has no external dependencies.
use std::env;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;

fn absolute_env(name: &str) -> Result<Option<PathBuf>, String> {
    match env::var_os(name) {
        None => Ok(None),
        Some(v) if v.is_empty() => Ok(None),
        Some(v) => {
            let p = PathBuf::from(v);
            if !p.is_absolute() {
                return Err(format!("{name} must be absolute"));
            }
            Ok(Some(p))
        }
    }
}

// Restrict unit paths rather than relying on several different systemd escaping rules.
fn safe_unit_path(path: &Path) -> Result<&str, String> {
    let s = path.to_str().ok_or("unit path is not UTF-8")?;
    if !path.is_absolute()
        || !s
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"/._-".contains(&b))
    {
        return Err(format!(
            "unsafe systemd path: {} (only ASCII letters, digits, /, ., _, - are supported)",
            path.display()
        ));
    }
    Ok(s)
}

fn render(
    binary: &Path,
    watched: &Path,
    settings: &Path,
    control: &Path,
) -> Result<(String, String), String> {
    let binary = safe_unit_path(binary)?;
    let watched = safe_unit_path(watched)?;
    let settings = safe_unit_path(settings)?;
    let control = safe_unit_path(control)?;
    Ok((format!("[Unit]\nDescription=GearLab player configuration watcher\n\n[Path]\nPathChanged={watched}\n\n[Install]\nWantedBy=default.target\n"),
        format!("[Unit]\nDescription=Handle GearLab player configuration change\n\n[Service]\nType=oneshot\nEnvironment=SOLIDCRAFT_SETTINGS_DIR={settings}\nEnvironment=SOLIDCRAFT_CONTROL_DIR={control}\nExecStart={binary} handle\n")))
}

fn existing_matches(path: &Path, data: &[u8]) -> Result<bool, String> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(format!("inspect {}: {e}", path.display())),
        Ok(m) if !m.file_type().is_file() => {
            Err(format!("refusing non-regular file {}", path.display()))
        }
        Ok(_) => {
            let found = fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
            if found == data {
                Ok(true)
            } else {
                Err(format!(
                    "refusing to overwrite differing file {}",
                    path.display()
                ))
            }
        }
    }
}

fn install_file(path: &Path, data: &[u8], mode: u32) -> Result<(), String> {
    if existing_matches(path, data)? {
        return Ok(());
    }
    // Write privately in the same directory, then publish atomically without replacement.
    let mut temp = None;
    for n in 0..1000 {
        let candidate = path.with_file_name(format!(".gearlab-install-{}-{n}", std::process::id()));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(mode)
            .open(&candidate)
        {
            Ok(f) => {
                temp = Some((candidate, f));
                break;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("create temporary file: {e}")),
        }
    }
    let (tmp, mut f) = temp.ok_or("cannot allocate temporary installation file")?;
    let result = (|| {
        f.set_permissions(fs::Permissions::from_mode(mode))
            .map_err(|e| format!("set permissions: {e}"))?;
        f.write_all(data)
            .map_err(|e| format!("write temporary file: {e}"))?;
        drop(f);
        match fs::hard_link(&tmp, path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                if existing_matches(path, data)? {
                    Ok(())
                } else {
                    Err(format!("file disappeared: {}", path.display()))
                }
            }
            Err(e) => Err(format!("publish {}: {e}", path.display())),
        }
    })();
    let _ = fs::remove_file(&tmp);
    result?;
    Ok(())
}

fn make_dir(path: &Path) -> Result<PathBuf, String> {
    fs::create_dir_all(path).map_err(|e| format!("create directory {}: {e}", path.display()))?;
    fs::canonicalize(path).map_err(|e| format!("resolve directory {}: {e}", path.display()))
}

// Resolve existing ancestors, without creating or reading control data. Reject `..`
// so missing suffixes cannot obscure how symlinks are resolved.
fn resolve_future(path: &Path) -> Result<PathBuf, String> {
    if !path.is_absolute()
        || path
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err(format!(
            "control path must be absolute and contain no ..: {}",
            path.display()
        ));
    }
    match fs::symlink_metadata(path) {
        Ok(_) => fs::canonicalize(path).map_err(|e| format!("resolve {}: {e}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let parent = path.parent().ok_or("control path has no parent")?;
            let name = path.file_name().ok_or("control path has no filename")?;
            Ok(resolve_future(parent)?.join(name))
        }
        Err(e) => Err(format!("inspect {}: {e}", path.display())),
    }
}

/// Install the running, user-verified executable and enable its user path unit.
pub fn install() -> Result<(), String> {
    let home = absolute_env("HOME")?.ok_or("HOME must be set")?;
    let config = absolute_env("XDG_CONFIG_HOME")?.unwrap_or_else(|| home.join(".config"));
    let data = absolute_env("XDG_DATA_HOME")?.unwrap_or_else(|| home.join(".local/share"));
    let solidcraft =
        absolute_env("SOLIDCRAFT_SETTINGS_DIR")?.unwrap_or_else(|| data.join("solidcraft"));
    let bin_dir = make_dir(&home.join(".local/bin"))?;
    let unit_dir = make_dir(&config.join("systemd/user"))?;
    let watch_dir = make_dir(&solidcraft.join("plugin-user-data"))?;
    let settings = watch_dir.parent().ok_or("watch directory has no parent")?;
    let control = resolve_future(
        &absolute_env("SOLIDCRAFT_CONTROL_DIR")?.unwrap_or_else(|| data.join("solidcraft/control")),
    )?;
    let binary = bin_dir.join("gearlab-player");
    let watched = watch_dir.join("gearlab-configurator.json");
    let path_unit = unit_dir.join("gearlab-player.path");
    let service_unit = unit_dir.join("gearlab-player.service");
    let (path_text, service_text) = render(&binary, &watched, settings, &control)?;
    let exe = env::current_exe().map_err(|e| format!("locate current executable: {e}"))?;
    let bytes = fs::read(&exe).map_err(|e| format!("read current executable: {e}"))?;
    // Check all collisions before creating any files. create_new also prevents race clobbers.
    for (p, contents) in [
        (&binary, bytes.as_slice()),
        (&path_unit, path_text.as_bytes()),
        (&service_unit, service_text.as_bytes()),
    ] {
        existing_matches(p, contents)?;
    }
    install_file(&binary, &bytes, 0o700)?;
    install_file(&service_unit, service_text.as_bytes(), 0o600)?;
    install_file(&path_unit, path_text.as_bytes(), 0o600)?;
    for args in [
        &["--user", "daemon-reload"][..],
        &["--user", "enable", "--now", "gearlab-player.path"][..],
    ] {
        let status = Command::new("systemctl")
            .args(args)
            .status()
            .map_err(|e| format!("run systemctl: {e}"))?;
        if !status.success() {
            return Err(format!("systemctl {} failed: {status}", args.join(" ")));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn units_and_path_safety() {
        let (p, s) = render(
            Path::new("/home/u/.local/bin/gearlab-player"),
            Path::new("/home/u/data/plugin-user-data/gearlab-configurator.json"),
            Path::new("/home/u/data"),
            Path::new("/home/u/custom/control"),
        )
        .unwrap();
        assert!(p.contains("PathChanged=/home/u/data/plugin-user-data/gearlab-configurator.json\n"));
        assert!(s.contains("Environment=SOLIDCRAFT_SETTINGS_DIR=/home/u/data\n"));
        assert!(s.contains("Environment=SOLIDCRAFT_CONTROL_DIR=/home/u/custom/control\n"));
        assert!(s.contains("ExecStart=/home/u/.local/bin/gearlab-player handle\n"));
        assert!(render(
            Path::new("/bin/player"),
            Path::new("/data/file"),
            Path::new("/unsafe path"),
            Path::new("/control")
        )
        .is_err());
        assert!(render(
            Path::new("/bin/player"),
            Path::new("/data/file"),
            Path::new("/data"),
            Path::new("/unsafe%path")
        )
        .is_err());
        for bad in ["/a b", "/a%z", "/a$b", "/a\"b", "/a\nb", "relative"] {
            assert!(safe_unit_path(Path::new(bad)).is_err());
        }
    }
    #[test]
    fn collisions_and_idempotence() {
        use std::os::unix::fs::symlink;
        let dir = env::temp_dir().join(format!("gearlab-installer-test-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let future = dir.join("missing/control");
        assert_eq!(
            resolve_future(&future).unwrap(),
            fs::canonicalize(&dir).unwrap().join("missing/control")
        );
        assert!(!future.exists());
        let alias = dir.join("alias");
        symlink(&dir, &alias).unwrap();
        assert_eq!(
            resolve_future(&alias.join("missing/control")).unwrap(),
            fs::canonicalize(&dir).unwrap().join("missing/control")
        );
        assert!(resolve_future(&dir.join("missing/../control")).is_err());
        let p = dir.join("file");
        install_file(&p, b"owned", 0o600).unwrap();
        install_file(&p, b"owned", 0o600).unwrap();
        assert!(install_file(&p, b"other", 0o600).is_err());
        let link = dir.join("link");
        symlink(&p, &link).unwrap();
        assert!(install_file(&link, b"owned", 0o600).is_err());
        assert_eq!(fs::read(&p).unwrap(), b"owned");
        fs::remove_dir_all(dir).unwrap();
    }
}
