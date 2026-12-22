use std::process::{Command, Stdio};

#[test]
fn new_with_closed_stdin_requires_a_project_name() {
    let dir = tempfile::tempdir().unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_cargo-rustjx"))
        .current_dir(dir.path())
        .args(["rustjx", "new"])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.contains("Pass a project name or enter one at the prompt."),
        "{stderr}"
    );
    assert!(dir.path().read_dir().unwrap().next().is_none());
}

#[test]
fn invalid_arguments_explain_the_failure_and_show_usage() {
    let cli = env!("CARGO_BIN_EXE_cargo-rustjx");
    for args in [&["rustjx", "buidl"][..], &["build", "--unexpected"]] {
        let output = Command::new(cli).args(args).output().unwrap();
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(
            stderr.starts_with("cargo-rustjx: unrecognized arguments\nUsage: cargo rustjx"),
            "unexpected error: {stderr}"
        );
    }
}

#[test]
fn clear_command_typos_suggest_a_builtin_without_executing_it() {
    let cli = env!("CARGO_BIN_EXE_cargo-rustjx");
    let dir = tempfile::tempdir().unwrap();
    for (args, suggested) in [
        (&["rustjx", "buid"][..], "build"),
        (&["buidl"][..], "build"),
        (&["buxld"][..], "build"),
        (&["buiild"][..], "build"),
        (&["nwe", "my-app"][..], "new"),
    ] {
        let output = Command::new(cli)
            .current_dir(dir.path())
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1), "{args:?}");
        assert!(output.stdout.is_empty(), "{args:?}");
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(
            stderr.starts_with("cargo-rustjx: unrecognized arguments\nUsage: cargo rustjx")
                && stderr.ends_with(&format!("\nDid you mean '{suggested}'?\n")),
            "{args:?}: {stderr}"
        );
    }
    assert!(dir.path().read_dir().unwrap().next().is_none());
}

#[test]
fn ambiguous_or_unrelated_commands_flags_and_invalid_arguments_have_no_hint() {
    let cli = env!("CARGO_BIN_EXE_cargo-rustjx");
    for args in [
        &["dew"][..], // Equally close to "dev" and "new".
        &["deploy"][..],
        &["bld"][..],
        &["-dev"][..],
        &["build", "--unexpected"][..],
        &["server-bundle", "entry.ts"][..],
    ] {
        let output = Command::new(cli).args(args).output().unwrap();
        assert_eq!(output.status.code(), Some(1), "{args:?}");
        assert!(output.stdout.is_empty(), "{args:?}");
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(
            stderr.starts_with("cargo-rustjx: unrecognized arguments\nUsage: cargo rustjx")
                && !stderr.contains("Did you mean"),
            "{args:?}: {stderr}"
        );
    }
}

#[test]
fn help_prints_usage_and_succeeds() {
    let output = Command::new(env!("CARGO_BIN_EXE_cargo-rustjx"))
        .args(["rustjx", "--help"])
        .output()
        .unwrap();
    assert!(output.status.success());
    assert!(output.stderr.is_empty());
    assert!(output.stdout.starts_with(b"Usage: cargo rustjx"));
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("check"), "unexpected help: {stdout}");
    assert!(
        stdout.contains("cargo rustjx doctor"),
        "unexpected help: {stdout}"
    );
    assert!(
        stdout.contains("npm install --save-dev typescript"),
        "unexpected help: {stdout}"
    );
}

#[test]
fn subcommand_help_prints_usage_without_running_the_command() {
    let cli = env!("CARGO_BIN_EXE_cargo-rustjx");
    let dir = tempfile::tempdir().unwrap();
    for command in ["new", "build", "check", "doctor", "dev", "server-bundle"] {
        for flag in ["-h", "--help"] {
            for cargo_prefix in [true, false] {
                let mut invocation = Command::new(cli);
                invocation.current_dir(dir.path());
                if cargo_prefix {
                    invocation.arg("rustjx");
                }
                let output = invocation.args([command, flag]).output().unwrap();
                assert!(
                    output.status.success(),
                    "{command} {flag}: {}",
                    String::from_utf8_lossy(&output.stderr)
                );
                assert!(output.stderr.is_empty(), "{command} {flag}");
                let stdout = String::from_utf8(output.stdout).unwrap();
                assert!(stdout.starts_with(&format!("Usage: cargo rustjx {command}")));
                assert!(stdout.lines().nth(1).is_some_and(|line| !line.is_empty()));
                if command == "server-bundle" {
                    assert!(stdout.contains("[--runtime=auto|native|nodejs]"));
                }
                assert!(dir.path().read_dir().unwrap().next().is_none());
            }
        }
    }
}

