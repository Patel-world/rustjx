use std::{
    collections::BTreeMap,
    env, fs,
    io::{self, Read},
    path::{Path, PathBuf},
};

use base64::{Engine, engine::general_purpose::STANDARD};
use flate2::read::GzDecoder;
use serde::Deserialize;
use sha2::{Digest, Sha512};

use crate::{Result, error};

#[derive(Deserialize)]
struct Package {
    version: String,
    sha512: String,
}

type Packages = BTreeMap<String, Package>;
const STARTER: &[&str] = &["react", "react-dom", "scheduler", "@types/react", "csstype"];

fn is_installed(package: &Package, name: &str, dir: &Path) -> Result<bool> {
    if !dir.exists() {
        return Ok(false);
    }
    let version = installed_version(dir)?;
    if version != package.version {
        return Err(error(format!(
            "Expected {name}@{}, found {version}. Install your project's dependencies with its package manager.",
            package.version
        )));
    }
    Ok(true)
}

fn install(package: &Package, name: &str, destination: &Path) -> Result<()> {
    if is_installed(package, name, destination)? {
        return Ok(());
    }

    let parent = destination.parent().unwrap();
    fs::create_dir_all(parent)?;
    let staging = tempfile::tempdir_in(parent)?;
    let basename = name.rsplit('/').next().unwrap();
    let url = format!(
        "https://registry.npmjs.org/{name}/-/{basename}-{}.tgz",
        package.version
    );
    eprintln!("Downloading {name}@{}", package.version);
    let response = ureq::get(&url).call()?;
    let mut bytes = Vec::new();
    response
        .into_body()
        .into_reader()
        .take(64 * 1024 * 1024)
        .read_to_end(&mut bytes)?;
    if STANDARD.encode(Sha512::digest(&bytes)) != package.sha512 {
        return Err(error(format!(
            "Integrity check failed for {name}@{}",
            package.version
        )));
    }
    tar::Archive::new(GzDecoder::new(bytes.as_slice())).unpack(staging.path())?;
    // npm tarballs contain one package directory. DefinitelyTyped uses the package name.
    let mut entries = fs::read_dir(staging.path())?;
    let source = entries
        .next()
        .transpose()?
        .ok_or_else(|| error("Empty package archive"))?
        .path();
    if entries.next().is_some() || installed_version(&source)? != package.version {
        return Err(error(format!("Unexpected archive contents for {name}")));
    }
    match fs::rename(&source, destination) {
        Ok(()) => Ok(()),
        Err(_) if destination.is_dir() && installed_version(destination)? == package.version => {
            Ok(())
        }
        Err(err) => Err(err.into()),
    }
}

pub fn installed_version(dir: &Path) -> Result<String> {
    #[derive(Deserialize)]
    struct Manifest {
        version: String,
    }
    let file = fs::File::open(dir.join("package.json"))
        .map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", dir.display())))?;
    Ok(serde_json::from_reader::<_, Manifest>(file)?.version)
}

fn platform() -> Result<String> {
    let os = match env::consts::OS {
        "macos" => "darwin",
        "windows" => "win32",
        "solaris" | "illumos" => "sunos",
        other => other,
    };
    let arch = match env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        "x86" => "ia32",
        "powerpc64" => "ppc64",
        "loongarch64" => "loong64",
        "mips64" => "mips64el",
        other => other,
    };
    let big_endian = os == "aix" || arch == "s390x";
    if big_endian != cfg!(target_endian = "big") || cfg!(target_env = "ohos") {
        return Err(error(format!(
            "No native esbuild binary for this {os}/{arch} target"
        )));
    }
    Ok(format!("@esbuild/{os}-{arch}"))
}

pub enum Dependencies {
    Installed,
    Install,
}

fn package_manager(manifest: &serde_json::Value) -> Result<&'static str> {
    let declared = manifest["packageManager"]
        .as_str()
        .map(|value| value.split('@').next().unwrap());
    for (name, locks) in [
        ("npm", &["package-lock.json", "npm-shrinkwrap.json"][..]),
        ("pnpm", &["pnpm-lock.yaml"][..]),
        ("yarn", &["yarn.lock"][..]),
        ("bun", &["bun.lock", "bun.lockb"][..]),
    ] {
        if declared == Some(name)
            || (declared.is_none() && locks.iter().any(|lock| Path::new(lock).is_file()))
        {
            return Ok(name);
        }
    }
    match declared {
        Some(name) => Err(error(format!(
            "Unsupported package manager {name}. Install dependencies and run cargo rustjx build."
        ))),
        None => Ok("npm"),
    }
}

const ESBUILD_BINARY: &str = if cfg!(windows) {
    "esbuild.exe"
} else {
    "bin/esbuild"
};

fn esbuild_cache() -> Result<(String, Package, PathBuf)> {
    let mut packages: Packages = serde_json::from_str(include_str!("packages.json"))?;
    let platform = platform()?;
    let tool = packages
        .remove(&platform)
        .ok_or_else(|| error(format!("No pinned esbuild binary for {platform}")))?;
    let cache = env::var_os("CARGO_HOME")
        .map(PathBuf::from)
        .or_else(|| env::home_dir().map(|dir| dir.join(".cargo")))
        .ok_or_else(|| error("Set CARGO_HOME to locate the RustJX tool cache"))?
        .join("rustjx")
        .join(format!("esbuild-{}", tool.version))
        .join(&platform);
    Ok((platform, tool, cache))
}

