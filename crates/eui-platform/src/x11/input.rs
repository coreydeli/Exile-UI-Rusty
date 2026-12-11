//! Physical key and button state from XInput2 raw events (ADR-0005 "Key/button state").
//!
//! Raw events are delivered to a client that selected them on the root window regardless of grabs or
//! focus, so they also tell us when a grabbed or replayed key goes up.

use x11rb::errors::{ConnectionError, ReplyError};
use x11rb::protocol::xinput::{self, ConnectionExt as _, XIEventMask};
use x11rb::protocol::xproto::{ConnectionExt as _, Window};
use x11rb::rust_connection::RustConnection;

use super::props::{flush, soft};
use super::worker::Worker;
use crate::error::PlatformError;
use crate::grabs::Trigger;
use crate::keyset::KeySet;

/// `XIAllMasterDevices`.
const ALL_MASTER_DEVICES: u16 = 1;

pub(super) struct InputX {
    /// The client pointer (master pointer) used for `XIQueryPointer`, `None` if unavailable.
    pointer: Option<u16>,
}

impl InputX {
    /// Verifies XInput >= 2.0 and selects raw key/button events on the root window.
    pub(super) fn init(conn: &RustConnection, root: Window) -> Result<Self, PlatformError> {
        let unsupported = |e: ConnectionError| match e {
            ConnectionError::UnsupportedExtension => {
                PlatformError::Unsupported("the XInput extension".into())
            }
            other => PlatformError::x11("xi_query_version", other),
        };
        let version = conn
            .xinput_xi_query_version(2, 2)
            .map_err(unsupported)?
            .reply()
            .map_err(|e| match e {
                ReplyError::ConnectionError(c) => unsupported(c),
                // BadRequest: the server only knows an older XI than 2.0.
                ReplyError::X11Error(_) => PlatformError::Unsupported("XInput 2".into()),
            })?;
        if version.major_version < 2 {
            return Err(PlatformError::Unsupported("XInput 2".into()));
        }
        tracing::debug!(
            major = version.major_version,
            minor = version.minor_version,
            "XInput version"
        );

        let mask = XIEventMask::RAW_KEY_PRESS
            | XIEventMask::RAW_KEY_RELEASE
            | XIEventMask::RAW_BUTTON_PRESS
            | XIEventMask::RAW_BUTTON_RELEASE;
        conn.xinput_xi_select_events(
            root,
            &[xinput::EventMask {
                deviceid: ALL_MASTER_DEVICES,
                mask: vec![mask],
            }],
        )
        .map_err(|e| PlatformError::x11("xi_select_events", e))?;

        let pointer = conn
            .xinput_xi_get_client_pointer(x11rb::NONE)
            .ok()
            .and_then(|c| c.reply().ok())
            .map(|r| r.deviceid);
        flush(conn)?;
        Ok(Self { pointer })
    }
}

impl Worker {
    /// A raw key press/release (`detail` is the X keycode).
    pub(super) fn on_raw_key(&mut self, detail: u32, down: bool) {
        let Ok(code) = u8::try_from(detail) else { return };
        if let Some(key) = Trigger::key_from_keycode(code) {
            self.shared.input.set(key, down);
        }
        if !down {
            self.release_trigger(Trigger::Key(code));
        }
    }

    /// A raw button press/release (`detail` is the X button number). Wheel notches are not "held".
    pub(super) fn on_raw_button(&mut self, detail: u32, down: bool) {
        let Ok(button) = u8::try_from(detail) else { return };
        if Trigger::Button(button).is_wheel() {
            return;
        }
        if let Some(key) = Trigger::key_from_button(button) {
            self.shared.input.set(key, down);
        }
        if !down {
            self.release_trigger(Trigger::Button(button));
        }
    }

    /// Rebuilds the pressed set from `QueryKeymap` and the pointer button mask (called on every focus
    /// change, so a missed raw event can never leave a key stuck).
    pub(super) fn resync_input(&mut self) -> Result<(), PlatformError> {
        let keymap = self
            .conn
            .query_keymap()
            .map_err(|e| PlatformError::x11("query_keymap", e))?;
        let pointer = self.xi.pointer.map(|id| {
            self.conn
                .xinput_xi_query_pointer(self.root, id)
                .map(|c| c.reply())
        });
        let core_pointer = self
            .conn
            .query_pointer(self.root)
            .map_err(|e| PlatformError::x11("query_pointer", e))?;

        let mut set = KeySet::new();
        if let Some(reply) = soft("query_keymap", keymap.reply())? {
            for code in 8..=255usize {
                if reply.keys[code / 8] & (1 << (code % 8)) != 0
                    && let Some(key) = Trigger::key_from_keycode(code as u8)
                {
                    set.set(key, true);
                }
            }
        }
        let xi_buttons = match pointer {
            Some(Ok(reply)) => soft("xi_query_pointer", reply)?.map(|r| r.buttons),
            _ => None,
        };
        let core_state = soft("query_pointer", core_pointer.reply())?.map(|r| u16::from(r.mask));
        for button in [1u8, 2, 3, 8, 9] {
            let down = match (&xi_buttons, core_state) {
                (Some(words), _) => words
                    .get(usize::from(button) / 32)
                    .is_some_and(|w| w & (1 << (u32::from(button) % 32)) != 0),
                // Core masks only know buttons 1 to 5 (Button1Mask = 0x100).
                (None, Some(state)) if button <= 3 => state & (0x80 << button) != 0,
                _ => false,
            };
            if down && let Some(key) = Trigger::key_from_button(button) {
                set.set(key, true);
            }
        }
        tracing::debug!(held = set.len(), "input state resynced");
        self.shared.input.replace(set);
        Ok(())
    }
}
