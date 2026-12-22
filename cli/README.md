# cargo-rustjx

Create a RustJX application with stable Rust installed:

```sh
cargo install cargo-rustjx --locked && cargo rustjx new
```

Press Enter to use the project name `my-app`, or pass a name with `cargo rustjx new my-app`. From the project directory, run `cargo run` to start the compiled Rust server. Creation downloads the pinned standalone esbuild for your platform and the starter React packages, verifies SHA-512 digests and builds the application. The first build needs internet access.

Run `cargo rustjx doctor` from the application root to check for Cargo and rustc on `PATH`, a RustJX dependency in `Cargo.toml`, `app/` and `app/style.css`. It validates `.rustjx.config` if present and works offline without running project code, installing tools or changing files. Only blocking errors, including a broken esbuild cache, cause a non-zero exit. An uncached esbuild binary, a missing local TypeScript compiler and dependencies that need workspace context to verify are warnings.

Use `cargo rustjx check` to type-check the application with its own TypeScript compiler and `tsconfig.json`, emitting no JavaScript. If TypeScript is not installed, add it as a dev dependency first, for example `npm install --save-dev typescript`.

Use `cargo rustjx build` to build frontend assets and, with a matching engine, embed static HTML for eligible public pages in the release executable. Set the top-level `static_html = false` in `.rustjx.config` for request-time SSR. Set `RUSTJX_PUBLIC_URL` to the same origin at build time and runtime. For additional npm dependencies, `dev` installs packages using the manager selected by `packageManager` or the project lockfile, defaulting to npm. When running `build` directly, install custom dependencies first.

Projects with a flat npm v3 lockfile can set `"rustjx": { "installFromLockfile": true }` in `package.json` to install their locked runtime dependencies with Rust. This mode supports public npm registry packages with SHA-512 integrity and no lifecycle installation steps. Use `cargo rustjx esbuild` to run the same standalone bundler from a build script.

Edit `app/page.tsx` to change the home page. Restart `cargo rustjx dev` after edits.
