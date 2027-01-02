mod build;
mod cloud;
mod config;
mod dev;
mod doctor;
mod packages;
mod prerender;
mod server_bundle;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
fn error(message: impl Into<String>) -> Box<dyn std::error::Error> {
    io::Error::other(message.into()).into()
}

use std::{
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::{Command, ExitCode},
};

use serde::Deserialize;

#[derive(Deserialize)]
struct Metadata {
    packages: Vec<Package>,
    resolve: Resolution,
}

#[derive(Deserialize)]
struct Package {
    id: String,
    name: String,
    manifest_path: PathBuf,
    metadata: serde_json::Value,
    default_run: Option<String>,
}

#[derive(Deserialize)]
struct Resolution {
    root: Option<String>,
    nodes: Vec<Node>,
}

#[derive(Deserialize)]
struct Node {
    id: String,
    dependencies: Vec<String>,
}

const BUILTIN_COMMANDS: &[&str] = &[
    "new",
    "build",
    "check",
    "doctor",
    "dev",
    "cloud",
    "server-bundle",
    "esbuild",
];

const HELP: &str = "Usage: cargo rustjx new [project-name]\n       cargo rustjx build\n       cargo rustjx check\n       cargo rustjx doctor\n       cargo rustjx dev\n       cargo rustjx cloud install\n       cargo rustjx server-bundle <input.ts> <output.js> [--runtime=auto|native|nodejs]\n       cargo rustjx esbuild [args...]\n\nCommands:\n  new [project-name]   Create a new RustJX application\n  build                Build the application's client assets\n  check                Type-check the application with its tsconfig.json, emitting no JavaScript\n  doctor               Check local application setup offline without making changes\n  dev                  Watch project files, rebuild, and reload the browser\n  cloud install        Install the optional RJX Cloud CLI\n  server-bundle        Bundle a trusted TypeScript handler for V8\n  esbuild [args...]    Run the esbuild bundled with RustJX, passing it the arguments\n\ncheck runs the application's own TypeScript compiler. If it is not installed,\nadd it as a dev dependency first, for example: npm install --save-dev typescript";

fn subcommand_help(command: &str) -> Option<&'static str> {
    Some(match command {
        "new" => "Usage: cargo rustjx new [project-name]\nCreate a new RustJX application.",
        "build" => "Usage: cargo rustjx build\nBuild the application's client assets.",
        "check" => {
            "Usage: cargo rustjx check\nType-check the application without emitting JavaScript."
        }
        "doctor" => {
            "Usage: cargo rustjx doctor\nCheck local application setup offline without making changes."
        }
        "dev" => {
            "Usage: cargo rustjx dev\nWatch project files, rebuild the application and reload the browser."
        }
        "cloud" | "cloud install" => {
            "Usage: cargo rustjx cloud install\nInstall the optional RJX Cloud CLI."
        }
        "server-bundle" => {
            "Usage: cargo rustjx server-bundle <input.ts> <output.js> [--runtime=auto|native|nodejs]\nBundle a trusted TypeScript handler for V8."
        }
        _ => return None,
    })
}

