//! Hotkey grabs (ADR-0005 "Hotkeys").
//!
//! * Blocking hotkey: `GrabKey`/`GrabButton` with async modes. The key never reaches the game.
//! * Pass-through (`~`): the same grab with a *synchronous* device mode. The event is sent to the core
//!   first and `AllowEvents(Replay*)` follows immediately, so the game receives the key exactly as it
//!   would without us. The key *release* then goes straight to the game, so releases are taken from
//!   the XInput2 raw events (see [`super::input`]).
//! * Every grab is registered for all NumLock/CapsLock/ScrollLock combinations; `*` uses `AnyModifier`.
//! * Grabs exist only between `set_active(true)` and `set_active(false)`.

use std::collections::HashMap;
use std::collections::hash_map::Entry;

use eui_core::HotkeyId;
use eui_core::PlatformEvent;
use eui_core::event::HotkeyPhase;
use eui_core::keys::HotkeySpec;
use x11rb::connection::Connection;
use x11rb::errors::ReplyError;
use x11rb::protocol::xproto::{
    Allow, ButtonIndex, ConnectionExt as _, EventMask, GrabMode, ModMask, Timestamp,
};
use x11rb::protocol::{ErrorKind, Event as XEvent};
use x11rb::rust_connection::RustConnection;

use super::props::{flush, sync};
use super::worker::Worker;
use crate::autorepeat::{KeyEvt, is_repeat_release};
use crate::error::PlatformError;
use crate::grabs::{GrabTable, LockMasks, Trigger, grab_modifier_sets};

pub(super) struct HotkeyState {
    /// Grabs are installed iff this is `true` (the app toggles it with the game focus).
    pub active: bool,
    keys: Vec<(HotkeyId, HotkeySpec)>,
    table: GrabTable,
    locks: LockMasks,
    /// `true` while grabs are registered with the server.
    installed: bool,
    /// Hotkeys whose `Press` was emitted and whose `Release` is still due, by trigger.
    down: HashMap<Trigger, Vec<HotkeyId>>,
}

impl HotkeyState {
    pub(super) fn new(conn: &RustConnection) -> Result<Self, PlatformError> {
        Ok(Self {
            active: false,
            keys: Vec::new(),
            table: GrabTable::default(),
            locks: detect_locks(conn)?,
            installed: false,
            down: HashMap::new(),
        })
    }

    pub(super) fn set_table(&mut self, keys: Vec<(HotkeyId, HotkeySpec)>, table: GrabTable) {
        self.keys = keys;
        self.table = table;
    }
}

/// Reads which modifier bits NumLock/ScrollLock use on this server.
fn detect_locks(conn: &RustConnection) -> Result<LockMasks, PlatformError> {
    let setup = conn.setup();
    let (min, max) = (setup.min_keycode, setup.max_keycode);
    let keymap = conn
        .get_keyboard_mapping(min, max - min + 1)
        .map_err(|e| PlatformError::x11("get_keyboard_mapping", e))?
        .reply()
        .map_err(|e| PlatformError::x11("get_keyboard_mapping", e))?;
    let modmap = conn
        .get_modifier_mapping()
        .map_err(|e| PlatformError::x11("get_modifier_mapping", e))?
        .reply()
        .map_err(|e| PlatformError::x11("get_modifier_mapping", e))?;
    let locks = LockMasks::detect(
        min,
        keymap.keysyms_per_keycode,
        &keymap.keysyms,
        modmap.keycodes.len().checked_div(8).map_or(1, |n| n.max(1)) as u8,
        &modmap.keycodes,
    );
    tracing::debug!(?locks, "lock modifier masks");
    Ok(locks)
}

impl Worker {
    // ---- installing and removing grabs -----------------------------------------------------------

