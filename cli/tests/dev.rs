#![cfg(unix)]

use std::{
    fs,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    os::unix::{fs::PermissionsExt, process::CommandExt},
    path::Path,
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

fn executable(path: &Path, script: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, script).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

fn fetch(port: u16, path: &str) -> Option<(u16, String)> {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).ok()?;
    stream
        .set_read_timeout(Some(Duration::from_millis(300)))
        .ok()?;
    stream
        .write_all(
            format!("GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
                .as_bytes(),
        )
        .ok()?;
    let mut response = String::new();
    let _ = stream.read_to_string(&mut response);
    let (headers, body) = response.split_once("\r\n\r\n")?;
    let status = headers
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse().ok())?;
    Some((status, body.to_owned()))
}

fn wait_for(port: u16, path: &str, needle: &str) -> String {
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut last = None;
    while Instant::now() < deadline {
        last = fetch(port, path);
        if last
            .as_ref()
            .is_some_and(|(status, body)| *status == 200 && body.contains(needle))
        {
            return last.unwrap().1;
        }
        thread::sleep(Duration::from_millis(50));
    }
    panic!("timed out waiting for {path} to contain {needle:?}: {last:?}");
}

fn generation(port: u16) -> String {
    fetch(port, "/_rustjx/dev")
        .filter(|(status, _)| *status == 200)
        .map(|(_, body)| body)
        .unwrap_or_default()
}

fn wait_generation(port: u16, previous: &str) -> String {
    let deadline = Instant::now() + Duration::from_secs(20);
    while Instant::now() < deadline {
        let next = generation(port);
        if !next.is_empty() && next != previous {
            return next;
        }
        thread::sleep(Duration::from_millis(50));
    }
    panic!("timed out waiting for a new generation after {previous:?}");
}

fn wait_port(dir: &Path) -> u16 {
    let file = dir.join("dev.port");
    let deadline = Instant::now() + Duration::from_secs(20);
    while Instant::now() < deadline {
        if let Some(port) = fs::read_to_string(&file)
            .ok()
            .and_then(|text| text.trim().parse().ok())
        {
            return port;
        }
        thread::sleep(Duration::from_millis(25));
    }
    panic!("timed out waiting for the fake server port");
}

fn wait_log(log: &Path, needle: &str) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while Instant::now() < deadline {
        if fs::read_to_string(log).is_ok_and(|text| text.contains(needle)) {
            return;
        }
        thread::sleep(Duration::from_millis(50));
    }
    let text = fs::read_to_string(log).unwrap_or_default();
    panic!("timed out waiting for {needle:?} in dev log:\n{text}");
}

struct Dev(Child);

impl Dev {
    fn stop(&mut self) {
        let pid = self.0.id().to_string();
        // Signal only the watcher PID. Its handler must stop the server tree.
        let _ = Command::new("kill")
            .args(["-TERM", "--", &pid])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if self.0.try_wait().unwrap().is_some() {
                return;
            }
            thread::sleep(Duration::from_millis(25));
        }
        let _ = Command::new("kill")
            .args(["-KILL", "--", &pid])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        let _ = self.0.wait();
    }
}

impl Drop for Dev {
    fn drop(&mut self) {
        self.stop();
    }
}

fn fixture() -> tempfile::TempDir {
    fixture_with_package(include_str!("../template/package.json"))
}

