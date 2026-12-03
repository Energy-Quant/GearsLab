use crate::{parse_request, MotionRequest};
use std::ffi::CString;
use std::{
    env,
    fs::File,
    io::{Read, Write},
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::{ffi::OsStrExt, fs::MetadataExt},
    },
    path::{Component, Path, PathBuf},
    time::{Duration, SystemTime},
};

fn os_path(name: &str) -> Result<Option<PathBuf>, String> {
    match env::var_os(name) {
        None => Ok(None),
        Some(x) if x.is_empty() => Ok(None),
        Some(x) => {
            let p = PathBuf::from(x);
            if !p.is_absolute() {
                return Err(format!("{name} must be absolute"));
            }
            Ok(Some(p))
        }
    }
}
fn home() -> Result<PathBuf, String> {
    os_path("HOME")?.ok_or_else(|| "HOME not set".into())
}
pub fn data_dir() -> Result<PathBuf, String> {
    Ok(os_path("XDG_DATA_HOME")?
        .unwrap_or(home()?.join(".local/share"))
        .join("solidcraft"))
}
fn settings_path() -> Result<PathBuf, String> {
    Ok(os_path("SOLIDCRAFT_SETTINGS_DIR")?
        .unwrap_or(data_dir()?)
        .join("plugin-user-data/gearlab-configurator.json"))
}
fn state_path() -> Result<PathBuf, String> {
    Ok(os_path("XDG_STATE_HOME")?
        .unwrap_or(home()?.join(".local/state"))
        .join("gearlab-player"))
}
fn c(s: &std::ffi::OsStr) -> Result<CString, String> {
    CString::new(s.as_bytes()).map_err(|_| "invalid path".into())
}
// Walk every directory component through no-follow descriptors. No pathname is followed after validation.
fn directory(path: &Path, create: bool) -> Result<File, String> {
    if !path.is_absolute() {
        return Err("path must be absolute".into());
    }
    let fd = unsafe {
        libc::open(
            c(std::ffi::OsStr::new("/"))?.as_ptr(),
            libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC,
        )
    };
    if fd < 0 {
        return Err("cannot open root".into());
    }
    let mut dir = unsafe { File::from_raw_fd(fd) };
    for component in path.components() {
        let name = match component {
            Component::RootDir => continue,
            Component::Normal(s) => c(s)?,
            _ => return Err("invalid path component".into()),
        };
        let mut fd = unsafe {
            libc::openat(
                dir.as_raw_fd(),
                name.as_ptr(),
                libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
            )
        };
        if fd < 0
            && create
            && std::io::Error::last_os_error().kind() == std::io::ErrorKind::NotFound
        {
            let rc = unsafe { libc::mkdirat(dir.as_raw_fd(), name.as_ptr(), 0o700) };
            if rc < 0 && std::io::Error::last_os_error().kind() != std::io::ErrorKind::AlreadyExists
            {
                return Err("cannot create state directory".into());
            }
            fd = unsafe {
                libc::openat(
                    dir.as_raw_fd(),
                    name.as_ptr(),
                    libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
                )
            };
        }
        if fd < 0 {
            return Err("cannot open directory safely".into());
        }
        dir = unsafe { File::from_raw_fd(fd) };
    }
    Ok(dir)
}
fn open_file(dir: &File, name: &std::ffi::OsStr, flags: i32, mode: u32) -> Result<File, String> {
    let fd = unsafe {
        libc::openat(
            dir.as_raw_fd(),
            c(name)?.as_ptr(),
            flags | libc::O_NOFOLLOW | libc::O_CLOEXEC,
            mode,
        )
    };
    if fd < 0 {
        return Err("cannot open file safely".into());
    }
    Ok(unsafe { File::from_raw_fd(fd) })
}
fn read_current(path: &Path) -> Result<(MotionRequest, Vec<u8>), String> {
    let dir = directory(path.parent().ok_or("invalid settings path")?, false)?;
    let mut f = open_file(
        &dir,
        path.file_name().ok_or("invalid settings path")?,
        libc::O_RDONLY | libc::O_NONBLOCK,
        0,
    )?;
    let m = f.metadata().map_err(|_| "cannot stat settings")?;
    if !m.is_file()
        || m.uid() != unsafe { libc::geteuid() }
        || m.nlink() != 1
        || m.len() > crate::MAX_SETTINGS_BYTES as u64
    {
        return Err("invalid settings file".into());
    }
    let age = SystemTime::now()
        .duration_since(m.modified().map_err(|_| "invalid mtime")?)
        .map_err(|_| "future settings mtime")?;
    if age > Duration::from_secs(12) {
        return Err("stale request".into());
    }
    let mut bytes = Vec::new();
    std::io::Read::by_ref(&mut f)
        .take(crate::MAX_SETTINGS_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "cannot read settings")?;
    let after = f.metadata().map_err(|_| "cannot stat settings")?;
    if m.ino() != after.ino()
        || m.len() != after.len()
        || m.mtime() != after.mtime()
        || m.mtime_nsec() != after.mtime_nsec()
        || m.ctime() != after.ctime()
        || m.ctime_nsec() != after.ctime_nsec()
    {
        return Err("settings changed while reading".into());
    }
    let request = parse_request(&bytes).map_err(str::to_owned)?;
    Ok((request, bytes))
}
pub struct Receipt {
    pub request: MotionRequest,
    path: PathBuf,
    bytes: Vec<u8>,
}
impl Receipt {
    pub fn claim() -> Result<Self, String> {
        Self::claim_paths(settings_path()?, state_path()?)
    }
    fn claim_paths(path: PathBuf, state: PathBuf) -> Result<Self, String> {
        let (request, bytes) = read_current(&path)?;
        let dir = directory(&state, true)?;
        let m = dir.metadata().map_err(|_| "invalid state directory")?;
        if m.uid() != unsafe { libc::geteuid() } || m.mode() & 0o7777 != 0o700 {
            return Err("state directory must be owned and mode 0700".into());
        }
        // Claims persist without automatic cleanup. They may be cleared from the
        // private state directory after SolidCraft has completely exited; doing
        // so drops replay protection for those receipts.
        // Identity includes all request fields; collisions are safe refusals. A successful create is the atomic claim.
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        request.schema.hash(&mut h);
        request.seq.hash(&mut h);
        request.document_id.hash(&mut h);
        request.study.hash(&mut h);
        request.name.hash(&mut h);
        format!("{:?}", request.origin).hash(&mut h);
        let name = format!("claim-{:016x}", h.finish());
        let mut f = open_file(
            &dir,
            std::ffi::OsStr::new(&name),
            libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL,
            0o600,
        )
        .map_err(|_| "request already claimed or state unavailable")?;
        f.write_all(b"claimed\n")
            .and_then(|_| f.sync_all())
            .map_err(|_| "cannot persist claim")?;
        dir.sync_all()
            .map_err(|_| "cannot persist claim directory")?;
        let receipt = Self {
            request,
            path,
            bytes,
        };
        receipt.recheck()?;
        Ok(receipt)
    }
    pub fn recheck(&self) -> Result<(), String> {
        let (request, bytes) = read_current(&self.path)?;
        if request != self.request || bytes != self.bytes {
            return Err("request changed".into());
        }
        Ok(())
    }
}

