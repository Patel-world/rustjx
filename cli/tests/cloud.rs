#![cfg(unix)]

use std::{
    env, fs,
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Command, Output},
};

fn tool(path: &Path, body: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, body).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

fn run(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_cargo-rustjx"))
        .current_dir(dir)
        .env_clear()
        .env("PATH", env::join_paths([dir.join("bin")]).unwrap())
        .env("HOME", dir)
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn cloud_install_runs_cargo_with_fixed_arguments() {
    let dir = tempfile::tempdir().unwrap();
    tool(
        &dir.path().join("bin/cargo"),
        "#!/bin/sh\nprintf '%s\\n' \"$@\" > cargo-args\n",
    );

    let output = run(dir.path(), &["rustjx", "cloud", "install"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stderr.is_empty());
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("rjx --version"), "{stdout}");
    assert!(stdout.contains("~/.cargo/bin"), "{stdout}");
    assert!(stdout.contains("PATH"), "{stdout}");
    let args = fs::read_to_string(dir.path().join("cargo-args")).unwrap();
    assert_eq!(args, "install\nrjx-cloud\n--locked\n");
}

#[test]
fn cloud_install_stops_when_rjx_already_exists() {
    let dir = tempfile::tempdir().unwrap();
    let existing = dir.path().join("bin/rjx");
    tool(&existing, "#!/bin/sh\n");
    tool(
        &dir.path().join("bin/cargo"),
        "#!/bin/sh\ntouch cargo-ran\nexit 0\n",
    );

    let output = run(dir.path(), &["cloud", "install"]);
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.contains(&existing.display().to_string()),
        "{stderr}"
    );
    assert!(stderr.contains("Not installing"), "{stderr}");
    assert!(!dir.path().join("cargo-ran").exists());
}

#[test]
fn cloud_install_surfaces_cargo_failure() {
    let dir = tempfile::tempdir().unwrap();
    tool(
        &dir.path().join("bin/cargo"),
        "#!/bin/sh\necho 'network unavailable' >&2\nexit 1\n",
    );

    let output = run(dir.path(), &["cloud", "install"]);
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("cargo exited with"), "{stderr}");
    assert!(stderr.contains("1"), "{stderr}");
}

#[test]
fn cloud_help_and_incomplete_commands_never_start_cargo() {
    let dir = tempfile::tempdir().unwrap();
    tool(
        &dir.path().join("bin/cargo"),
        "#!/bin/sh\ntouch cargo-ran\nexit 0\n",
    );

    let help = run(dir.path(), &["rustjx", "--help"]);
    assert!(help.status.success());
    let stdout = String::from_utf8(help.stdout).unwrap();
    assert!(stdout.contains("cargo rustjx cloud install"), "{stdout}");

    for args in [
        &["cloud", "--help"][..],
        &["cloud", "install", "--help"][..],
        &["help", "cloud"][..],
        &["help", "cloud", "install"][..],
        &["rustjx", "cloud", "install", "-h"][..],
    ] {
        let output = run(dir.path(), args);
        assert!(output.status.success(), "{args:?}");
        assert!(output.stderr.is_empty(), "{args:?}");
        let stdout = String::from_utf8(output.stdout).unwrap();
        assert!(
            stdout.starts_with("Usage: cargo rustjx cloud install"),
            "{args:?}: {stdout}"
        );
    }

    for args in [
        &["cloud"][..],
        &["cloud", "install", "extra"][..],
        &["cloud", "remove"][..],
    ] {
        let output = run(dir.path(), args);
        assert!(!output.status.success(), "{args:?}");
        assert!(output.stdout.is_empty(), "{args:?}");
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(stderr.contains("unrecognized arguments"), "{args:?}: {stderr}");
    }
    assert!(!dir.path().join("cargo-ran").exists());
}
