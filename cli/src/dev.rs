//! Watch an application, rebuild it and restart its server until interrupted.
use std::{
    collections::BTreeMap,
    env,
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::{Result, build, error, packages, prerender};

const POLL_INTERVAL: Duration = Duration::from_millis(100);
const SETTLE_TIME: Duration = Duration::from_millis(150);
const SHUTDOWN_GRACE: Duration = Duration::from_millis(500);
const IGNORED: &[&str] = &["target", "node_modules", "dist", ".git"];
// Editors and local services write these while the watcher runs; watching them
// would feed the watcher its own output and rebuild in a loop.
const IGNORED_SUFFIXES: &[&str] = &[".log", ".tmp", ".swp", ".swo", ".bak", ".port"];
const DEPENDENCY_FILES: &[&str] = &[
    "package.json",
    "package-lock.json",
    "npm-shrinkwrap.json",
    "pnpm-lock.yaml",
    "yarn.lock",
    "bun.lock",
    "bun.lockb",
];

type Stamp = (u128, u64);
type Fingerprint = [u8; 32];
type Snapshot = BTreeMap<PathBuf, Stamp>;

#[cfg(unix)]
mod signal {
    use std::sync::atomic::{AtomicBool, Ordering};

    static TERMINATED: AtomicBool = AtomicBool::new(false);

    extern "C" fn terminate(_: libc::c_int) {
        TERMINATED.store(true, Ordering::SeqCst);
    }

    pub fn install() {
        unsafe {
            libc::signal(libc::SIGTERM, terminate as *const () as libc::sighandler_t);
            libc::signal(libc::SIGINT, terminate as *const () as libc::sighandler_t);
        }
    }

    pub fn terminated() -> bool {
        TERMINATED.load(Ordering::SeqCst)
    }
}

#[cfg(not(unix))]
mod signal {
    pub fn install() {}

    pub fn terminated() -> bool {
        false
    }
}

fn stamp(meta: &fs::Metadata) -> Stamp {
    let modified = meta
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |duration| duration.as_nanos());
    (modified, meta.len())
}

fn ignored(name: &OsStr) -> bool {
    let Some(name) = name.to_str() else {
        return true;
    };
    name.starts_with('.')
        || IGNORED.contains(&name)
        || IGNORED_SUFFIXES.iter().any(|suffix| name.ends_with(suffix))
}

/// The target directory Cargo reports, as a path `snapshot` walks, when it is
/// inside the application. `CARGO_TARGET_DIR` or Cargo configuration may name
/// it anything, so its contents cannot be ignored by name.
fn target_directory() -> Option<PathBuf> {
    #[derive(Deserialize)]
    struct Metadata {
        target_directory: PathBuf,
    }

    let output = Command::new("cargo")
        .args(["metadata", "--format-version", "1", "--no-deps"])
        .output()
        .ok()?;
    let metadata: Metadata = serde_json::from_slice(&output.stdout).ok()?;
    let root = env::current_dir().ok()?;
    let inside = metadata.target_directory.strip_prefix(root).ok()?;
    Some(Path::new(".").join(inside))
}

fn scan(path: &Path, target: Option<&Path>, files: &mut Snapshot) {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return;
    };
    if meta.file_type().is_symlink() {
        return;
    }
    if meta.is_file() {
        // Build inputs have arbitrary extensions (`include_str!("message.txt")`),
        // so every non-ignored file is a watch input.
        files.insert(path.to_path_buf(), stamp(&meta));
        return;
    }
    if !meta.is_dir() || Some(path) == target {
        return;
    }
    let Ok(entries) = fs::read_dir(path) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !ignored(&entry.file_name()) {
            scan(&path, target, files);
        }
    }
}

fn snapshot(target: Option<&Path>) -> Snapshot {
    let mut files = Snapshot::new();
    let Ok(entries) = fs::read_dir(".") else {
        return files;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let path = entry.path();
        if !ignored(&name) {
            scan(&path, target, &mut files);
        }
    }
    // A root config may be a symlink to a file outside the scanned tree.
    if let Ok(target) = fs::canonicalize(".rustjx.config")
        && let Ok(meta) = fs::metadata(&target)
        && meta.is_file()
    {
        files.insert(target, stamp(&meta));
    }
    // Cargo reads project-local configuration for `[env]`, runner selection and
    // build overrides. The directory is dot-prefixed, so add it explicitly.
    for path in [Path::new(".cargo/config.toml"), Path::new(".cargo/config")] {
        if let Ok(meta) = fs::metadata(path)
            && meta.is_file()
        {
            files.insert(path.to_path_buf(), stamp(&meta));
        }
    }
    files
}

