use thiserror::Error;

use crate::identity::Rejection;

/// What can go wrong anywhere in the core.
#[derive(Debug, Error)]
pub enum Error {
    #[error("network error: {0}")]
    Http(#[from] reqwest::Error),

    #[error("invalid JSON: {0}")]
    Json(#[from] serde_json::Error),

    #[error("invalid YAML: {0}")]
    Yaml(#[from] serde_norway::Error),

    #[error("file error: {0}")]
    Io(#[from] std::io::Error),

    #[error("invalid address: {0}")]
    Url(#[from] url::ParseError),

    #[error("sign-in failed: {0}")]
    SignIn(String),

    #[error("not signed in, run `remix login` or connect the MCP server again")]
    SignedOut,

    #[error(transparent)]
    Account(#[from] Rejection),

    #[error("{status} from {service}: {message}")]
    Api {
        service: &'static str,
        status: u16,
        reason: String,
        /// The rule a refused field broke, when the API names one.
        rule: Option<String>,
        message: String,
    },

    #[error("{0}")]
    Refused(String),

    #[error("{what} is not available yet; use {panel}")]
    NotAvailable { what: String, panel: String },

    #[error("invalid input: {0}")]
    Input(String),
}

impl Error {
    /// True when the API answered that this person may not do it.
    pub fn is_forbidden(&self) -> bool {
        matches!(self, Error::Api { status: 403, .. })
    }

    /// True when the API answered that the thing does not exist.
    pub fn is_missing(&self) -> bool {
        matches!(self, Error::Api { status: 404, .. })
    }

    /// True when the API refused a field that broke `rule`.
    pub fn breaks(&self, rule: &str) -> bool {
        matches!(self, Error::Api { rule: Some(broken), .. } if broken == rule)
    }

    /// True when the API refused a write that another write raced, or a name already taken.
    pub fn is_conflict(&self) -> bool {
        matches!(self, Error::Api { status: 409, .. })
    }
}
