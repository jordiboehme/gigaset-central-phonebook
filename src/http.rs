//! The routes, the login and the phonebook for the phones.

use std::sync::Arc;
use std::time::{Duration, SystemTime};

use axum::Router;
use axum::extract::{DefaultBodyLimit, Request, State};
use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::middleware::{Next, from_fn_with_state};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use md5::{Digest, Md5};
use subtle::ConstantTimeEq;
use tracing::error;

use crate::error::{Error, Result};
use crate::store::Store;
use crate::{api, pages, xml};

const PHONEBOOK: &str = "/phonebook.xml";

/// The largest accepted file. More than any real phonebook, but not enough to
/// fill the memory.
pub const MAX_UPLOAD: usize = 20 * 1024 * 1024;

pub struct Login {
    pub user: String,
    pub password: String,
}

pub fn router(store: Arc<Store>, login: Option<Login>) -> Router {
    Router::new()
        .route(PHONEBOOK, get(phonebook))
        .route(
            "/api/entries",
            get(api::list).post(api::create).delete(api::delete_many),
        )
        .route(
            "/api/entries/{id}",
            put(api::update).delete(api::delete_one),
        )
        .route(
            "/api/entries/conversion-status",
            get(api::conversion_status),
        )
        .route("/api/entries/convert-all", post(api::convert_all))
        .route("/api/entries/find-duplicates", get(api::find_duplicates))
        .route("/api/export", get(api::export))
        .route("/api/import", post(api::import_vcard))
        .route("/api/import-json", post(api::import_json))
        .route("/api/import-preview", post(api::import_preview))
        .route("/api/import-confirm", post(api::import_confirm))
        .route(
            "/api/settings",
            get(api::settings).put(api::update_settings),
        )
        .route("/api/gigaset/test", post(api::gigaset_test))
        .route("/api/gigaset/refresh", post(api::gigaset_refresh))
        .route("/api/gigaset/status", get(api::gigaset_status))
        .fallback(fallback)
        .method_not_allowed_fallback(async || not_found())
        // A bit more than the file itself, for the rest of the form
        .layer(DefaultBodyLimit::max(MAX_UPLOAD + 64 * 1024))
        .layer(from_fn_with_state(Arc::new(login), require_login))
        .with_state(store)
}

fn not_found() -> Error {
    Error::not_found("Not Found")
}

/// Run file access outside of the async threads.
pub async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    match tokio::task::spawn_blocking(work).await {
        Ok(result) => result,
        Err(e) => std::panic::resume_unwind(e.into_panic()),
    }
}

fn is_allowed(login: &Login, headers: &HeaderMap) -> bool {
    let credentials = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok()?.strip_prefix("Basic "))
        .and_then(|encoded| STANDARD.decode(encoded.trim()).ok())
        .unwrap_or_default();
    // Passwords can contain colons too
    let Some(colon) = credentials.iter().position(|b| *b == b':') else {
        return false;
    };
    let user = credentials[..colon].ct_eq(login.user.as_bytes());
    let password = credentials[colon + 1..].ct_eq(login.password.as_bytes());
    (user & password).into()
}

/// The phones can't log in, so the phonebook stays open.
async fn require_login(
    State(login): State<Arc<Option<Login>>>,
    request: Request,
    next: Next,
) -> Response {
    let is_open = request.uri().path() == PHONEBOOK;
    match login.as_ref() {
        Some(login) if !is_open && !is_allowed(login, request.headers()) => (
            StatusCode::UNAUTHORIZED,
            [(header::WWW_AUTHENTICATE, "Basic realm=\"Phonebook\"")],
            "Authentication required",
        )
            .into_response(),
        _ => next.run(request).await,
    }
}

async fn fallback(State(store): State<Arc<Store>>, request: Request) -> Response {
    if !matches!(*request.method(), Method::GET | Method::HEAD) {
        return not_found().into_response();
    }
    let path = request.uri().path();
    // Version 1 accepted this too, and a phone could be configured like that
    if path.trim_end_matches('/').eq_ignore_ascii_case(PHONEBOOK) {
        return phonebook(State(store), request.headers().clone()).await;
    }
    pages::find(path, request.headers()).unwrap_or_else(|| not_found().into_response())
}

/// Does the client already have this version? The ETag decides if the client
/// sent one. HTTP dates only have seconds.
fn is_unchanged(headers: &HeaderMap, etag: &str, modified: SystemTime) -> bool {
    let text = |name| headers.get(name).and_then(|value| value.to_str().ok());
    if let Some(tags) = text(header::IF_NONE_MATCH) {
        return tags
            .split(',')
            .map(|tag| tag.trim().trim_start_matches("W/"))
            .any(|tag| tag == "*" || tag == etag);
    }
    text(header::IF_MODIFIED_SINCE)
        .and_then(|date| httpdate::parse_http_date(date).ok())
        .is_some_and(|since| modified < since + Duration::from_secs(1))
}

async fn phonebook(State(store): State<Arc<Store>>, headers: HeaderMap) -> Response {
    let read = move || -> Result<_> {
        // The time from before the read: a later change is seen next time
        let modified = store.last_modified();
        Ok((xml::phonebook(&store.contacts()?), modified))
    };
    let (content, modified) = match blocking(read).await {
        Ok(phonebook) => phonebook,
        Err(e) => {
            error!("Failed to generate the phonebook: {e}");
            let content = "<?xml version=\"1.0\" encoding=\"utf-8\"?><error>Failed to generate phonebook</error>";
            let kind = [(header::CONTENT_TYPE, "application/xml; charset=utf-8")];
            return (StatusCode::INTERNAL_SERVER_ERROR, kind, content).into_response();
        }
    };
    let hash = Md5::digest(content.as_bytes());
    let hash: String = hash.iter().map(|byte| format!("{byte:02x}")).collect();
    let etag = format!("\"{hash}\"");
    let is_unchanged = is_unchanged(&headers, &etag, modified);
    let cache = [
        (header::ETAG, etag),
        (header::LAST_MODIFIED, httpdate::fmt_http_date(modified)),
        (header::CACHE_CONTROL, "public, max-age=60".to_owned()),
    ];
    if is_unchanged {
        return (StatusCode::NOT_MODIFIED, cache).into_response();
    }
    let kind = [(header::CONTENT_TYPE, "application/xml; charset=utf-8")];
    (cache, kind, content).into_response()
}