    /// Replaces the grabs with the current table. Conflicts are reported per hotkey.
    pub(super) fn install_grabs(&mut self) -> Result<(), PlatformError> {
        self.remove_grabs()?;
        let entries = self.hk.table.entries().to_vec();
        let locks = self.hk.locks;
        let root = self.root;

        // Send every request first, then check them: one round trip for the whole set.
        let mut failures: Vec<(usize, ErrorKind)> = Vec::new();
        {
            let mut pending = Vec::with_capacity(entries.len());
            for (index, entry) in entries.iter().enumerate() {
                let sync_mode = if entry.passthrough {
                    GrabMode::SYNC
                } else {
                    GrabMode::ASYNC
                };
                let mut cookies = Vec::new();
                for mods in grab_modifier_sets(entry.mods, entry.wildcard, &locks) {
                    let mods = ModMask::from(mods);
                    let cookie = match entry.trigger {
                        Trigger::Key(code) => {
                            self.conn
                                .grab_key(false, root, mods, code, GrabMode::ASYNC, sync_mode)
                        }
                        Trigger::Button(b) => self.conn.grab_button(
                            false,
                            root,
                            EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE,
                            sync_mode,
                            GrabMode::ASYNC,
                            x11rb::NONE,
                            x11rb::NONE,
                            ButtonIndex::from(b),
                            mods,
                        ),
                    }
                    .map_err(|e| PlatformError::x11("grab", e))?;
                    cookies.push(cookie);
                }
                pending.push((index, cookies));
            }
            flush(&self.conn)?;
            for (index, cookies) in pending {
                let mut failed = None;
                for cookie in cookies {
                    match cookie.check() {
                        Ok(()) => {}
                        Err(ReplyError::X11Error(e)) => failed = Some(e.error_kind),
                        Err(ReplyError::ConnectionError(e)) => return Err(PlatformError::x11("grab", e)),
                    }
                }
                if let Some(kind) = failed {
                    failures.push((index, kind));
                }
            }
        }

        for (index, kind) in failures {
            let entry = &entries[index];
            tracing::warn!(
                key = ?entry.trigger.key(),
                ?kind,
                "cannot grab the key (another client owns it), hotkey disabled"
            );
            self.undo_entry(index, &entries)?;
            for id in &entry.ids {
                self.emit_platform(PlatformEvent::HotkeyConflict { id: *id });
            }
        }
        self.hk.installed = true;
        flush(&self.conn)?;
        tracing::debug!(grabs = entries.len(), "grabs installed");
        Ok(())
    }

    /// Removes the partial grabs of an entry that could not be fully installed.
    fn undo_entry(&mut self, index: usize, entries: &[crate::grabs::GrabEntry]) -> Result<(), PlatformError> {
        let entry = &entries[index];
        for mods in grab_modifier_sets(entry.mods, entry.wildcard, &self.hk.locks) {
            let mods = ModMask::from(mods);
            match entry.trigger {
                Trigger::Key(code) => self.conn.ungrab_key(code, self.root, mods),
                Trigger::Button(b) => self.conn.ungrab_button(ButtonIndex::from(b), self.root, mods),
            }
            .map_err(|e| PlatformError::x11("ungrab", e))?;
        }
        Ok(())
    }

    /// Removes every grab this connection holds and releases hotkeys that are still held.
    pub(super) fn remove_grabs(&mut self) -> Result<(), PlatformError> {
        if self.hk.installed {
            // keycode 0 = AnyKey, AnyModifier: everything this client grabbed (it grabs nothing else).
            self.conn
                .ungrab_key(0, self.root, ModMask::ANY)
                .map_err(|e| PlatformError::x11("ungrab_key", e))?;
            self.conn
                .ungrab_button(ButtonIndex::ANY, self.root, ModMask::ANY)
                .map_err(|e| PlatformError::x11("ungrab_button", e))?;
            flush(&self.conn)?;
            self.hk.installed = false;
        }
        // A hotkey that was down when its grab disappeared would otherwise never see its release.
        let held: Vec<_> = self.hk.down.drain().flat_map(|(_, ids)| ids).collect();
        for id in held {
            self.emit_hotkey(id, HotkeyPhase::Release);
        }
        Ok(())
    }

    pub(super) fn on_mapping_notify(&mut self) -> Result<(), PlatformError> {
        let locks = detect_locks(&self.conn)?;
        if locks != self.hk.locks {
            tracing::info!(?locks, "keyboard mapping changed, lock masks updated");
            self.hk.locks = locks;
            if self.hk.active {
                self.install_grabs()?;
            }
        }
        Ok(())
    }

    // ---- events from grabs -----------------------------------------------------------------------

    pub(super) fn on_key_press(
        &mut self,
        code: u8,
        state: u16,
        time: Timestamp,
    ) -> Result<(), PlatformError> {
        self.grab_press(Trigger::Key(code), state, time)
    }

    pub(super) fn on_button_press(
        &mut self,
        button: u8,
        state: u16,
        time: Timestamp,
    ) -> Result<(), PlatformError> {
        self.grab_press(Trigger::Button(button), state, time)
    }