fn fixture_with_package(package_json: &str) -> tempfile::TempDir {
    let app = tempfile::tempdir().unwrap();
    let dir = app.path();
    for path in ["app", "src", "node_modules"] {
        fs::create_dir_all(dir.join(path)).unwrap();
    }
    fs::write(
        dir.join("Cargo.toml"),
        "[package]\nname = 'dev-fixture'\nversion = '0.1.0'\nedition = '2024'\n",
    )
    .unwrap();
    fs::write(dir.join("package.json"), package_json).unwrap();
    fs::write(
        dir.join("app/page.tsx"),
        "export default function Home() { return <main>Hello one</main>; }\n",
    )
    .unwrap();
    fs::write(dir.join("app/page.rs"), "pub fn load() { LOADER_ONE }\n").unwrap();
    fs::write(dir.join("app/style.css"), "body { color: black; }\n").unwrap();
    fs::write(
        dir.join("src/main.rs"),
        "fn main() { let marker = \"INITIAL\"; let _ = marker; }\n",
    )
    .unwrap();

    let packages: serde_json::Value =
        serde_json::from_str(include_str!("../src/packages.json")).unwrap();
    for name in ["react", "react-dom", "scheduler", "@types/react", "csstype"] {
        let package = &packages[name];
        let path = dir.join("node_modules").join(name);
        fs::create_dir_all(&path).unwrap();
        fs::write(
            path.join("package.json"),
            format!("{{\"name\":{name:?},\"version\":{}}}", package["version"]),
        )
        .unwrap();
    }

    let cache = dir.to_path_buf().with_extension("cache").join("rustjx");
    for (name, package) in packages.as_object().unwrap() {
        if !name.starts_with("@esbuild/") {
            continue;
        }
        let version = package["version"].as_str().unwrap();
        let path = cache.join(format!("esbuild-{version}")).join(name);
        fs::create_dir_all(&path).unwrap();
        fs::write(path.join("package.json"), package.to_string()).unwrap();
        let binary = if name.starts_with("@esbuild/win32-") {
            "esbuild.exe"
        } else {
            "bin/esbuild"
        };
        executable(
            &path.join(binary),
            "#!/bin/sh\ncat >/dev/null\nprintf 'globalThis.rustjxRender=()=>{}\\n'\n",
        );
    }

    let bin = dir.join("bin");
    executable(
        &bin.join("cargo"),
        r#"#!/bin/sh
set -eu
if [ "$1" = "metadata" ]; then
  if grep -q BROKEN_MANIFEST Cargo.toml; then
    echo "error: simulated manifest failure" >&2
    exit 1
  fi
  printf '{"packages":[{"id":"root","name":"dev-fixture","manifest_path":"%s/Cargo.toml","metadata":{},"default_run":null},{"id":"engine","name":"rustjx","manifest_path":"%s/engine/Cargo.toml","metadata":{"rustjx":{"static_html_protocol":1}}}],"resolve":{"root":"root","nodes":[{"id":"root","dependencies":["engine"]}]},"target_directory":"%s"}' "$PWD" "$PWD" "$PWD/${CARGO_TARGET_DIR:-target}"
  exit 0
fi
if [ "$1" = "build" ]; then
  if grep -q COMPILE_ERROR src/main.rs; then
    echo "error[E0425]: simulated compile failure" >&2
    exit 1
  fi
  mkdir -p "${CARGO_TARGET_DIR:-target}"
  echo built >> "${CARGO_TARGET_DIR:-target}/artifact"
  printf '{"reason":"compiler-artifact","target":{"kind":["bin"]},"executable":"%s/fake-server"}\n' "$PWD"
  exit 0
fi
if [ "$1" = "run" ]; then
  shift
  : > "$FAKE_RUN_MARKER"
  exec "$PWD/fake-server"
fi
exit 2
"#,
    );
    executable(
        &dir.join("fake-server"),
        r#"#!/bin/sh
exec python3 - <<'PY'
import http.server, os, urllib.parse
from pathlib import Path
root = Path.cwd()
port_file = root / "dev.port"
preferred = 0
if port_file.is_file():
    try:
        preferred = int(port_file.read_text().strip())
    except ValueError:
        preferred = 0
generation = os.environ.get("RUSTJX_DEV_GENERATION", "")
pages = {p.relative_to(root / "app").as_posix(): p.read_text() for p in (root / "app").rglob("page.tsx")}
assets = root / "dist" / "public" / "assets"
styles = sorted(assets.glob("rustjx-v1-*.css"), key=lambda p: p.stat().st_mtime) if assets.is_dir() else []
style = styles[-1].read_text() if styles else ""
rust = (root / "src/main.rs").read_text()
loader_file = root / "app/page.rs"
loader = loader_file.read_text() if loader_file.is_file() else ""
class Server(http.server.ThreadingHTTPServer):
    allow_reuse_address = True
    daemon_threads = True
class Handler(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass
    def do_GET(self):
        path = urllib.parse.urlsplit(self.path).path
        tag = f"<!-- generation={generation} -->"
        if path == "/_rustjx/dev":
            body = generation
        elif path == "/assets/style.css":
            body = style
        elif path == "/rust":
            body = rust + tag
        elif path == "/loader":
            body = loader + tag
        else:
            sub = path.strip("/")
            key = f"{sub}/page.tsx" if sub else "page.tsx"
            if key not in pages:
                self.send_response(404)
                self.send_header("Content-Length", "0")
                self.end_headers()
                return
            body = pages[key] + tag
        data = body.encode()
        self.send_response(200)
        self.send_header("Content-Type", "text/plain; charset=utf-8")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)
server = Server(("127.0.0.1", preferred), Handler)
port = server.server_address[1]
if not port_file.is_file() or port_file.read_text().strip() != str(port):
    port_file.write_text(str(port))
server.serve_forever()
PY
"#,
    );
    app
}

