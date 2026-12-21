//! Errors with a message for the user.

use std::fmt;
use std::io;

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::json;
use tracing::error;

#[derive(Debug)]
pub enum Error {
    /// The message is for the user.
    User(StatusCode, String),
    /// The details are only for the log.
    Io(io::Error),
}

pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub fn bad_request(message: impl Into<String>) -> Self {
        Self::User(StatusCode::BAD_REQUEST, message.into())
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        Self::User(StatusCode::NOT_FOUND, message.into())
    }
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::User(_, message) => f.write_str(message),
            Self::Io(e) => write!(f, "Data directory error: {e}"),
        }
    }
}

impl IntoResponse for Error {
    fn into_response(self) -> Response {
        let (status, message) = match self {
            Self::User(status, message) => (status, message),
            Self::Io(e) => {
                error!("Can't access the data directory: {e}");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Failed to access the data directory".to_owned(),
                )
            }
        };
        (status, Json(json!({ "error": message }))).into_response()
    }
}
