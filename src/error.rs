use thiserror::Error;

#[derive(Debug, Error)]
pub enum Error {
    #[error("Web transport failed: {0}")]
    Web(#[from] reqwest::Error),
    #[error("JSON parsing error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("Selection failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Argument(String),
    #[error("{0}")]
    Api(String),
}

pub type Result<T> = core::result::Result<T, Error>;