fn main() -> ExitCode {
    let mut args: Vec<_> = env::args().skip(1).collect();
    if args.first().is_some_and(|arg| arg == "rustjx") {
        args.remove(0);
    }
    let command_help = match args.as_slice() {
        [alias, command] if alias == "help" => subcommand_help(command),
        [alias, command, sub] if alias == "help" => subcommand_help(&format!("{command} {sub}")),
        [command, flag] if matches!(flag.as_str(), "-h" | "--help") => subcommand_help(command),
        [command, sub, flag] if matches!(flag.as_str(), "-h" | "--help") => {
            subcommand_help(&format!("{command} {sub}"))
        }
        _ => None,
    };
    if let Some(help) = command_help {
        println!("{help}");
        return ExitCode::SUCCESS;
    }

    let result = match args.as_slice() {
        [] => {
            println!("{HELP}");
            Ok(())
        }
        [flag] if matches!(flag.as_str(), "help" | "--help" | "-h") => {
            println!("{HELP}");
            Ok(())
        }
        [flag] if flag == "--version" || flag == "-V" => {
            println!("cargo-rustjx {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        [cmd] if cmd == "new" => prompt_name()
            .map_err(Into::into)
            .and_then(|name| create(&name)),
        [cmd, name] if cmd == "new" => create(name),
        [cmd] if cmd == "build" => build::assets(packages::Dependencies::Installed, true),
        [cmd] if cmd == "check" => check(),
        [cmd] if cmd == "doctor" => doctor::run(),
        [cmd, args @ ..] if cmd == "esbuild" => packages::esbuild()
            .and_then(|bin| run(Command::new(bin).args(args)).map_err(Into::into)),
        [cmd, input, output] if cmd == "server-bundle" => {
            server_bundle::build(input, output, "auto")
        }
        [cmd, input, output, mode] if cmd == "server-bundle" && mode.starts_with("--runtime=") => {
            server_bundle::build(input, output, &mode[10..])
        }
        [cmd] if cmd == "dev" => dev(),
        [cmd, sub] if cmd == "cloud" && sub == "install" => cloud::install(),
        _ => {
            let mut message = format!("unrecognized arguments\n{HELP}");
            if let Some(command) = args.first().and_then(|arg| suggest_command(arg)) {
                message.push_str(&format!("\nDid you mean '{command}'?"));
            }
            Err(error(message))
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("cargo-rustjx: {error}");
            ExitCode::FAILURE
        }
    }
}

fn suggest_command(input: &str) -> Option<&'static str> {
    if input.is_empty() || input.starts_with('-') || BUILTIN_COMMANDS.contains(&input) {
        return None;
    }
    let mut matches = BUILTIN_COMMANDS
        .iter()
        .copied()
        .filter(|command| is_single_typo(input, command));
    let closest = matches.next()?;
    matches.next().is_none().then_some(closest)
}

fn is_single_typo(input: &str, command: &str) -> bool {
    let (mut input, mut command) = (input.chars(), command.chars());
    loop {
        match (input.next(), command.next()) {
            (Some(a), Some(b)) if a == b => {}
            (Some(a), Some(b)) => {
                // At the first mismatch, try substitution, insertion, deletion or a swap.
                let (input_tail, command_tail) = (input.as_str(), command.as_str());
                let input_after_b = input_tail.strip_prefix(b);
                let command_after_a = command_tail.strip_prefix(a);
                return input_tail == command_tail
                    || input_after_b == Some(command_tail)
                    || command_after_a == Some(input_tail)
                    || matches!((input_after_b, command_after_a), (Some(left), Some(right)) if left == right);
            }
            (Some(_), None) => return input.as_str().is_empty(),
            (None, Some(_)) => return command.as_str().is_empty(),
            (None, None) => return false,
        }
    }
}

fn prompt_name() -> io::Result<String> {
    print!("What is your project named? (my-app) ");
    io::stdout().flush()?;
    let mut name = String::new();
    if io::stdin().read_line(&mut name)? == 0 {
        return Err(io::Error::other(
            "Pass a project name or enter one at the prompt.",
        ));
    }
    let name = name.trim();
    Ok(if name.is_empty() { "my-app" } else { name }.to_owned())
}

fn find_on_path(program: &str) -> Option<PathBuf> {
    let binary = format!("{program}{}", env::consts::EXE_SUFFIX);
    let paths = env::var_os("PATH")?;
    env::split_paths(&paths).find_map(|dir| {
        let candidate = dir.join(&binary);
        let meta = candidate.metadata().ok()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if meta.permissions().mode() & 0o111 == 0 {
                return None;
            }
        }
        meta.is_file().then_some(candidate)
    })
}

fn run(command: &mut Command) -> io::Result<()> {
    let program = command.get_program().to_string_lossy().into_owned();
    let status = command
        .status()
        .map_err(|error| io::Error::other(format!("could not start {program}: {error}")))?;
    if !status.success() {
        return Err(io::Error::other(format!("{program} exited with {status}")));
    }
    Ok(())
}

