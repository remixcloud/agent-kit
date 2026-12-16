use std::io;
use std::path::PathBuf;

use thiserror::Error;

/// What can stop the server from starting.
#[derive(Debug, Error)]
pub enum Error {
    #[error("cannot read {path}: {source}")]
    Read { path: PathBuf, source: io::Error },

    #[error("{0} is empty")]
    Empty(PathBuf),

    #[error("the plan key in {0} must be 32 bytes, written as base64 or as 64 hex digits")]
    PlanKey(PathBuf),

    #[error("{0} holds no PEM certificate")]
    NoCertificate(PathBuf),

    #[error("HTTP client setup failed: {0}")]
    Http(#[from] reqwest::Error),

    #[error("invalid address: {0}")]
    Url(#[from] url::ParseError),

    #[error("invalid header value: {0}")]
    Header(#[from] http::header::InvalidHeaderValue),
}
