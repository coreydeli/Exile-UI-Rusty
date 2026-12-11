//! Errors of the platform layer.

/// Why a platform backend could not start or a request could not be queued.
#[derive(Debug, thiserror::Error)]
pub enum PlatformError {
    /// The X display (Xwayland) could not be opened.
    #[error("cannot connect to the X server: {0}")]
    Connect(String),
    /// The X server lacks a required extension or version.
    #[error("X server does not support {0}")]
    Unsupported(String),
    /// An X protocol request failed.
    #[error("X11 request failed ({what}): {detail}")]
    X11 {
        /// The operation that failed.
        what: &'static str,
        /// The error text from x11rb.
        detail: String,
    },
    /// The backend thread has stopped (shutdown, connection lost or the event receiver was dropped).
    #[error("the platform thread is not running")]
    ThreadGone,
    /// An OS-level failure (pipe, thread spawn ...).
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    /// A hotkey cannot be represented as an X11 grab.
    #[error("invalid hotkey: {0}")]
    InvalidHotkey(String),
}

impl PlatformError {
    #[cfg(target_os = "linux")]
    pub(crate) fn x11(what: &'static str, err: impl std::fmt::Display) -> Self {
        Self::X11 {
            what,
            detail: err.to_string(),
        }
    }
}
