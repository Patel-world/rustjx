# Pages Docker example

Minimal RustJX app that runs without Bun:

- `/` and `/about` — normal file pages (static HTML at build time)
- `/live` — Rust loader route (not automatically prerendered); timestamp is computed per request

## Local

From the repository root:

```sh
cargo install --locked --path cli --force
cd examples/pages-docker
cargo rustjx build
cargo run --release
```

Open [http://127.0.0.1:3000](http://127.0.0.1:3000). Refresh `/live` twice and confirm the timestamp changes.

## Docker

Build from the repository root so the path dependency on the engine resolves.
The root `.dockerignore` keeps `target/` and `node_modules/` out of the build context.

Use the same `RUSTJX_PUBLIC_URL` at build and runtime so embedded static HTML matches the deployment origin. The Dockerfile defaults to `http://127.0.0.1:3000`.

```sh
docker build -f examples/pages-docker/Dockerfile -t rustjx-pages-docker .
docker run --rm -p 3000:3000 rustjx-pages-docker
```

For a non-default origin:

```sh
docker build --build-arg RUSTJX_PUBLIC_URL=https://example.com \
  -f examples/pages-docker/Dockerfile -t rustjx-pages-docker .
docker run --rm -e RUSTJX_PUBLIC_URL=https://example.com -p 3000:3000 rustjx-pages-docker
```

Then:

```sh
curl -s http://127.0.0.1:3000/ | grep -o 'RustJX without Bun'
curl -s http://127.0.0.1:3000/about | grep -o 'About'
first=$(curl -s http://127.0.0.1:3000/live | grep -oE '[0-9]+ ms since epoch' | head -1)
sleep 1
second=$(curl -s http://127.0.0.1:3000/live | grep -oE '[0-9]+ ms since epoch' | head -1)
test "$first" != "$second"
```

Verified: image builds without Bun, serves static `/` + `/about`, and request-time SSR on `/live`.

## Smoke test

To run the checks above automatically, run this from the repository root. It needs Docker and curl.

```sh
sh examples/pages-docker/smoke-test.sh
```

It builds the image, starts a container on a free loopback port and requests `/`, `/about` and `/live`. It checks the content of each route and that the timestamp of `/live` changes between two requests. The container is removed when the script ends, also when a check fails, and a failed check prints the logs of the container and exits with a non-zero status.
