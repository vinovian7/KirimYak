use axum::{
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use serde::Serialize;
use thiserror::Error;

/// Unified error type for the KirimYak core engine.
#[derive(Debug, Error)]
pub enum KirimYakError {
    #[error("Invalid path or path traversal attempt: {0}")]
    PathTraversal(String),

    #[error("File or directory not found: {0}")]
    NotFound(String),

    #[error("Authentication required or invalid credentials")]
    Unauthorized,

    #[error("Too many authentication attempts; retry after {retry_after_secs}s")]
    RateLimited { retry_after_secs: u64 },

    #[error("Bad request: {0}")]
    BadRequest(String),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("TLS certificate error: {0}")]
    Tls(String),

    #[error("Archive error: {0}")]
    Archive(String),

    #[error("Discovery error: {0}")]
    Discovery(String),

    #[error("BLE / OBEX error: {0}")]
    Ble(String),

    #[error("Internal error: {0}")]
    Internal(String),
}

#[derive(Serialize)]
struct ErrorBody {
    error: String,
    code: u16,
}

impl IntoResponse for KirimYakError {
    fn into_response(self) -> Response {
        let (status, retry_after) = match &self {
            KirimYakError::PathTraversal(_) => (StatusCode::FORBIDDEN, None),
            KirimYakError::NotFound(_) => (StatusCode::NOT_FOUND, None),
            KirimYakError::Unauthorized => (StatusCode::UNAUTHORIZED, None),
            KirimYakError::RateLimited { retry_after_secs } => {
                (StatusCode::TOO_MANY_REQUESTS, Some(*retry_after_secs))
            }
            KirimYakError::BadRequest(_) => (StatusCode::BAD_REQUEST, None),
            KirimYakError::Io(err) if err.kind() == std::io::ErrorKind::NotFound => {
                (StatusCode::NOT_FOUND, None)
            }
            KirimYakError::Io(err) if err.kind() == std::io::ErrorKind::PermissionDenied => {
                (StatusCode::FORBIDDEN, None)
            }
            _ => (StatusCode::INTERNAL_SERVER_ERROR, None),
        };

        let body = Json(ErrorBody {
            error: self.to_string(),
            code: status.as_u16(),
        });

        let mut response = (status, body).into_response();
        if let Some(secs) = retry_after {
            if let Ok(val) = axum::http::HeaderValue::from_str(&secs.to_string()) {
                response
                    .headers_mut()
                    .insert(axum::http::header::RETRY_AFTER, val);
            }
        }
        response
    }
}
