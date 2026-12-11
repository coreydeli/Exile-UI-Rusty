//! RandR 1.5 monitors (`GetMonitors`). On Xwayland the names equal the Wayland connector names.

use eui_core::geom::ScreenRect;
use x11rb::connection::Connection;
use x11rb::protocol::randr::{self, ConnectionExt as _};
use x11rb::protocol::xproto::{ConnectionExt as _, Window};
use x11rb::rust_connection::RustConnection;

use super::props::soft;
use crate::error::PlatformError;
use crate::traits::MonitorInfo;

/// Reads the monitors from an open connection. Falls back to one monitor spanning the root window
/// (named `"X11"`) when the server has no RandR 1.5.
pub(super) fn read_monitors(conn: &RustConnection, root: Window) -> Result<Vec<MonitorInfo>, PlatformError> {
    let version = conn
        .randr_query_version(1, 5)
        .map_err(|e| PlatformError::x11("randr_query_version", e))?
        .reply();
    let has_15 = matches!(&version, Ok(v) if (v.major_version, v.minor_version) >= (1, 5));
    if has_15 {
        let cookie = conn
            .randr_get_monitors(root, true)
            .map_err(|e| PlatformError::x11("randr_get_monitors", e))?;
        if let Some(reply) = soft("randr_get_monitors", cookie.reply())? {
            // Pipeline the atom name lookups.
            let names: Vec<_> = reply
                .monitors
                .iter()
                .map(|m| conn.get_atom_name(m.name))
                .collect::<Result<_, _>>()
                .map_err(|e| PlatformError::x11("get_atom_name", e))?;
            let mut out = Vec::with_capacity(names.len());
            for (m, name) in reply.monitors.iter().zip(names) {
                let name = name
                    .reply()
                    .map(|r| String::from_utf8_lossy(&r.name).into_owned())
                    .unwrap_or_else(|_| format!("monitor-{}", out.len()));
                out.push(MonitorInfo {
                    name,
                    rect: ScreenRect::new(
                        i32::from(m.x),
                        i32::from(m.y),
                        i32::from(m.width),
                        i32::from(m.height),
                    ),
                    size_mm: (m.width_in_millimeters, m.height_in_millimeters),
                    primary: m.primary,
                });
            }
            if !out.is_empty() {
                return Ok(out);
            }
        }
    }
    tracing::debug!("RandR 1.5 monitors unavailable, using the root window as the only monitor");
    let geo = conn
        .get_geometry(root)
        .map_err(|e| PlatformError::x11("get_geometry", e))?
        .reply()
        .map_err(|e| PlatformError::x11("get_geometry", e))?;
    Ok(vec![MonitorInfo {
        name: "X11".to_owned(),
        rect: ScreenRect::new(0, 0, i32::from(geo.width), i32::from(geo.height)),
        size_mm: (0, 0),
        primary: true,
    }])
}

/// Subscribes to monitor changes on the root window (output hotplug, mode and scale changes).
pub(super) fn select_changes(conn: &RustConnection, root: Window) -> Result<(), PlatformError> {
    conn.randr_select_input(
        root,
        randr::NotifyMask::SCREEN_CHANGE | randr::NotifyMask::OUTPUT_CHANGE | randr::NotifyMask::CRTC_CHANGE,
    )
    .map_err(|e| PlatformError::x11("randr_select_input", e))?;
    Ok(())
}

/// Opens a short-lived connection and lists the RandR monitors (`eui-probe outputs-x11`).
///
/// `display` is `":0"`-style or `None` for `$DISPLAY`.
///
/// # Errors
/// [`PlatformError::Connect`] if no X server is reachable.
pub fn list_monitors(display: Option<&str>) -> Result<Vec<MonitorInfo>, PlatformError> {
    let (conn, screen) =
        RustConnection::connect(display).map_err(|e| PlatformError::Connect(e.to_string()))?;
    let root = conn.setup().roots[screen].root;
    read_monitors(&conn, root)
}
