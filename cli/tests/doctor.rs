use std::{
    collections::BTreeMap,
    env::consts::EXE_SUFFIX,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

fn snapshot(dir: &Path) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
    let mut files = BTreeMap::new();
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let contents = if path.is_dir() {
            files.extend(snapshot(&path));
            None
        } else {
            Some(fs::read(&path).unwrap())
        };
        files.insert(path, contents);
    }
    files
}

fn doctor(dir: &Path, code: i32) -> String {
    let before = snapshot(dir);
    let output = Command::new(env!("CARGO_BIN_EXE_cargo-rustjx"))
        .args(["rustjx", "doctor"])
        .current_dir(dir)
        .env_clear()
        .env("PATH", dir.join("private-bin"))
        .env("CARGO_HOME", dir.join("private-cache"))
        .env("RUSTJX_PUBLIC_URL", "https://private-origin.invalid")
        .output()
        .unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8(output.stdout).unwrap(),
        String::from_utf8(output.stderr).unwrap()
    );
    assert_eq!(output.status.code(), Some(code), "{text}");
    assert!(!text.contains("private-"), "{text}");
    assert_eq!(snapshot(dir), before);
    text
}

fn tool(path: PathBuf) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, "#!/bin/sh\necho ran > tool-ran\nexit 1\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }
}

fn starter() -> tempfile::TempDir {
    let app = tempfile::tempdir().unwrap();
    let dir = app.path();
    for program in ["cargo", "rustc"] {
        tool(dir.join(format!("private-bin/{program}{EXE_SUFFIX}")));
    }
    fs::write(
        dir.join("Cargo.toml"),
        "[package]\nname = 'starter'\nversion = '0.1.0'\n[dependencies.rustjx]\nversion = '0.3'",
    )
    .unwrap();
    fs::write(dir.join("Cargo.lock"), "# do not update\n").unwrap();
    fs::create_dir(dir.join("src")).unwrap();
    fs::write(dir.join("src/main.rs"), include_str!("../template/main.rs")).unwrap();
    fs::create_dir(dir.join("app")).unwrap();
    fs::write(dir.join("app/style.css"), "body {}").unwrap();
    fs::write(
        dir.join("app/page.tsx"),
        include_str!("../template/page.tsx"),
    )
    .unwrap();
    app
}

// Caches every platform's package and returns the metadata and binary paths.
fn cache_esbuild(dir: &Path) -> Vec<(PathBuf, PathBuf)> {
    let packages: serde_json::Value =
        serde_json::from_str(include_str!("../src/packages.json")).unwrap();
    let mut files = Vec::new();
    for (name, package) in packages.as_object().unwrap() {
        if !name.starts_with("@esbuild/") {
            continue;
        }
        let version = package["version"].as_str().unwrap();
        let cache = dir.join(format!("private-cache/rustjx/esbuild-{version}/{name}"));
        let metadata = cache.join("package.json");
        let binary = cache.join(if name.starts_with("@esbuild/win32-") {
            "esbuild.exe"
        } else {
            "bin/esbuild"
        });
        tool(binary.clone());
        fs::write(&metadata, package.to_string()).unwrap();
        files.push((metadata, binary));
    }
    files
}

#[test]
fn starter_with_local_tools_never_runs_them() {
    let app = starter();
    let dir = app.path();
    let shim = if cfg!(windows) { "tsc.cmd" } else { "tsc" };
    tool(dir.join("node_modules/.bin").join(shim));
    cache_esbuild(dir);

    let text = doctor(dir, 0);
    assert!(text.contains("RustJX dependency declared"), "{text}");
    assert!(text.contains("Using default configuration"), "{text}");
    assert!(text.contains("esbuild cached"), "{text}");
    assert!(text.contains("Local TypeScript compiler found"), "{text}");
    assert!(!text.contains("WARN"), "{text}");
}

#[test]
fn missing_optional_tools_only_warn() {
    let app = starter();
    fs::write(app.path().join(".rustjx.config"), "[server]\nhost = '::1'").unwrap();
    let text = doctor(app.path(), 0);
    assert!(text.contains("Valid .rustjx.config"), "{text}");
    assert!(text.contains("WARN  esbuild"), "{text}");
    assert!(text.contains("first build needs internet access"), "{text}");
    assert!(text.contains("WARN  TypeScript"), "{text}");
    assert!(text.contains("npm install --save-dev typescript"), "{text}");
    assert!(text.contains("No blocking issues found"), "{text}");
}