pub fn read_control(path: &Path) -> Result<(u16, String), String> {
    let dir = directory(path, false)?;
    let m = dir.metadata().map_err(|_| "invalid control directory")?;
    if m.uid() != unsafe { libc::geteuid() } || m.mode() & 0o7777 != 0o700 {
        return Err("control directory must be owned and mode 0700".into());
    }
    let raw = read_control_file(&dir, "current.port", 64)?;
    let p = raw.strip_suffix('\n').unwrap_or(&raw);
    if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) {
        return Err("invalid current port".into());
    }
    let port = p
        .parse::<u16>()
        .ok()
        .filter(|n| *n != 0)
        .ok_or("invalid current port")?;
    let raw_token = read_control_file(&dir, &format!("{port}.token"), 128)?;
    let token = raw_token.strip_suffix('\n').unwrap_or(&raw_token);
    if token.len() != 64 || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("invalid control token format".into());
    }
    Ok((port, token.to_owned()))
}
fn read_control_file(dir: &File, name: &str, max: u64) -> Result<String, String> {
    let mut f = open_file(
        dir,
        std::ffi::OsStr::new(name),
        libc::O_RDONLY | libc::O_NONBLOCK,
        0,
    )
    .map_err(|_| format!("cannot safely open {name}"))?;
    let m = f.metadata().map_err(|_| "invalid control file")?;
    if !m.is_file()
        || m.uid() != unsafe { libc::geteuid() }
        || m.mode() & 0o177 != 0
        || m.nlink() != 1
        || m.len() > max
    {
        return Err(format!("invalid permissions, owner or size of {name}"));
    }
    let mut bytes = Vec::new();
    std::io::Read::by_ref(&mut f)
        .take(max + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "cannot read control file")?;
    let after = f.metadata().map_err(|_| "invalid control file")?;
    if bytes.is_empty()
        || bytes.len() as u64 > max
        || m.len() != after.len()
        || m.mtime() != after.mtime()
        || m.mtime_nsec() != after.mtime_nsec()
        || m.ctime() != after.ctime()
        || m.ctime_nsec() != after.ctime_nsec()
    {
        return Err(format!("invalid or changed {name}"));
    }
    if !bytes.is_ascii() {
        return Err(format!("non-ASCII {name}"));
    }
    String::from_utf8(bytes).map_err(|_| format!("invalid {name}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        os::unix::fs::{symlink, PermissionsExt},
        sync::atomic::{AtomicU64, Ordering},
    };
    static SERIAL: AtomicU64 = AtomicU64::new(0);
    #[test]
    fn control_files_are_private_and_not_links() {
        let root = env::temp_dir().join(format!(
            "gearlab-control-test-{}-{}",
            std::process::id(),
            SERIAL.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
        let port = root.join("current.port");
        let token = root.join("27878.token");
        fs::write(&port, b"27878\n").unwrap();
        fs::write(&token, format!("{}\n", "a".repeat(64))).unwrap();
        fs::set_permissions(&port, fs::Permissions::from_mode(0o600)).unwrap();
        fs::set_permissions(&token, fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(read_control(&root).unwrap().0, 27878);
        fs::set_permissions(&token, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(read_control(&root).is_err());
        fs::remove_file(&token).unwrap();
        symlink(&port, &token).unwrap();
        assert!(read_control(&root).is_err());
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn claim_once_and_reject_links_or_changed_request() {
        let root = env::temp_dir().join(format!(
            "gearlab-receipt-test-{}-{}",
            std::process::id(),
            SERIAL.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
        let path = root.join("request");
        let state = root.join("state");
        let request = br#"{"motion_request_v1":{"schema":1,"seq":5,"document_id":"doc","study":2,"name":"GearLab motion","origin":"attached"}}"#;
        fs::write(&path, request).unwrap();
        let receipt = Receipt::claim_paths(path.clone(), state.clone()).unwrap();
        assert!(Receipt::claim_paths(path.clone(), state.clone()).is_err());
        assert!(receipt.recheck().is_ok());
        fs::write(&path, b"{}").unwrap();
        assert!(receipt.recheck().is_err());
        let link = root.join("link");
        symlink(&path, &link).unwrap();
        assert!(read_current(&link).is_err());
        fs::set_permissions(&state, fs::Permissions::from_mode(0o755)).unwrap();
        fs::write(&path, request).unwrap();
        assert!(Receipt::claim_paths(path, state).is_err());
        fs::remove_dir_all(root).unwrap();
    }
}
