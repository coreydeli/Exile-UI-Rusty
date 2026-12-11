//! Small helpers for reading window properties and tolerating windows that vanish mid-request.

use x11rb::connection::Connection;
use x11rb::errors::ReplyError;
use x11rb::protocol::xproto::{Atom, AtomEnum, ConnectionExt, Window};
use x11rb::rust_connection::RustConnection;

use crate::error::PlatformError;

x11rb::atom_manager! {
    /// Atoms the backend uses.
    pub Atoms: AtomsCookie {
        _NET_ACTIVE_WINDOW,
        _NET_CLIENT_LIST,
        _NET_WM_NAME,
        _NET_WM_PID,
        UTF8_STRING,
    }
}

/// Maps a reply error to "not available" for protocol errors (the window is gone, bad value ...)
/// and to a hard error for a dead connection.
pub(super) fn soft<T>(what: &'static str, r: Result<T, ReplyError>) -> Result<Option<T>, PlatformError> {
    match r {
        Ok(v) => Ok(Some(v)),
        Err(ReplyError::X11Error(e)) => {
            tracing::debug!(what, error = ?e.error_kind, "X11 request failed, treating as absent");
            Ok(None)
        }
        Err(ReplyError::ConnectionError(e)) => Err(PlatformError::x11(what, e)),
    }
}

/// The raw bytes of a property, `None` if it does not exist.
pub(super) fn property_bytes(
    conn: &RustConnection,
    window: Window,
    property: Atom,
    ty: impl Into<Atom>,
) -> Result<Option<Vec<u8>>, PlatformError> {
    let cookie = conn
        .get_property(false, window, property, ty, 0, 1 << 16)
        .map_err(|e| PlatformError::x11("get_property", e))?;
    Ok(soft("get_property", cookie.reply())?
        .filter(|r| r.type_ != u32::from(AtomEnum::NONE))
        .map(|r| r.value))
}

/// A single 32-bit property value (`_NET_WM_PID`, `_NET_ACTIVE_WINDOW` ...).
pub(super) fn property_u32(
    conn: &RustConnection,
    window: Window,
    property: Atom,
    ty: impl Into<Atom>,
) -> Result<Option<u32>, PlatformError> {
    let cookie = conn
        .get_property(false, window, property, ty, 0, 1)
        .map_err(|e| PlatformError::x11("get_property", e))?;
    Ok(soft("get_property", cookie.reply())?.and_then(|r| r.value32().and_then(|mut v| v.next())))
}

/// A list of 32-bit values (`_NET_CLIENT_LIST`).
pub(super) fn property_u32_list(
    conn: &RustConnection,
    window: Window,
    property: Atom,
    ty: impl Into<Atom>,
) -> Result<Vec<u32>, PlatformError> {
    let cookie = conn
        .get_property(false, window, property, ty, 0, 1 << 14)
        .map_err(|e| PlatformError::x11("get_property", e))?;
    Ok(soft("get_property", cookie.reply())?
        .and_then(|r| r.value32().map(Iterator::collect))
        .unwrap_or_default())
}

/// Flushes and round-trips so every earlier event is in our queue ("sync barrier").
pub(super) fn sync(conn: &RustConnection) -> Result<(), PlatformError> {
    conn.get_input_focus()
        .map_err(|e| PlatformError::x11("get_input_focus", e))?
        .reply()
        .map_err(|e| PlatformError::x11("get_input_focus", e))?;
    Ok(())
}

/// `conn.flush()` with our error type.
pub(super) fn flush(conn: &RustConnection) -> Result<(), PlatformError> {
    conn.flush().map_err(|e| PlatformError::x11("flush", e))
}