fn dependency_fingerprint() -> Result<Fingerprint> {
    let mut digest = Sha256::new();
    for &path in DEPENDENCY_FILES {
        digest.update(path.as_bytes());
        match fs::read(path) {
            Ok(bytes) => {
                digest.update([1]);
                digest.update((bytes.len() as u64).to_le_bytes());
                digest.update(bytes);
            }
            Err(cause) if cause.kind() == std::io::ErrorKind::NotFound => {
                digest.update([0]);
            }
            Err(cause) => return Err(cause.into()),
        }
    }
    Ok(digest.finalize().into())
}

fn check_child(child: &mut Option<Child>) {
    let Some(process) = child.as_mut() else {
        return;
    };
    match process.try_wait() {
        Ok(None) => {}
        Ok(Some(status)) => {
            eprintln!("dev: server exited ({status})");
            *child = None;
        }
        Err(cause) => {
            eprintln!("dev: could not check server: {cause}");
            *child = None;
        }
    }
}

fn wait_for_change(
    previous: &Snapshot,
    target: Option<&Path>,
    child: &mut Option<Child>,
) -> Snapshot {
    loop {
        if signal::terminated() {
            return previous.clone();
        }
        check_child(child);
        let next = snapshot(target);
        if &next != previous {
            let mut last = next;
            let mut deadline = Instant::now() + SETTLE_TIME;
            loop {
                if signal::terminated() {
                    return previous.clone();
                }
                if Instant::now() >= deadline {
                    return last;
                }
                thread::sleep(Duration::from_millis(30));
                let now = snapshot(target);
                if now != last {
                    last = now;
                    deadline = Instant::now() + SETTLE_TIME;
                }
            }
        }
        thread::sleep(POLL_INTERVAL);
    }
}

#[cfg(unix)]
fn terminate_child(process: &mut Child) {
    let pid = process.id() as i32;
    // The server runs in its own process group, so one signal reaches the whole
    // tree (cargo run and the binary it launches).
    unsafe {
        if libc::kill(-pid, libc::SIGTERM) != 0 {
            let _ = libc::kill(pid, libc::SIGTERM);
        }
    }
    let deadline = Instant::now() + SHUTDOWN_GRACE;
    while Instant::now() < deadline {
        if matches!(process.try_wait(), Ok(Some(_))) {
            return;
        }
        thread::sleep(Duration::from_millis(25));
    }
    unsafe {
        libc::kill(-pid, libc::SIGKILL);
    }
    let _ = process.kill();
}

