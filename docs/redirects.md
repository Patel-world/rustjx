# Redirects

When a route moves, register a redirect alongside your application routes.
The capture in this example forwards the old article slug to the new route:

```rust
use rustjx::{App, RedirectKind};

fn add_article_redirect(app: App) -> App {
    app.redirect("/old/{slug}", "/articles/{slug}", RedirectKind::Permanent)
}
```

A request to `/old/hello?ref=home` returns **308 Permanent Redirect** with
`Location: /articles/hello?ref=home`. RustJX appends the incoming query string
automatically. The destination must be a local path beginning with `/`, and
its captures must match whole path segments such as `{slug}`.

| Redirect kind | Status | When to use it |
| --- | --- | --- |
| `Temporary` | 307 | The move is temporary. The client keeps the request method and body when following the redirect. |
| `Permanent` | 308 | The new path is permanent. The client keeps the request method and body. |
| `SeeOther` | 303 | Direct the client to a retrieval request, for example to show a result page after a POST. |
