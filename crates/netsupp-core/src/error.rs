//! Error types for the core crate.

use thiserror::Error;

pub type Result<T> = std::result::Result<T, CoreError>;

#[derive(Debug, Error)]
pub enum CoreError {
    #[error("Invalid identifier: {0}")]
    InvalidId(String),

    #[error("Random number generator error: {0}")]
    Random(String),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("Data format error: {0}")]
    Serde(#[from] serde_json::Error),

    #[error("Invalid configuration: {0}")]
    Config(String),

    #[error("Invalid Gregorian date: {0}")]
    InvalidDate(String),
}
