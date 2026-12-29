//! Shared error types for show file parsing and writing.

use thiserror::Error;

/// Errors returned while reading, detecting, or writing show files.
#[derive(Debug, Error)]
pub enum FileError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("invalid file format: {0}")]
    InvalidFormat(String),
    #[error("patch error: {0}")]
    Patch(#[from] olc_show::PatchError),
    #[error("device error: {0}")]
    Device(#[from] olc_devices::DeviceError),
}
