//! `AppState`: the shared state owned by the core thread (ADR-0010).

use std::time::Instant;

use crate::event::{GameWindowInfo, PlatformEvent};
use crate::geom::{ClientMetrics, GameGeometry, GamePoint};
use crate::paths::GameVersion;

/// The current area, from the latest `Generating level ...` Client.txt line.
///
/// Port of the `vars.log.*` area fields. Numeric fields use `0` for "unknown / not applicable".
#[derive(Debug, Clone, PartialEq, Default)]
pub struct AreaState {
    /// Internal area id (`vars.log.areaID`), e.g. `1_1_1` or `MapWorldsBeach`.
    pub id: String,
    /// Display name (`vars.log.areaname`), may be empty.
    pub name: String,
    /// Area seed (`vars.log.areaseed`).
    pub seed: u64,
    /// Area level (`vars.log.level`).
    pub level: u32,
    /// Map tier (`vars.log.areatier`), `0` outside maps.
    pub tier: u32,
    /// Campaign act (`vars.log.act`), `0` if not a campaign area.
    pub act: u32,
    /// When the area was entered.
    pub entered_at: Option<Instant>,
}

/// The active character, from `/whois` / level-up lines (`vars.log.character*`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CharacterState {
    /// Character name.
    pub name: String,
    /// Character level, `0` if unknown.
    pub level: u32,
    /// Class or ascendancy name.
    pub class: String,
}

/// State shared by all features. Only the core thread touches it, so no locks are needed.
#[derive(Debug, Clone, Default)]
pub struct AppState {
    /// The tracked game window, if the game is running.
    pub game: Option<GameWindowInfo>,
    /// Where the client area is on screen.
    pub geometry: Option<GameGeometry>,
    /// Client rectangle values with black-bar compensation (set by the app once the setting is known).
    pub metrics: Option<ClientMetrics>,
    /// Whether the game window has focus.
    pub game_focused: bool,
    /// Cursor position in game space, `None` while unknown or unfocused.
    pub cursor: Option<GamePoint>,
    /// Current area.
    pub area: AreaState,
    /// Active character.
    pub character: CharacterState,
    /// Which game is being played.
    pub poe_version: GameVersion,
}

impl AppState {
    /// A fresh state for `poe_version`.
    pub fn new(poe_version: GameVersion) -> Self {
        Self {
            poe_version,
            ..Self::default()
        }
    }

    /// Mirrors a platform event into the state before features see it, so every feature observes
    /// the same consistent state when its `on_event` runs.
    pub fn apply_platform_event(&mut self, ev: &PlatformEvent) {
        match ev {
            PlatformEvent::GameAppeared { info } => {
                self.poe_version = info.version;
                self.game = Some(info.clone());
            }
            PlatformEvent::GameClosed => {
                self.game = None;
                self.geometry = None;
                self.metrics = None;
                self.game_focused = false;
                self.cursor = None;
            }
            PlatformEvent::FocusChanged(focused) => {
                self.game_focused = *focused;
                if !focused {
                    self.cursor = None;
                }
            }
            PlatformEvent::GeometryChanged(g) => self.geometry = Some(g.clone()),
            PlatformEvent::CursorMoved(p) => self.cursor = Some(*p),
            PlatformEvent::MultipleClients | PlatformEvent::HotkeyConflict { .. } => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::ScreenRect;

    fn info(version: GameVersion) -> GameWindowInfo {
        GameWindowInfo {
            pid: 7,
            title: "Path of Exile".into(),
            wm_class: "steam_app_238960".into(),
            version,
            exe_path: None,
        }
    }

    fn geometry() -> GameGeometry {
        GameGeometry {
            client: ScreenRect::new(0, 0, 1920, 1080),
            output_name: "DP-1".into(),
            game_px_per_x11_px: 1.0,
            physical_offset_in_output: (0, 0),
            width: 1920,
            height: 1080,
        }
    }

    #[test]
    fn platform_events_update_state() {
        let mut s = AppState::new(GameVersion::Poe1);
        s.apply_platform_event(&PlatformEvent::GameAppeared {
            info: info(GameVersion::Poe2),
        });
        assert_eq!(s.poe_version, GameVersion::Poe2);
        assert!(s.game.is_some());

        s.apply_platform_event(&PlatformEvent::GeometryChanged(geometry()));
        s.apply_platform_event(&PlatformEvent::FocusChanged(true));
        s.apply_platform_event(&PlatformEvent::CursorMoved(GamePoint::new(5, 6)));
        assert!(s.game_focused);
        assert_eq!(s.cursor, Some(GamePoint::new(5, 6)));
        assert_eq!(s.geometry.as_ref().map(|g| g.width), Some(1920));

        s.apply_platform_event(&PlatformEvent::FocusChanged(false));
        assert!(!s.game_focused);
        assert_eq!(s.cursor, None);

        s.metrics = Some(ClientMetrics::from_size(1920, 1080, false));
        s.apply_platform_event(&PlatformEvent::GameClosed);
        assert!(s.game.is_none() && s.geometry.is_none() && s.metrics.is_none());
        assert_eq!(
            s.poe_version,
            GameVersion::Poe2,
            "the last detected version is remembered"
        );
    }

    #[test]
    fn defaults_are_empty() {
        let s = AppState::default();
        assert_eq!(s.area, AreaState::default());
        assert_eq!(s.character, CharacterState::default());
        assert!(!s.game_focused);
    }
}
