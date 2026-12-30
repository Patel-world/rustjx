//! Run the application's own route handlers to produce the release documents.
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write,
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

use serde::Deserialize;

use crate::{Result, error};

fn compile_binaries(
    binary: Option<&str>,
    release: bool,
    for_host: bool,
    failure: &str,
) -> Result<Vec<PathBuf>> {
    let mut cargo = Command::new("cargo");
    cargo
        .arg("build")
        .arg("--message-format=json-render-diagnostics");
    if release {
        cargo.arg("--release");
    }
    if for_host {
        cargo.args(["--target", "host-tuple"]);
    }
    if let Some(binary) = binary {
        cargo.args(["--bin", binary]);
    } else {
        cargo.arg("--bins");
    }
    let output = cargo.stderr(Stdio::inherit()).output()?;
    if !output.status.success() {
        return Err(error(failure));
    }
    let mut binaries = Vec::new();
    for line in output
        .stdout
        .split(|&b| b == b'\n')
        .filter(|l| !l.is_empty())
    {
        let message: serde_json::Value = serde_json::from_slice(line)?;
        if message["reason"] == "compiler-artifact"
            && message["target"]["kind"][0] == "bin"
            && let Some(path) = message["executable"].as_str()
        {
            binaries.push(PathBuf::from(path));
        }
    }
    Ok(binaries)
}

pub fn compile(binary: Option<&str>, for_host: bool) -> Result<PathBuf> {
    let mut binaries = compile_binaries(
        binary,
        true,
        for_host,
        "Could not compile the application for static HTML",
    )?;
    if binaries.len() != 1 {
        return Err(error(
            "Static HTML requires an application binary. For multiple binaries set package.default-run.",
        ));
    }
    Ok(binaries.remove(0))
}

pub fn compile_dev(binary: Option<&str>) -> Result<PathBuf> {
    let mut binaries = compile_binaries(binary, false, false, "Could not compile the application")?;
    if binaries.len() != 1 {
        return Err(error(
            "Development requires an application binary. For multiple binaries set package.default-run.",
        ));
    }
    Ok(binaries.remove(0))
}

#[derive(Deserialize)]
struct Manifest {
    pages: BTreeMap<String, Document>,
}

#[derive(Deserialize)]
struct Document {
    digest: String,
    markdown: Option<String>,
}

fn valid_digest(digest: &str) -> bool {
    digest.len() == 64 && digest.bytes().all(|c| c.is_ascii_hexdigit())
}

pub fn generate(binary: Option<&str>, origin: &str, paths: &[String]) -> Result<String> {
    let exe = compile(binary, true)?;
    let dir = Path::new("dist/static");
    fs::create_dir_all(dir)?;
    let stage = tempfile::tempdir_in(dir)?;
    let mut child = Command::new(exe)
        .arg("--rustjx-build-html")
        .arg(stage.path())
        .arg(origin)
        .args(paths)
        .env("RUSTJX_ADDR", "127.0.0.1:0")
        .spawn()?;
    let started = Instant::now();
    loop {
        if let Some(status) = child.try_wait()? {
            if !status.success() {
                return Err(error(format!("Static HTML generation failed ({status})")));
            }
            break;
        }
        if stage.path().join("building").exists() {
            if !child.wait()?.success() {
                return Err(error("Static HTML generation failed"));
            }
            break;
        }
        if started.elapsed() > Duration::from_secs(60) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(error(
                "Application did not handle --rustjx-build-html. Use the built-in server, handle the build command in your custom host, or set static_html = false.",
            ));
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    let manifest = fs::read(stage.path().join("manifest.json"))?;
    let docs: Manifest = serde_json::from_slice(&manifest)?;
    eprintln!("Generated {} static HTML documents", docs.pages.len());
    if docs.pages.is_empty() {
        return Ok(String::new());
    }
    let mut names = BTreeSet::new();
    for doc in docs.pages.into_values() {
        if !valid_digest(&doc.digest) || !doc.markdown.as_deref().is_none_or(valid_digest) {
            return Err(error("Invalid document digest in prerender output"));
        }
        names.insert((doc.digest.clone(), format!("{}.html", doc.digest)));
        if let Some(md) = doc.markdown {
            names.insert((format!("{md}.md"), format!("{md}.md")));
        }
    }
    let mut files = String::new();
    for (key, name) in names {
        fs::rename(stage.path().join(&name), dir.join(&name))?;
        write!(
            files,
            "({key:?},include_bytes!(concat!(env!(\"CARGO_MANIFEST_DIR\"),\"/dist/static/{name}\"))),"
        )?;
    }
    let manifest = std::str::from_utf8(&manifest)?;
    Ok(format!(
        ".with_built_html({manifest:?}.as_bytes(), &[{files}])"
    ))
}
