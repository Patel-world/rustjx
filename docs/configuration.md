# Configuration reference

RustJX reads an optional TOML file named `.rustjx.config` from the application root, the directory you run the CLI from. When the file is absent, the defaults below apply and nothing else changes. When the file is present, every key is optional, so set only the values you want to change.

Unknown keys are rejected. A misspelled key or table name stops the build with an error that starts with `.rustjx.config:`, instead of being silently ignored.

## Example

Top-level keys come first, before the `[server]` and `[i18n]` tables:

```toml
static_html = true
static_paths = ["/pricing", "/blog/hello"]

[server]
host = "127.0.0.1"
port = 3000

[i18n]
default_locale = "en"
supported_locales = ["en", "pt-BR"]
```

## Top-level keys

| Key | Type | Default | Purpose |
| --- | --- | --- | --- |
| `static_html` | boolean | `true` | Generate static HTML at build time. Set it to `false` to render every page on request. See [Static HTML generation](static-html.md). |
| `static_paths` | list of strings | `[]` | Extra concrete, public URLs to generate at build time, for routes backed by a loader or a parameter, such as `"/pricing"`. |

## `[markdown]` table

During a production build, RustJX also writes a Markdown version of every generated static page, for AI agents and other tools. Each page is served at the same path with `.md` added, and `/` is served at `/index.md`. A request to the original URL with `Accept: text/markdown` returns the same Markdown. Browsers and `*/*` clients keep receiving HTML, and the pages carry `Vary: Accept`.

| Key | Type | Default | Purpose |
| --- | --- | --- | --- |
| `enabled` | boolean | `true` | Generate Markdown for the static pages. |
| `exclude` | list of strings | `[]` | URL patterns without Markdown. `*` matches within one path segment and `**` matches across segments, so `"/admin/**"` also excludes `/admin`. Each pattern starts with `/`. |

Mark any part of a page with `data-md-ignore` to leave it out of the Markdown. Navigation, footers, scripts, styles and hidden elements are always left out.

A page gets no Markdown when your application already answers the `.md` URL, such as a route registered at `/pricing.md`. Your route keeps serving it, and the build prints a notice.

## `[server]` table

| Key | Type | Default | Purpose |
| --- | --- | --- | --- |
| `host` | string | `"127.0.0.1"` | Hostname or IP address the built-in server binds to, without a port. An IPv6 address may be written with brackets, such as `"[::1]"`. |
| `port` | integer from 0 to 65535 | `3000` | Port the built-in server listens on. |

Keep `host` and `port` as separate keys. Writing the port into the host, such as `"localhost:80"`, is rejected.

## `[i18n]` table

| Key | Type | Default | Purpose |
| --- | --- | --- | --- |
| `default_locale` | string | `"en"` | Locale used when a route has no locale prefix. |
| `supported_locales` | list of strings | `[]` | Locales the app serves, used to discover locale variants of file routes. |

Locale tags use hyphens, such as `"pt-BR"` or `"es-419"`. Each hyphen-separated part is 1 to 8 characters; the first part is letters only and later parts may also contain digits. A tag with an underscore, such as `"en_US"`, is rejected.