    /// Emits `Press` and then lets the event go on (replay) or thaws the device (blocked).
    fn grab_press(&mut self, trigger: Trigger, state: u16, time: Timestamp) -> Result<(), PlatformError> {
        let entry = self.hk.table.resolve(trigger, state).cloned();
        // An event we cannot attribute to a hotkey must never be swallowed.
        let passthrough = entry.as_ref().is_none_or(|e| e.passthrough);
        tracing::trace!(
            ?trigger,
            state = format_args!("{state:#06x}"),
            matched = entry.is_some(),
            "grab event"
        );
        if let Some(e) = entry {
            if let Some(key) = trigger.key().filter(|_| !trigger.is_wheel()) {
                // The raw event may arrive later: a consumer reacting to `Press` must already see the key down.
                self.shared.input.set(key, true);
            }
            if trigger.is_wheel() {
                // Wheel notches are instantaneous: there is no held state.
                for id in &e.ids {
                    self.emit_hotkey(*id, HotkeyPhase::Press);
                    self.emit_hotkey(*id, HotkeyPhase::Release);
                }
            } else if let Entry::Vacant(slot) = self.hk.down.entry(trigger) {
                slot.insert(e.ids.clone());
                for id in &e.ids {
                    self.emit_hotkey(*id, HotkeyPhase::Press);
                }
            }
            // else: an auto-repeat press of a key that is still down, nothing to report
        }
        let mode = match (trigger, passthrough) {
            (Trigger::Key(_), true) => Allow::REPLAY_KEYBOARD,
            (Trigger::Key(_), false) => Allow::ASYNC_KEYBOARD,
            (Trigger::Button(_), true) => Allow::REPLAY_POINTER,
            (Trigger::Button(_), false) => Allow::ASYNC_POINTER,
        };
        // Immediately, without waiting for the core (keeps AHK `~` semantics: never delay the native key).
        self.conn
            .allow_events(mode, time)
            .map_err(|e| PlatformError::x11("allow_events", e))?;
        flush(&self.conn)
    }

    /// A core `KeyRelease` from a blocking grab. Drops the synthetic half of an auto-repeat pair.
    pub(super) fn on_key_release(&mut self, code: u8, time: Timestamp) -> Result<(), PlatformError> {
        let trigger = Trigger::Key(code);
        if !self.hk.down.contains_key(&trigger) {
            return Ok(());
        }
        if self.queue.iter().all(|e| key_evt(e).is_none()) {
            // The press half of a repeat pair is generated together with the release, but may not be
            // read yet. A round trip guarantees everything the server already sent is queued.
            sync(&self.conn)?;
            while let Some(ev) = self
                .conn
                .poll_for_event()
                .map_err(|e| PlatformError::x11("poll_for_event", e))?
            {
                self.queue.push_back(ev);
            }
        }
        let release = KeyEvt {
            press: false,
            keycode: code,
            time,
        };
        let next = self.queue.iter().find_map(key_evt);
        if is_repeat_release(&release, next.as_ref()) {
            tracing::trace!(code, "dropping auto-repeat release");
            return Ok(());
        }
        self.release_trigger(trigger);
        Ok(())
    }

    /// A core `ButtonRelease` from a blocking button grab.
    pub(super) fn on_button_release(&mut self, button: u8) {
        if !Trigger::Button(button).is_wheel() {
            self.release_trigger(Trigger::Button(button));
        }
    }

    /// Emits `Release` for the hotkeys that are down on `trigger` (idempotent: the core event and the
    /// XI2 raw event both end up here).
    pub(super) fn release_trigger(&mut self, trigger: Trigger) {
        if let Some(ids) = self.hk.down.remove(&trigger) {
            if let Some(key) = trigger.key() {
                // Same reasoning as on press: the state must be current when `Release` is seen.
                self.shared.input.set(key, false);
            }
            for id in ids {
                self.emit_hotkey(id, HotkeyPhase::Release);
            }
        }
    }
}

fn key_evt(e: &XEvent) -> Option<KeyEvt> {
    match e {
        XEvent::KeyPress(p) => Some(KeyEvt {
            press: true,
            keycode: p.detail,
            time: p.time,
        }),
        XEvent::KeyRelease(r) => Some(KeyEvt {
            press: false,
            keycode: r.detail,
            time: r.time,
        }),
        _ => None,
    }
}