fn start_dev(dir: &Path, cache: &Path, log: &Path) -> Dev {
    start_dev_with(dir, cache, log, &[])
}

fn start_dev_with(dir: &Path, cache: &Path, log: &Path, variables: &[(&str, &str)]) -> Dev {
    let bin = dir.join("bin");
    let file = fs::File::create(log).unwrap();
    let path = format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    Dev(Command::new(env!("CARGO_BIN_EXE_cargo-rustjx"))
        .args(["rustjx", "dev"])
        .current_dir(dir)
        .env("PATH", path)
        .env("CARGO_HOME", cache)
        .env("FAKE_RUN_MARKER", cache.join("ran-via-cargo"))
        .env_remove("CARGO_TARGET_DIR")
        .envs(variables.iter().copied())
        .stdout(Stdio::from(file.try_clone().unwrap()))
        .stderr(Stdio::from(file))
        .process_group(0)
        .spawn()
        .unwrap())
}

#[test]
fn dev_rebuilds_restarts_and_recovers_in_the_same_session() {
    let app = fixture();
    let dir = app.path();
    let cache = dir.to_path_buf().with_extension("cache");
    let log = dir.join("dev.log");
    let mut dev = start_dev(dir, &cache, &log);

    let port = wait_port(dir);
    wait_for(port, "/", "Hello one");
    let first = generation(port);
    assert!(!first.is_empty());
    wait_for(port, "/rust", "INITIAL");
    wait_for(port, "/loader", "LOADER_ONE");

    fs::write(
        dir.join("app/page.tsx"),
        "export default function Home() { return <main>Hello two</main>; }\n",
    )
    .unwrap();
    let second = wait_generation(port, &first);
    wait_for(port, "/", "Hello two");
    wait_for(port, "/", &format!("generation={second}"));

    fs::write(dir.join("app/style.css"), "body { color: red; }\n").unwrap();
    let third = wait_generation(port, &second);
    wait_for(port, "/assets/style.css", "color: red");

    fs::create_dir_all(dir.join("app/about")).unwrap();
    fs::write(
        dir.join("app/about/page.tsx"),
        "export default function About() { return <main>About route</main>; }\n",
    )
    .unwrap();
    let fourth = wait_generation(port, &third);
    wait_for(port, "/about", "About route");
    wait_for(port, "/about", &format!("generation={fourth}"));

    fs::write(dir.join("app/page.rs"), "pub fn load() { LOADER_TWO }\n").unwrap();
    let fifth = wait_generation(port, &fourth);
    wait_for(port, "/loader", "LOADER_TWO");
    wait_for(port, "/rust", &format!("generation={fifth}"));
    wait_for(port, "/loader", &format!("generation={fifth}"));

    fs::write(dir.join("src/main.rs"), "fn main() { COMPILE_ERROR }\n").unwrap();
    wait_log(&log, "simulated compile failure");
    wait_log(&log, "dev: build failed");
    assert_eq!(generation(port), fifth);
    let rust = wait_for(port, "/rust", "INITIAL");
    assert!(!rust.contains("COMPILE_ERROR"), "{rust}");
    assert!(
        dev.0.try_wait().unwrap().is_none(),
        "dev exited after failure"
    );

    fs::write(
        dir.join("src/main.rs"),
        "fn main() { let marker = \"RECOVERED\"; let _ = marker; }\n",
    )
    .unwrap();
    let sixth = wait_generation(port, &fifth);
    wait_for(port, "/rust", "RECOVERED");
    wait_for(port, "/rust", &format!("generation={sixth}"));
    assert!(
        dev.0.try_wait().unwrap().is_none(),
        "dev exited after recovery"
    );
    assert!(
        cache.join("ran-via-cargo").is_file(),
        "server was not launched through cargo run"
    );

    dev.stop();
    let deadline = Instant::now() + Duration::from_secs(5);
    while TcpListener::bind(("127.0.0.1", port)).is_err() {
        assert!(
            Instant::now() < deadline,
            "server still listening after watcher shutdown"
        );
        thread::sleep(Duration::from_millis(25));
    }
}

