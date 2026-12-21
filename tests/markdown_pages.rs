use axum::{
    body::{Body, to_bytes},
    http::{Request, StatusCode, header},
    routing::get,
};
use rustjx::{App, Assets, Metadata, Page};
use tower::ServiceExt;

const ASSETS: Assets = Assets {
    client: "client",
    styles: "body{}",
    pages: &["/", "/docs", "/taken", "/private/{id}"],
    server: "globalThis.rustjxRender = page => '<main><h1>Title</h1><p>built ' + page.props + '</p></main>'",
};

fn app() -> App {
    let public = |_: Page| async { unreachable!() };
    let _ = public;
    let mut app = App::new("en", ASSETS).file_page("/");
    for route in ["/docs", "/taken", "/private/{id}"] {
        app = app.page(route, |page: Page| async move {
            page.session_independent()
                .render(7, Metadata::default())
                .await
        });
    }
    app.api("/taken.md", get(|| async { "mine" }))
}

async fn fetch(
    router: &axum::Router,
    method: &str,
    path: &str,
    accept: &str,
) -> (StatusCode, axum::http::HeaderMap, String) {
    let request = Request::builder()
        .method(method)
        .uri(path)
        .header(header::ACCEPT, accept)
        .body(Body::empty())
        .unwrap();
    let response = router.clone().oneshot(request).await.unwrap();
    let (parts, body) = response.into_parts();
    let bytes = to_bytes(body, 1 << 20).await.unwrap();
    (
        parts.status,
        parts.headers,
        String::from_utf8_lossy(&bytes).into_owned(),
    )
}

// One test: the export settings are process-wide environment variables.
#[tokio::test]
async fn markdown_urls_and_negotiation_follow_the_static_build() {
    unsafe { std::env::set_var("RUSTJX_MARKDOWN_EXCLUDE", "/private/**") };
    let dir = tempfile::tempdir().unwrap();
    let url = "https://example.test".parse::<url::Url>().unwrap();
    app()
        .prerender(
            url.clone(),
            ["/", "/docs", "/taken", "/private/1"],
            dir.path(),
        )
        .await
        .unwrap();
    let router = app().with_static_dir(dir.path()).into_router(url);

    let (status, headers, markdown) = fetch(&router, "GET", "/docs.md", "*/*").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        headers[header::CONTENT_TYPE],
        "text/markdown; charset=utf-8"
    );
    assert!(markdown.starts_with("# Title\n\nbuilt "), "{markdown}");
    assert!(
        fetch(&router, "GET", "/index.md", "*/*")
            .await
            .2
            .starts_with("# Title")
    );

    let (_, headers, head) = fetch(&router, "HEAD", "/docs.md", "*/*").await;
    assert_eq!(headers[header::CONTENT_LENGTH], markdown.len().to_string());
    assert!(head.is_empty());

    // Content negotiation: only an explicit, higher-ranked text/markdown wins.
    for accept in ["text/markdown", "text/markdown, text/html;q=0.5"] {
        let (_, headers, body) = fetch(&router, "GET", "/docs", accept).await;
        assert_eq!(body, markdown, "{accept}");
        assert_eq!(
            headers[header::CONTENT_TYPE],
            "text/markdown; charset=utf-8"
        );
        assert_eq!(headers[header::VARY], "Accept");
    }
    for accept in [
        "*/*",
        "text/html",
        "text/markdown, text/html",
        "text/markdown;q=0",
    ] {
        let (_, headers, body) = fetch(&router, "GET", "/docs", accept).await;
        assert!(body.starts_with("<!"), "{accept}: {body}");
        assert_eq!(headers[header::VARY], "Accept");
    }
    let (_, headers, _) = fetch(&router, "GET", "/docs", "application/vnd.rustjx.page+json").await;
    assert_eq!(
        headers[header::CONTENT_TYPE],
        "application/vnd.rustjx.page+json"
    );

    // Excluded pages have no Markdown by either route.
    let (_, headers, _) = fetch(&router, "GET", "/private/1.md", "*/*").await;
    assert_ne!(
        headers[header::CONTENT_TYPE],
        "text/markdown; charset=utf-8"
    );
    let (_, _, body) = fetch(&router, "GET", "/private/1", "text/markdown").await;
    assert!(body.starts_with("<!"));

    // The application's own route at the generated URL is never shadowed.
    assert_eq!(fetch(&router, "GET", "/taken.md", "*/*").await.2, "mine");
    let (_, _, body) = fetch(&router, "GET", "/taken", "text/markdown").await;
    assert!(body.starts_with("<!"));

    // Disabling generation removes every rendition.
    unsafe { std::env::set_var("RUSTJX_MARKDOWN", "0") };
    let off = tempfile::tempdir().unwrap();
    app()
        .prerender(
            "https://example.test".parse().unwrap(),
            ["/docs"],
            off.path(),
        )
        .await
        .unwrap();
    let manifest = std::fs::read_to_string(off.path().join("manifest.json")).unwrap();
    assert!(!manifest.contains("markdown"), "{manifest}");
}
