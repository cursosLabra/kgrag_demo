//! One simple error type for the whole application.

use std::fmt;

/// The error type of this application.
/// It holds a message for people.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error(pub String);

/// The result type of this application.
pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    /// Make a new error from a message.
    pub fn new(message: impl Into<String>) -> Self {
        Error(message.into())
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for Error {}

/// Make an `Error` from other error types.
/// We keep only the message. This is sufficient for a demo.
macro_rules! from_error {
    ($($t:ty),*) => {
        $(impl From<$t> for Error {
            fn from(e: $t) -> Self {
                Error(e.to_string())
            }
        })*
    };
}

from_error!(
    std::io::Error,
    oxigraph::store::StorageError,
    oxigraph::store::LoaderError,
    oxigraph::store::SerializerError,
    oxigraph::sparql::SparqlSyntaxError,
    oxigraph::sparql::QueryEvaluationError,
    oxigraph::sparql::UpdateEvaluationError,
    reqwest::Error,
    serde_json::Error
);
