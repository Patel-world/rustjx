# Hybrid example

Two TypeScript handler files that run on different runtimes behind one router:

| File | Method | Runtime | What it does |
| --- | --- | --- | --- |
| [`native.ts`](native.ts) | `GET` | native V8 | Returns the request path and `"runtime": "native"`. |
| [`node.ts`](node.ts) | `POST` | Node | Returns the SHA-256 hex digest of the request body. |

`node.ts` imports `node:crypto`, so the CLI selects the Node runtime for it
automatically. `native.ts` has no Node imports and stays native. This is a
pair of handler snippets, not a standalone app: you compile each file to a
bundle and mount the bundles in your own Rust server. See
[Optional Node endpoints](../../README.md#optional-node-endpoints) for the
runtime rules and security notes.

## Prerequisites

- A current stable Rust toolchain.
- Node 22 or later. Only the Node handler needs it, and it starts on the first
  request to that handler.

## 1. Build the bundles

From the repository root:

```sh
cargo install --locked --path cli --force
mkdir -p target/private
cargo rustjx server-bundle examples/hybrid/native.ts target/private/native.js
cargo rustjx server-bundle examples/hybrid/node.ts target/private/node.js
```

Each command prints the selected runtime next to the entry path. Expect
`native` for `native.ts` and `nodejs` for `node.ts`.

## 2. Mount the bundles

Create a small Rust app that depends on the engine with the `node-handlers`
feature. This example serves the native handler at `/status` and the Node
handler at `/hash`.

```toml
[dependencies]
rustjx = { path = "/path/to/rustjx", features = ["node-handlers"] }
serde_json = "1"
tokio = { version = "1", features = ["full"] }
axum = "0.8"
```

```rust,ignore
use rustjx::{App, Assets, handler::Handler};
use serde_json::json;
use std::path::PathBuf;

#[tokio::main]
async fn main() {
    let origin = "http://127.0.0.1:3000";
    // Absolute path to a Node 22+ executable, supplied by your application.
    let node = PathBuf::from(std::env::var("RUSTJX_NODE_BIN").unwrap());
    let load = |name: &str| {
        let bundle = std::fs::read_to_string(format!("target/private/{name}.js")).unwrap();
        Handler::auto(bundle, json!({}), node.clone()).unwrap()
    };
    let app = App::new("en", Assets { server: "", client: "", styles: "", pages: &[] })
        .api("/status", load("native").routes(origin).unwrap())
        .api("/hash", load("node").routes(origin).unwrap())
        .into_router(origin.parse().unwrap());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:3000").await.unwrap();
    axum::serve(listener, app).await.unwrap();
}
```

Run it from the repository root, so the relative bundle paths resolve:

```sh
RUSTJX_NODE_BIN=/usr/bin/node cargo run --manifest-path /path/to/your-app/Cargo.toml
```

## 3. Try the requests

Native `GET` handler:

```sh
curl -i http://127.0.0.1:3000/status
```

```http
HTTP/1.1 200 OK
content-type: application/json

{"path":"/status","runtime":"native"}
```

Node `POST` handler:

```sh
curl -i -X POST --data-binary abc http://127.0.0.1:3000/hash
```

```http
HTTP/1.1 200 OK
content-type: application/json

{"digest":"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"}
```

An empty body returns the digest of the empty string:

```sh
curl -s -X POST http://127.0.0.1:3000/hash
```

```json
{"digest":"e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"}
```

Each handler exports one HTTP method only. Any other method gets
`405 Method Not Allowed` with an `allow` header: `GET /hash` returns
`allow: POST`, and `POST /status` returns `allow: GET`.

The repository also has an ignored integration test that mounts these two files.
Its command is at the end of [Optional Node endpoints](../../README.md#optional-node-endpoints).