pub fn esbuild_cached() -> Result<bool> {
    let (platform, tool, cache) = esbuild_cache().map_err(|cause| {
        error(format!(
            "{cause}. Check the target platform and CARGO_HOME for the esbuild cache."
        ))
    })?;
    // Installer errors reveal the cache path and suggest a repair that does not apply here.
    let broken = |problem: &str| {
        error(format!(
            "Cached esbuild {problem}. Delete rustjx/esbuild-{}/{platform} under CARGO_HOME (default ~/.cargo), then run cargo rustjx build to download it again.",
            tool.version
        ))
    };
    let cached = is_installed(&tool, &platform, &cache)
        .map_err(|_| broken("has invalid package metadata"))?;
    if !cached {
        return Ok(false);
    }
    let binary = cache.join(ESBUILD_BINARY);
    if !binary.is_file() {
        return Err(broken("has no executable"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if binary.metadata()?.permissions().mode() & 0o111 == 0 {
            return Err(error(
                "Cached esbuild has no execute permission. Restore execute permissions on the cached binary.",
            ));
        }
    }
    Ok(true)
}

pub fn esbuild() -> Result<PathBuf> {
    let (platform, tool, cache) = esbuild_cache()?;
    install(&tool, &platform, &cache)?;
    Ok(cache.join(ESBUILD_BINARY))
}

// Opt-in bootstrap for a flat npm v3 lock of public, script-free frontend packages.
// npm remains responsible for resolving versions and updating the lock.
fn install_locked(manifest: &serde_json::Value) -> Result<()> {
    let lock: serde_json::Value = serde_json::from_reader(fs::File::open("package-lock.json")?)?;
    let entries = lock["packages"]
        .as_object()
        .ok_or_else(|| error("Expected npm lockfile packages"))?;
    if lock["lockfileVersion"] != 3
        || entries.get("").map(|root| &root["dependencies"]) != Some(&manifest["dependencies"])
    {
        return Err(error("Expected an up-to-date npm v3 lockfile"));
    }
    for (path, entry) in entries {
        if path.is_empty() || entry["dev"] == true || entry["extraneous"] == true {
            continue;
        }
        let name = path
            .strip_prefix("node_modules/")
            .ok_or_else(|| error(format!("Unsupported lockfile entry {path}")))?;
        let parts: Vec<_> = name.split('/').collect();
        let valid_part = |s: &str| {
            !s.is_empty()
                && !s.starts_with('.')
                && s.bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
        };
        let valid = match parts.as_slice() {
            [base] => valid_part(base),
            [scope, base] => scope.strip_prefix('@').is_some_and(valid_part) && valid_part(base),
            _ => false,
        };
        if !valid
            || entry["hasInstallScript"] == true
            || ["link", "os", "cpu", "libc", "inBundle"]
                .iter()
                .any(|key| !entry[*key].is_null())
        {
            return Err(error(format!(
                "Native installation needs flat registry packages without install scripts or platform restrictions: {path}"
            )));
        }
        let version = entry["version"]
            .as_str()
            .ok_or_else(|| error(format!("Missing version for {name}")))?;
        let basename = parts.last().unwrap();
        let expected = format!("https://registry.npmjs.org/{name}/-/{basename}-{version}.tgz");
        if entry["resolved"].as_str() != Some(&expected) {
            return Err(error(format!(
                "Expected a public registry tarball for {name}"
            )));
        }
        let digest = entry["integrity"]
            .as_str()
            .and_then(|s| s.strip_prefix("sha512-"))
            .ok_or_else(|| error(format!("Missing SHA-512 digest for {name}")))?;
        install(
            &Package {
                version: version.into(),
                sha512: digest.into(),
            },
            name,
            Path::new(path),
        )?;
    }
    Ok(())
}

pub fn prepare(dependencies: Dependencies) -> Result<PathBuf> {
    let binary = esbuild()?;
    let manifest: serde_json::Value = serde_json::from_reader(fs::File::open("package.json")?)?;
    let starter: serde_json::Value =
        serde_json::from_str(include_str!("../template/package.json"))?;
    let managed = [
        "dependencies",
        "devDependencies",
        "optionalDependencies",
        "peerDependencies",
    ]
    .iter()
    .all(|key| manifest[*key] == starter[*key]);
    if manifest["rustjx"]["installFromLockfile"] == true {
        install_locked(&manifest)?;
    } else if managed {
        let packages: Packages = serde_json::from_str(include_str!("packages.json"))?;
        for name in STARTER {
            install(
                &packages[*name],
                name,
                &Path::new("node_modules").join(name),
            )?;
        }
    } else if matches!(dependencies, Dependencies::Install) {
        let manager = package_manager(&manifest)?;
        let program = if cfg!(windows) && manager != "bun" {
            format!("{manager}.cmd")
        } else {
            manager.to_owned()
        };
        crate::run(std::process::Command::new(program).arg("install"))?;
    } else if !Path::new("node_modules/react-dom/package.json").is_file() {
        return Err(error(
            "Install this application's custom dependencies with its package manager, then rerun cargo rustjx build.",
        ));
    }
    Ok(binary)
}