#[test]
fn dev_stops_reinstalling_custom_dependencies_after_bootstrap() {
    let app = fixture_with_package(
        r#"{
  "private": true,
  "packageManager": "npm@10.9.8",
  "dependencies": {
    "react": "19.3.1",
    "react-dom": "19.3.1",
    "clsx": "2.1.1"
  }
}"#,
    );
    let dir = app.path();
    let lock = "{\"lockfileVersion\":3,\"packages\":{}}\n";
    fs::write(dir.join("package-lock.json"), lock).unwrap();
    let cache = dir.to_path_buf().with_extension("cache");
    let count = cache.join("npm-installs");
    executable(
        &dir.join("bin/npm"),
        r#"#!/bin/sh
set -eu
n=0
if [ -f "$CARGO_HOME/npm-installs" ]; then n=$(cat "$CARGO_HOME/npm-installs"); fi
printf '%s\n' "$((n+1))" > "$CARGO_HOME/npm-installs"
printf '{"lockfileVersion":3,"packages":{}}\n' > package-lock.json
"#,
    );
    let log = dir.join("dev.log");
    let mut dev = start_dev(dir, &cache, &log);

    let port = wait_port(dir);
    wait_for(port, "/", "Hello one");
    assert_eq!(fs::read_to_string(&count).unwrap().trim(), "1");
    let first = generation(port);

    fs::write(
        dir.join("app/page.tsx"),
        "export default function Home() { return <main>Hello two</main>; }\n",
    )
    .unwrap();
    let second = wait_generation(port, &first);
    wait_for(port, "/", "Hello two");
    assert_eq!(fs::read_to_string(&count).unwrap().trim(), "1");

    fs::write(dir.join("app/style.css"), "body { color: red; }\n").unwrap();
    wait_generation(port, &second);
    wait_for(port, "/assets/style.css", "color: red");
    assert_eq!(fs::read_to_string(&count).unwrap().trim(), "1");
    assert!(
        dev.0.try_wait().unwrap().is_none(),
        "dev exited after rebuilds"
    );
    dev.stop();
}

#[test]
fn dev_recovers_from_an_invalid_manifest_at_startup() {
    let app = fixture();
    let dir = app.path();
    fs::write(
        dir.join("Cargo.toml"),
        "[package]\nname = 'dev-fixture'\nBROKEN_MANIFEST\n",
    )
    .unwrap();
    let cache = dir.to_path_buf().with_extension("cache");
    let log = dir.join("dev.log");
    let mut dev = start_dev(dir, &cache, &log);

    wait_log(&log, "simulated manifest failure");
    wait_log(&log, "dev: build failed");
    assert!(
        dev.0.try_wait().unwrap().is_none(),
        "dev exited on manifest error"
    );

    fs::write(
        dir.join("Cargo.toml"),
        "[package]\nname = 'dev-fixture'\nversion = '0.1.0'\nedition = '2024'\n",
    )
    .unwrap();
    let port = wait_port(dir);
    wait_for(port, "/", "Hello one");
    assert!(
        dev.0.try_wait().unwrap().is_none(),
        "dev exited after manifest repair"
    );
    dev.stop();
}

#[test]
fn dev_ignores_a_custom_cargo_target_directory() {
    let app = fixture();
    let dir = app.path();
    let cache = dir.to_path_buf().with_extension("cache");
    let log = dir.join("dev.log");
    let mut dev = start_dev_with(dir, &cache, &log, &[("CARGO_TARGET_DIR", "build-cache")]);

    let port = wait_port(dir);
    wait_for(port, "/", "Hello one");
    assert!(dir.join("build-cache/artifact").is_file());
    let first = generation(port);

    fs::write(
        dir.join("app/page.tsx"),
        "export default function Home() { return <main>Hello two</main>; }\n",
    )
    .unwrap();
    wait_generation(port, &first);
    wait_for(port, "/", "Hello two");
    dev.stop();
}