#[test]
fn help_alias_matches_existing_help_without_running_commands() {
    let cli = env!("CARGO_BIN_EXE_cargo-rustjx");
    let dir = tempfile::tempdir().unwrap();
    for (args, equivalent) in [
        (&["help", "build"][..], &["build", "--help"][..]),
        (
            &["rustjx", "help", "build"][..],
            &["rustjx", "build", "--help"][..],
        ),
        (&["help"][..], &["--help"][..]),
        (&["rustjx", "help"][..], &["rustjx", "--help"][..]),
    ] {
        let output = Command::new(cli)
            .current_dir(dir.path())
            .args(args)
            .output()
            .unwrap();
        let expected = Command::new(cli)
            .current_dir(dir.path())
            .args(equivalent)
            .output()
            .unwrap();
        assert!(expected.status.success());
        assert!(output.status.success(), "{args:?}");
        assert!(output.stderr.is_empty(), "{args:?}");
        assert_eq!(output.stdout, expected.stdout, "{args:?}");
    }
    for args in [
        &["help", "missing"][..],
        &["help", "build", "extra"][..],
        &["rustjx", "help", "esbuild"][..],
    ] {
        let output = Command::new(cli)
            .current_dir(dir.path())
            .args(args)
            .output()
            .unwrap();
        assert!(!output.status.success(), "{args:?}");
        assert!(output.stdout.is_empty(), "{args:?}");
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(stderr.contains("unrecognized arguments"), "{stderr}");
    }
    assert!(dir.path().read_dir().unwrap().next().is_none());
}

#[test]
fn bundle_typescript_server_entry() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("entry.ts"),
        "export default (req:Request) => new Response(req.url);",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_cargo-rustjx"))
        .current_dir(dir.path())
        .args(["rustjx", "server-bundle", "entry.ts", "server.js"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let js = std::fs::read_to_string(dir.path().join("server.js")).unwrap();
    assert!(js.contains("var RustJXHandler"));
    assert!(!js.contains(":Request"));
}

#[test]
fn server_bundle_missing_entry_names_input() {
    let dir = tempfile::tempdir().unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_cargo-rustjx"))
        .current_dir(dir.path())
        .args([
            "rustjx",
            "server-bundle",
            "handlers/missing-handler.ts",
            "server.js",
        ])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.contains("handlers/missing-handler.ts"),
        "unexpected error: {stderr}"
    );
    assert!(!dir.path().join("server.js").exists());
}

#[test]
fn server_bundle_directory_entry_names_input_and_requires_file() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("handlers")).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_cargo-rustjx"))
        .current_dir(dir.path())
        .args(["rustjx", "server-bundle", "handlers", "server.js"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("handlers"), "unexpected error: {stderr}");
    assert!(stderr.contains("file"), "unexpected error: {stderr}");
    assert!(!dir.path().join("server.js").exists());
}

#[test]
fn server_bundle_errors_name_the_rejected_output_path() {
    let dir = tempfile::tempdir().unwrap();
    let entry = "export const GET = () => new Response('hello');";
    std::fs::write(dir.path().join("entry.js"), entry).unwrap();

    for (path, explanation) in [
        ("build/bundle.txt", "output must end in .js"),
        ("./entry.js", "output must be separate from the entry file"),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_cargo-rustjx"))
            .current_dir(dir.path())
            .args(["server-bundle", "entry.js", path])
            .output()
            .unwrap();
        assert!(!output.status.success());
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(
            stderr.contains(path) && stderr.contains(explanation),
            "{stderr}"
        );
        assert!(!dir.path().join("build").exists());
        assert_eq!(
            std::fs::read_to_string(dir.path().join("entry.js")).unwrap(),
            entry
        );
    }
}