#[test]
fn broken_esbuild_caches_need_repair() {
    for (case, problem) in [
        ("wrong version", "invalid package metadata"),
        ("missing metadata", "invalid package metadata"),
        ("missing binary", "no executable"),
    ] {
        let app = starter();
        for (metadata, binary) in cache_esbuild(app.path()) {
            match case {
                "wrong version" => fs::write(metadata, r#"{"version":"0.0.0"}"#),
                "missing metadata" => fs::remove_file(metadata),
                _ => fs::remove_file(binary),
            }
            .unwrap();
        }
        let text = doctor(app.path(), 1);
        assert!(text.contains("ERROR Cached esbuild"), "{case}: {text}");
        assert!(text.contains(problem), "{case}: {text}");
        assert!(text.contains("Delete rustjx/esbuild-"), "{case}: {text}");
        assert!(text.contains("cargo rustjx build"), "{case}: {text}");
        assert!(text.contains("Blocking issues found: 1"), "{case}: {text}");
    }
}

#[test]
fn invalid_config_reports_parser_and_address_errors() {
    let app = starter();
    for (config, reason) in [
        ("[i18n]\ndefault_locale = 'en_US'", "invalid locale tag"),
        ("[server]\nhost = 'localhost:80'", "without a port"),
    ] {
        fs::write(app.path().join(".rustjx.config"), config).unwrap();
        let text = doctor(app.path(), 1);
        assert!(text.contains(reason), "{text}");
        assert!(text.contains("Fix .rustjx.config"), "{text}");
        assert!(text.contains("WARN  TypeScript"), "{text}");
    }
}

#[test]
fn missing_prerequisites_are_reported_together() {
    let dir = tempfile::tempdir().unwrap();
    let text = doctor(dir.path(), 1);
    for message in [
        "cargo not found",
        "rustc not found",
        "Install stable Rust",
        "Cannot read Cargo.toml",
        "application root",
        "Missing app/ directory",
        "Missing app/style.css",
        "Blocking issues found: 5",
    ] {
        assert!(text.contains(message), "{text}");
    }
}

#[test]
fn dependency_checks_do_not_require_resolution() {
    let app = starter();
    let dir = app.path();
    tool(dir.join("node_modules/typescript/bin/tsc"));
    let manifest = |spec: &str| {
        fs::write(
            dir.join("Cargo.toml"),
            format!("[package]\nname = 'app'\n{spec}"),
        )
        .unwrap()
    };
    manifest("[dependencies]\nengine = { package = 'rustjx', path = 'not-installed' }");
    let text = doctor(dir, 0);
    assert!(text.contains("RustJX dependency declared"), "{text}");
    assert!(text.contains("Local TypeScript compiler found"), "{text}");

    manifest("[dependencies]\nengine.workspace = true");
    let text = doctor(dir, 0);
    assert!(text.contains("inconclusive"), "{text}");
    assert!(text.contains("[workspace.dependencies]"), "{text}");

    manifest(
        "[dependencies]\nengine.workspace = true\n[workspace.dependencies]\nengine = { package = 'rustjx', version = '0.3' }",
    );
    let text = doctor(dir, 0);
    assert!(text.contains("RustJX dependency declared"), "{text}");

    manifest(
        "[dependencies]\nrustjx = { package = 'other', version = '1' }\n[dev-dependencies]\nrustjx = '0.3'",
    );
    let text = doctor(dir, 1);
    assert!(text.contains("Add rustjx under [dependencies]"), "{text}");

    manifest("[dependencies]\nrustjx = {}");
    let text = doctor(dir, 1);
    assert!(
        text.contains("Specify a version, path or git URL"),
        "{text}"
    );

    manifest("[dependencies");
    let text = doctor(dir, 1);
    assert!(text.contains("Fix Cargo.toml"), "{text}");
}

#[test]
fn declared_rustjx_does_not_hide_missing_workspace_entries() {
    let app = starter();
    let manifest = |workspace: &str| {
        fs::write(
            app.path().join("Cargo.toml"),
            format!(
                "[package]\nname = 'app'\n[dependencies]\nrustjx = '0.3'\n[target.'cfg(unix)'.dependencies]\nlibc.workspace = true\n{workspace}"
            ),
        )
        .unwrap()
    };
    manifest("[workspace]");
    let text = doctor(app.path(), 1);
    assert!(text.contains("Dependency libc inherits"), "{text}");
    assert!(text.contains("Blocking issues found: 1"), "{text}");

    // Without a local [workspace], the entry may exist in a parent workspace.
    for workspace in ["[workspace.dependencies]\nlibc = '0.2'", ""] {
        manifest(workspace);
        let text = doctor(app.path(), 0);
        assert!(text.contains("RustJX dependency declared"), "{text}");
    }
}