#[cfg(windows)]
fn terminate_child(process: &mut Child) {
    let _ = Command::new("taskkill")
        .args(["/PID", &process.id().to_string(), "/T", "/F"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    let _ = process.kill();
}

#[cfg(not(any(unix, windows)))]
fn terminate_child(process: &mut Child) {
    let _ = process.kill();
}

fn stop_child(child: &mut Option<Child>) {
    if let Some(mut process) = child.take() {
        terminate_child(&mut process);
        let _ = process.wait();
    }
}

fn preflight() -> Result<()> {
    // Manifest parsing, dependency resolution and config parsing all run inside
    // the watched retry loop, so a broken file at startup recovers in place.
    for file in ["Cargo.toml", "package.json", "app/style.css"] {
        if !Path::new(file).is_file() {
            return Err(error(format!(
                "Missing {file}. Run cargo rustjx dev from the application root."
            )));
        }
    }
    Ok(())
}

/// Windows locks the executable of a running process against deletion, but not
/// against renaming. Move the server's executable aside so that Cargo can write
/// the new one while the old server keeps answering requests.
#[cfg(windows)]
fn set_aside(executable: &Path) {
    let old = executable.with_extension("old.exe");
    // A file that cannot be removed is the running server, moved by an earlier
    // build. The executable Cargo is about to replace is then not in use.
    if old.exists() && fs::remove_file(&old).is_err() {
        return;
    }
    let _ = fs::rename(executable, old);
}

/// Put the executable back when a failed build produced no replacement.
#[cfg(windows)]
fn restore(executable: &Path) {
    if !executable.exists() {
        let _ = fs::rename(executable.with_extension("old.exe"), executable);
    }
}

#[cfg(not(windows))]
fn set_aside(_: &Path) {}

#[cfg(not(windows))]
fn restore(_: &Path) {}

fn rebuild(
    installed: &mut Option<Fingerprint>,
    executable: &mut Option<PathBuf>,
) -> Result<Option<String>> {
    let fingerprint = dependency_fingerprint()?;
    if installed.as_ref() != Some(&fingerprint) {
        packages::prepare(packages::Dependencies::Install)?;
        *installed = Some(dependency_fingerprint()?);
    }
    build::assets(packages::Dependencies::Installed, false)?;
    let (_, _, binary) = crate::project()?;
    if let Some(executable) = executable.as_deref() {
        set_aside(executable);
    }
    let compiled = prerender::compile_dev(binary.as_deref());
    if let Some(executable) = executable.as_deref() {
        restore(executable);
    }
    *executable = Some(compiled?);
    Ok(binary)
}

fn rebuild_until_stable(
    current: &mut Snapshot,
    target: &mut Option<PathBuf>,
    installed: &mut Option<Fingerprint>,
    executable: &mut Option<PathBuf>,
) -> Result<Option<String>> {
    loop {
        if signal::terminated() {
            return Ok(None);
        }
        // Resolved for every build, so an edit to Cargo's configuration applies.
        *target = target_directory().or(target.take());
        let before = snapshot(target.as_deref());
        let result = rebuild(installed, executable);
        let after = snapshot(target.as_deref());
        *current = after;
        if signal::terminated() {
            return Ok(None);
        }
        if *current != before {
            continue;
        }
        return result;
    }
}

/// Launch the application through Cargo so its configured target runner and
/// `[env]` values are applied to the server process.
fn spawn(binary: Option<&str>, generation: &str) -> std::io::Result<Child> {
    let mut command = Command::new("cargo");
    command.args(["run", "--quiet"]);
    if let Some(binary) = binary {
        command.args(["--bin", binary]);
    }
    command
        .env("RUSTJX_DEV_GENERATION", generation)
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    command.spawn()
}

/// Rebuild the application on source changes and restart its server.
pub fn run() -> Result<()> {
    preflight()?;
    signal::install();
    let session = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    let mut generation = 0u64;
    let mut child = None;
    let mut installed = None;
    let mut current = Snapshot::new();
    let mut target = None;
    let mut executable = None;
    while !signal::terminated() {
        let result =
            rebuild_until_stable(&mut current, &mut target, &mut installed, &mut executable);
        if signal::terminated() {
            break;
        }
        match result {
            Ok(binary) => {
                stop_child(&mut child);
                generation += 1;
                let generation = format!("{session}-{generation}");
                match spawn(binary.as_deref(), &generation) {
                    Ok(process) => {
                        eprintln!("dev: watching project files (generation {generation})");
                        child = Some(process);
                    }
                    Err(cause) => {
                        eprintln!(
                            "dev: could not start the server: {cause}\ndev: waiting for changes..."
                        );
                    }
                }
            }
            Err(cause) => {
                eprintln!("dev: build failed: {cause}\ndev: waiting for changes...");
            }
        }
        current = wait_for_change(&current, target.as_deref(), &mut child);
    }
    stop_child(&mut child);
    Ok(())
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn a_running_executable_can_be_replaced_or_restored() {
        let dir = tempfile::tempdir().unwrap();
        let executable = dir.path().join("server.exe");
        let system = env::var_os("SystemRoot").unwrap();
        fs::copy(
            Path::new(&system).join("System32").join("ping.exe"),
            &executable,
        )
        .unwrap();
        let mut server = Command::new(&executable)
            .args(["-n", "30", "127.0.0.1"])
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let locked = fs::remove_file(&executable).is_err();

        // A failed build leaves the running executable under its own name.
        set_aside(&executable);
        let moved = !executable.exists();
        restore(&executable);
        let restored = executable.exists();

        // Two builds in a row, without a server restart between them.
        set_aside(&executable);
        fs::write(&executable, "first build").unwrap();
        set_aside(&executable);
        let replaced = fs::remove_file(&executable);

        // When nothing needs compiling, Cargo links the executable to the file
        // that is still running. The next build has to get past that too.
        let old = executable.with_extension("old.exe");
        fs::hard_link(&old, &executable).unwrap();
        set_aside(&executable);
        let linked = !executable.exists() && old.exists();
        let running = server.try_wait().unwrap().is_none();

        let _ = server.kill();
        let _ = server.wait();
        assert!(locked, "Windows should lock a running executable");
        assert!(moved && restored);
        replaced.unwrap();
        assert!(linked);
        assert!(running);
    }
}
