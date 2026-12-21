//! The web interface. All files are part of the program.

use std::collections::HashMap;
use std::sync::LazyLock;

use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use md5::{Digest, Md5};

struct Page {
    kind: &'static str,
    content: Vec<u8>,
    etag: String,
}

const HTML: &str = "text/html; charset=utf-8";
const CSS: &str = "text/css; charset=utf-8";
const JS: &str = "text/javascript; charset=utf-8";
const FONT: &str = "font/woff2";

macro_rules! pages {
    ($($path:literal $kind:ident),* $(,)?) => {
        [$(($path, $kind, include_bytes!(concat!("../static", $path)).as_slice())),*]
    };
}

static PAGES: LazyLock<HashMap<&str, Page>> = LazyLock::new(|| {
    let pages = pages![
        "/index.html" HTML,
        "/settings.html" HTML,
        "/about.html" HTML,
        "/app.js" JS,
        "/settings.js" JS,
        "/js/main.js" JS,
        "/js/import-export.js" JS,
        "/css/main.css" CSS,
        "/fonts/atkinson-hyperlegible-next-latin.woff2" FONT,
        "/fonts/atkinson-hyperlegible-next-latin-ext.woff2" FONT,
    ];
    let page = |(path, kind, content): (_, _, &[u8])| {
        let content = if kind == HTML {
            let html = String::from_utf8_lossy(content);
            html.replace("{{version}}", env!("CARGO_PKG_VERSION"))
                .into_bytes()
        } else {
            content.to_vec()
        };
        let hash = Md5::digest(&content);
        let hash: String = hash.iter().map(|byte| format!("{byte:02x}")).collect();
        let etag = format!("\"{hash}\"");
        (
            path,
            Page {
                kind,
                content,
                etag,
            },
        )
    };
    pages.into_iter().map(page).collect()
});

pub fn find(path: &str, headers: &HeaderMap) -> Option<Response> {
    let page = PAGES.get(if path == "/" { "/index.html" } else { path })?;
    // Ask every time, so nobody sees an old page after an update
    let cache = [
        (header::ETAG, page.etag.as_str()),
        (header::CACHE_CONTROL, "no-cache"),
    ];
    let known = headers.get(header::IF_NONE_MATCH);
    if known.is_some_and(|tag| tag.as_bytes() == page.etag.as_bytes()) {
        return Some((StatusCode::NOT_MODIFIED, cache).into_response());
    }
    let kind = [(header::CONTENT_TYPE, page.kind)];
    Some((kind, cache, page.content.as_slice()).into_response())
}
