use std::{env, fs, path::Path};

use crate::{Result, config::Config, error, packages, typescript_command};

// Even --version can make a rustup proxy install a project-specific toolchain.
fn on_path(program: &str) -> bool {
    let binary = format!("{program}{}", env::consts::EXE_SUFFIX);
    env::var_os("PATH").is_some_and(|paths| {
        env::split_paths(&paths).any(|dir| {
            let Ok(meta) = dir.join(&binary).metadata() else {
                return false;
            };
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if meta.permissions().mode() & 0o111 == 0 {
                    return false;
                }
            }
            meta.is_file()
        })
    })
}

enum Dependency {
    Declared,
    NeedsWorkspace,
}

fn dependency() -> Result<Dependency> {
    let source = fs::read_to_string("Cargo.toml").map_err(|cause| {
        error(format!(
            "Cannot read Cargo.toml: {cause}. Run cargo rustjx doctor from the application root."
        ))
    })?;
    let manifest: toml::Value = toml::from_str(&source)
        .map_err(|cause| error(format!("Fix Cargo.toml: {}", cause.message())))?;
    let name = manifest
        .get("package")
        .and_then(|package| package.get("name"))
        .and_then(toml::Value::as_str);
    if name.is_none_or(|name| name.trim().is_empty()) {
        return Err(error(
            "Cargo.toml needs a [package] name. Run cargo rustjx doctor in an application package.",
        ));
    }

    let targets = manifest
        .get("target")
        .and_then(toml::Value::as_table)
        .into_iter()
        .flat_map(|targets| targets.values());
    let dependencies = std::iter::once(&manifest)
        .chain(targets)
        .filter_map(|scope| scope.get("dependencies")?.as_table())
        .flatten();
    let workspace = manifest.get("workspace");
    let mut declared = false;
    let mut needs_workspace = false;
    for (key, mut spec) in dependencies {
        if spec.get("workspace").and_then(toml::Value::as_bool) == Some(true) {
            // An inherited alias can refer to RustJX even if its key doesn't.
            let Some(declaration) = workspace
                .and_then(|w| w.get("dependencies"))
                .and_then(|deps| deps.get(key))
            else {
                if workspace.is_some() {
                    return Err(error(format!(
                        "Dependency {key} inherits from this workspace, but has no entry in [workspace.dependencies] in Cargo.toml."
                    )));
                }
                needs_workspace = true;
                continue;
            };
            spec = declaration;
        }
        let package = spec.get("package").and_then(toml::Value::as_str);
        if package.unwrap_or(key) != "rustjx" {
            continue;
        }
        if spec.is_str()
            || ["version", "path", "git"]
                .iter()
                .any(|field| spec.get(*field).is_some_and(toml::Value::is_str))
        {
            // Later entries can still inherit from a missing workspace entry.
            declared = true;
            continue;
        }
        return Err(error(
            "Invalid rustjx dependency in Cargo.toml. Specify a version, path or git URL.",
        ));
    }
    if declared {
        Ok(Dependency::Declared)
    } else if needs_workspace {
        Ok(Dependency::NeedsWorkspace)
    } else {
        Err(error(
            "RustJX dependency missing. Add rustjx under [dependencies] in Cargo.toml.",
        ))
    }
}

pub(super) fn run() -> Result<()> {
    let mut errors = 0;
    let mut fail = |message: &str| {
        errors += 1;
        println!("ERROR {message}");
    };

    for program in ["cargo", "rustc"] {
        if on_path(program) {
            println!("OK    {program} found on PATH");
        } else {
            fail(&format!(
                "{program} not found on PATH. Install stable Rust and add its bin directory to PATH."
            ));
        }
    }
    match dependency() {
        Ok(Dependency::Declared) => println!("OK    RustJX dependency declared"),
        Ok(Dependency::NeedsWorkspace) => println!(
            "WARN  RustJX dependency check inconclusive. Check [workspace.dependencies] in the workspace root."
        ),
        Err(cause) => fail(&cause.to_string()),
    }
    if Path::new("app").is_dir() {
        println!("OK    app/ directory found");
    } else {
        fail("Missing app/ directory. Create it in the application root.");
    }
    if Path::new("app/style.css").is_file() {
        println!("OK    app/style.css found");
    } else {
        fail("Missing app/style.css. Create the application's stylesheet.");
    }
    match Config::read().and_then(|config| config.address()) {
        Ok(_) if Path::new(".rustjx.config").is_file() => println!("OK    Valid .rustjx.config"),
        Ok(_) => println!("OK    Using default configuration"),
        Err(cause) => fail(&format!(
            "{cause}. Fix .rustjx.config or remove it to use the defaults."
        )),
    }
    match packages::esbuild_cached() {
        Ok(true) => println!("OK    esbuild cached for this platform"),
        Ok(false) => {
            println!("WARN  esbuild is not cached yet. The first build needs internet access.")
        }
        Err(cause) => fail(&cause.to_string()),
    }
    if typescript_command().is_some() {
        println!("OK    Local TypeScript compiler found");
    } else {
        println!(
            "WARN  TypeScript is missing. To use cargo rustjx check, run: npm install --save-dev typescript"
        );
    }

    if errors > 0 {
        return Err(error(format!("Blocking issues found: {errors}.")));
    }
    println!("\nNo blocking issues found.");
    Ok(())
}