#[test]
fn server_bundle_invalid_runtime_names_the_rejected_value() {
    let dir = tempfile::tempdir().unwrap();
    for (entry, mode, rejected) in [
        (
            "export const GET = () => new Response();",
            "--runtime=nod",
            "\"nod\"",
        ),
        (
            "export const GET = () => new Response();",
            "--runtime=",
            "\"\"",
        ),
        ("export const runtime = 'nod';", "--runtime=auto", "\"nod\""),
    ] {
        std::fs::write(dir.path().join("entry.ts"), entry).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_cargo-rustjx"))
            .current_dir(dir.path())
            .args(["server-bundle", "entry.ts", "server.js", mode])
            .output()
            .unwrap();
        assert!(!output.status.success());
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(
            stderr.contains(rejected) && stderr.contains("auto, native or nodejs"),
            "{stderr}"
        );
        assert!(!dir.path().join("server.js").exists());
    }
}

#[test]
fn runtime_selection_is_per_entry() {
    let dir = tempfile::tempdir().unwrap();
    let bundle = |source: &str, mode: &str| {
        std::fs::write(dir.path().join("entry.ts"), source).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_cargo-rustjx"))
            .current_dir(dir.path())
            .args(["server-bundle", "entry.ts", "server.js", mode])
            .output()
            .unwrap();
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).into_owned());
        }
        let js = std::fs::read_to_string(dir.path().join("server.js")).unwrap();
        Ok(js.starts_with("// rustjx:runtime=nodejs\n"))
    };
    let native = r#"// export const runtime = "nodejs";
        import type { Stats } from "node:fs";
        export default () => new Response("node:fs");"#;
    assert!(!bundle(native, "--runtime=auto").unwrap());
    assert!(bundle(native, "--runtime=nodejs").unwrap());
    std::fs::write(dir.path().join("util.ts"), "export {basename} from 'path';").unwrap();
    let nested = "import {basename} from './util'; export function GET(){return new Response(basename('/a'))}";
    assert!(bundle(nested, "--runtime=auto").unwrap());
    assert!(
        bundle(nested, "--runtime=native")
            .unwrap_err()
            .contains("Node built-in")
    );
    for builtin in [
        "inspector",
        "inspector/promises",
        "_stream_readable",
        "fs/promises",
    ] {
        let source = format!("import * as api from '{builtin}'; export const GET = () => api;");
        assert!(bundle(&source, "--runtime=auto").unwrap(), "{builtin}");
        assert!(
            bundle(&source, "--runtime=native")
                .unwrap_err()
                .contains("Node built-in")
        );
    }
    let package = dir.path().join("node_modules/process");
    std::fs::create_dir_all(&package).unwrap();
    for (specifier, file) in [("process", "index.js"), ("process/browser", "browser.js")] {
        std::fs::write(package.join(file), "export default 'bundled-polyfill'").unwrap();
        let source = format!("import p from '{specifier}'; export const GET = () => p;");
        for mode in ["--runtime=auto", "--runtime=native"] {
            assert!(!bundle(&source, mode).unwrap());
            let js = std::fs::read_to_string(dir.path().join("server.js")).unwrap();
            assert!(js.contains("bundled-polyfill"));
        }
    }
    for name in [
        "process/missing",
        "process.js",
        "fs/promises.js",
        "path/path.js",
    ] {
        assert!(
            bundle(&format!("import '{name}'"), "--runtime=auto").is_err(),
            "{name}"
        );
    }
    assert!(bundle("import 'node:process'", "--runtime=auto").unwrap());
    let explicit = "export const runtime='nodejs'; export default () => new Response('ok');";
    assert!(bundle(explicit, "--runtime=auto").unwrap());
    assert!(bundle(explicit, "--runtime=native").is_err());
    assert!(bundle("export const runtime='unsupported'", "--runtime=auto").is_err());
    assert!(
        bundle(
            "import fs from 'node:fs'; export const GET=()=>fs.readFileSync('a')",
            "--runtime=auto"
        )
        .unwrap()
    );
    assert!(bundle("import 'nonexistent-test-only-module'", "--runtime=auto").is_err());
}

#[test]
fn server_bundle_errors_name_the_input_path() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("handler-dir")).unwrap();
    for (input, expected) in [
        ("missing-handler.ts", "missing-handler.ts:"),
        ("handler-dir", "handler-dir: expected a file"),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_cargo-rustjx"))
            .current_dir(dir.path())
            .args(["server-bundle", input, "server.js"])
            .output()
            .unwrap();
        assert!(!output.status.success(), "{input}");
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(stderr.contains(expected), "unexpected error: {stderr}");
        assert!(
            !dir.path().join("server.js").exists(),
            "output created for {input}"
        );
    }
}