fn create(name: &str) -> Result<()> {
    let target = Path::new(name);
    // Cargo validates package names and refuses an existing destination.
    run(Command::new("cargo").args(["new", "--bin", "--vcs", "none", "--", name]))?;
    let mut manifest = fs::OpenOptions::new()
        .append(true)
        .open(target.join("Cargo.toml"))?;
    writeln!(manifest, "\n[dependencies.rustjx]\nversion = \"0.3.3\"")?;
    fs::create_dir(target.join("app"))?;
    for (path, contents) in [
        ("src/main.rs", include_str!("../template/main.rs")),
        ("app/page.tsx", include_str!("../template/page.tsx")),
        ("app/style.css", include_str!("../template/style.css")),
        ("package.json", include_str!("../template/package.json")),
        ("tsconfig.json", include_str!("../template/tsconfig.json")),
        ("README.md", include_str!("../template/README.md")),
        (".gitignore", "/node_modules/\n/target/\n/dist/\n"),
    ] {
        fs::write(target.join(path), contents)?;
    }
    env::set_current_dir(target)?;
    if let Err(cause) = build::assets(packages::Dependencies::Installed, true)
        .and_then(|()| run(Command::new("cargo").arg("build")).map_err(Into::into))
    {
        return Err(error(format!(
            "Project created at {}. Fix the setup error and rerun `cargo rustjx dev` there: {cause}",
            target.display()
        )));
    }
    println!(
        "\nCreated {}. Run:\n\n  cd {:?}\n  cargo run\n\nAfter editing app/page.tsx, use cargo rustjx dev to rebuild and serve.",
        target.display(),
        target
    );
    Ok(())
}

// Use the browser navigation runtime from the exact dependency Cargo
// resolved for this app, including a workspace or locally patched engine.
fn project() -> io::Result<(PathBuf, bool, Option<String>)> {
    let output = Command::new("cargo")
        .args([
            "metadata",
            "--format-version",
            "1",
            "--manifest-path",
            "Cargo.toml",
        ])
        .output()?;
    if !output.status.success() {
        io::stderr().write_all(&output.stderr)?;
        return Err(io::Error::other(
            "could not resolve application dependencies",
        ));
    }
    let metadata: Metadata = serde_json::from_slice(&output.stdout)?;
    let root = metadata
        .resolve
        .nodes
        .iter()
        .find(|node| Some(&node.id) == metadata.resolve.root.as_ref())
        .ok_or_else(|| io::Error::other("Run this command from an application package."))?;
    let binary = metadata
        .packages
        .iter()
        .find(|p| p.id == root.id)
        .and_then(|p| p.default_run.clone());
    metadata
        .packages
        .iter()
        .find(|pkg| pkg.name == "rustjx" && root.dependencies.contains(&pkg.id))
        .and_then(|pkg| {
            Some((
                pkg.manifest_path.parent()?.join("react/navigation.ts"),
                pkg.metadata
                    .pointer("/rustjx/static_html_protocol")
                    .and_then(|n| n.as_u64())
                    == Some(1),
                binary,
            ))
        })
        .ok_or_else(|| io::Error::other("This application must depend on rustjx."))
}

// Type-check with the application's own TypeScript compiler, so the version
// and the tsconfig.json file selection and options stay the application's.
// --noEmit keeps the check from writing JavaScript even when tsconfig.json
// does not set it, and --pretty false keeps diagnostics in the stable
// file(line,column) form CI logs can parse.
fn check() -> Result<()> {
    if !Path::new("tsconfig.json").is_file() {
        return Err(error(
            "No tsconfig.json in this directory. Run cargo rustjx check from the application root.",
        ));
    }
    let mut tsc = typescript_command().ok_or_else(|| {
        error(
            "TypeScript is not installed in this application. Add it as a dev dependency, \
             for example: npm install --save-dev typescript",
        )
    })?;
    run(tsc.args(["--noEmit", "--pretty", "false", "-p", "tsconfig.json"]))?;
    Ok(())
}

fn typescript_command() -> Option<Command> {
    let bin = Path::new("node_modules/.bin").join(if cfg!(windows) { "tsc.cmd" } else { "tsc" });
    if bin.is_file() {
        return Some(Command::new(bin));
    }
    let script = Path::new("node_modules/typescript/bin/tsc");
    if script.is_file() {
        let mut node = Command::new("node");
        node.arg(script);
        return Some(node);
    }
    None
}

fn dev() -> Result<()> {
    dev::run()
}
