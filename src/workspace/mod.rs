pub mod changes;
pub mod files;
pub mod git;
pub mod providers;
pub mod usage;

use std::fmt;

#[derive(Debug)]
pub enum WorkspaceError {
    BadRequest(String),
    NotFound(String),
    Forbidden(String),
    Conflict(String),
    TooLarge(String),
    Internal(String),
}

impl WorkspaceError {
    pub fn internal(e: impl fmt::Display) -> Self {
        tracing::error!("{e}");
        Self::Internal(e.to_string())
    }
}

impl fmt::Display for WorkspaceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadRequest(m)
            | Self::NotFound(m)
            | Self::Forbidden(m)
            | Self::Conflict(m)
            | Self::TooLarge(m)
            | Self::Internal(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for WorkspaceError {}
