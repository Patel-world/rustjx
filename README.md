# RustJX

[![rustjx on crates.io](https://img.shields.io/crates/v/rustjx?label=rustjx&style=flat)](https://crates.io/crates/rustjx) [![cargo-rustjx on crates.io](https://img.shields.io/crates/v/cargo-rustjx?label=cargo-rustjx&style=flat)](https://crates.io/crates/cargo-rustjx) [![RustJX guides](https://img.shields.io/badge/docs-guides-blue?style=flat)](https://rustjx.com/docs) [![MIT license](https://img.shields.io/badge/license-MIT-green?style=flat)](https://github.com/RustJX/rustjx/blob/main/LICENSE) [![code review · Inkspect](https://inkspect.ai/brand/code-review-inkspect.svg)](https://inkspect.ai/)

RustJX is a Rust framework for server-rendered React. Write pages and layouts in TSX, load their data in Rust, and deploy the app as a single executable. The server sends HTML on the first request, and React handles navigation in the browser.

## Getting started

Install stable Rust, then run these commands to create and start your first app.

```sh
cargo install cargo-rustjx --locked
cargo rustjx new my-app
cd my-app
cargo run
```

The CLI downloads the pinned standalone esbuild and starter React packages, verifies their checksums, and compiles your app. For projects with additional npm dependencies, install them with your preferred package manager before building.

Open [localhost:3000](http://localhost:3000). To change the home page, edit `app/page.tsx` and restart `cargo rustjx dev`.

> [!TIP]
> **From your terminal to the cloud.**
>
> Deploy your RustJX app to RJX Cloud with `rjx deploy` and get a live `*.rjx.app` URL.
>
> [Join the early access waitlist →](https://cloud.rustjx.com)

## Guides

- [Redirects](docs/redirects.md) — Move routes while preserving existing links and query strings.
- [Static HTML generation](docs/static-html.md) — Generate HTML at build time and serve it from your executable.
- [Configuration reference](docs/configuration.md): Look up every `.rustjx.config` setting, its type and its default.
- [Server-side rendering](docs/rendering.md) — Configure V8 workers or use Boa for low-traffic apps.
- [TypeScript API handlers](docs/handlers.md) (Experimental) — Mount trusted TypeScript endpoints and choose V8 or Node.js per route.

## Examples

Browse the [examples index](examples/README.md) for small integrations and a deployable sample app.

## Documentation

Learn how to add routes, load data, configure the server, and deploy your app in the [RustJX documentation](https://rustjx.com/docs).

## Contributing

See the [contribution guide](CONTRIBUTING.md) to set up the engine and run its tests. To report a vulnerability, follow the [security policy](SECURITY.md).

## License

RustJX is available under the [MIT license](LICENSE).
