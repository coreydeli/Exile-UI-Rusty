//! Builds [`GameGeometry`] from the X11 client rectangle and the RandR monitors (ADR-0005
//! "Coordinate mapping", the X11 half; T08 refines the scale by pairing with Wayland outputs).

use eui_core::geom::{GameGeometry, ScreenPoint, ScreenRect};

use crate::traits::MonitorInfo;

/// The monitor a client rectangle belongs to: the one containing its center, else the one with the
/// largest overlap, else `None` (no monitors).
pub fn monitor_for_rect<'a>(rect: &ScreenRect, monitors: &'a [MonitorInfo]) -> Option<&'a MonitorInfo> {
    let center: ScreenPoint = rect.center();
    if let Some(m) = monitors.iter().find(|m| m.rect.contains(center)) {
        return Some(m);
    }
    monitors
        .iter()
        .filter_map(|m| {
            m.rect
                .intersect(rect)
                .map(|i| (i64::from(i.w) * i64::from(i.h), m))
        })
        .max_by_key(|(area, _)| *area)
        .map(|(_, m)| m)
}

/// Builds the geometry of a client area.
///
/// * `client`: client-area rectangle in X11 root coordinates;
/// * `game_px_per_x11_px`: scale from `X11Config` (1.0 unless KWin scales X11 apps);
/// * `output_name` is the matching monitor's name (empty if none matched);
/// * `physical_offset_in_output` is the client origin relative to that monitor, in game pixels.
pub fn build_geometry(
    client: ScreenRect,
    monitors: &[MonitorInfo],
    game_px_per_x11_px: f64,
) -> (GameGeometry, Option<MonitorInfo>) {
    let monitor = monitor_for_rect(&client, monitors).cloned();
    let scale = |v: i32| (f64::from(v) * game_px_per_x11_px).round() as i32;
    let (mx, my, name) = monitor
        .as_ref()
        .map_or((0, 0, String::new()), |m| (m.rect.x, m.rect.y, m.name.clone()));
    let geometry = GameGeometry {
        client,
        output_name: name,
        game_px_per_x11_px,
        physical_offset_in_output: (scale(client.x - mx), scale(client.y - my)),
        width: scale(client.w).max(0) as u32,
        height: scale(client.h).max(0) as u32,
    };
    (geometry, monitor)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mon(name: &str, x: i32, y: i32, w: i32, h: i32, primary: bool) -> MonitorInfo {
        MonitorInfo {
            name: name.to_owned(),
            rect: ScreenRect::new(x, y, w, h),
            size_mm: (0, 0),
            primary,
        }
    }

    fn two_monitors() -> Vec<MonitorInfo> {
        vec![
            mon("DP-1", 0, 0, 2560, 1440, true),
            mon("HDMI-A-1", 2560, 0, 1920, 1080, false),
        ]
    }

    #[test]
    fn picks_monitor_by_center() {
        let m = two_monitors();
        assert_eq!(
            monitor_for_rect(&ScreenRect::new(0, 0, 2560, 1440), &m)
                .unwrap()
                .name,
            "DP-1"
        );
        assert_eq!(
            monitor_for_rect(&ScreenRect::new(2560, 0, 1920, 1080), &m)
                .unwrap()
                .name,
            "HDMI-A-1"
        );
        // straddles both, center on the right one
        assert_eq!(
            monitor_for_rect(&ScreenRect::new(2000, 0, 1920, 1080), &m)
                .unwrap()
                .name,
            "HDMI-A-1"
        );
        // center outside every monitor: biggest overlap
        assert_eq!(
            monitor_for_rect(&ScreenRect::new(-1500, 0, 2000, 800), &m)
                .unwrap()
                .name,
            "DP-1"
        );
        assert!(monitor_for_rect(&ScreenRect::new(9000, 9000, 10, 10), &m).is_none());
        assert!(monitor_for_rect(&ScreenRect::new(0, 0, 10, 10), &[]).is_none());
    }

    #[test]
    fn geometry_for_borderless_fullscreen() {
        let m = two_monitors();
        let (g, mon) = build_geometry(ScreenRect::new(2560, 0, 1920, 1080), &m, 1.0);
        assert_eq!(g.output_name, "HDMI-A-1");
        assert_eq!(mon.unwrap().name, "HDMI-A-1");
        assert_eq!((g.width, g.height), (1920, 1080));
        assert_eq!(g.physical_offset_in_output, (0, 0));
        assert_eq!(g.client, ScreenRect::new(2560, 0, 1920, 1080));
        assert_eq!(g.game_rect().w, 1920);
    }

    #[test]
    fn windowed_game_with_offset_and_x11_scale() {
        let m = two_monitors();
        // KWin scales X11 apps by 1.5: Xwayland coordinates are logical, game pixels are physical
        let (g, _) = build_geometry(ScreenRect::new(100, 60, 1280, 720), &m, 1.5);
        assert_eq!(g.output_name, "DP-1");
        assert_eq!(g.physical_offset_in_output, (150, 90));
        assert_eq!((g.width, g.height), (1920, 1080));
        // the pointer converts through the geometry
        let p = g.x11_to_game(ScreenPoint::new(100 + 640, 60 + 360));
        assert_eq!((p.x, p.y), (960, 540));
    }

    #[test]
    fn no_monitor_gives_empty_output_name() {
        let (g, mon) = build_geometry(ScreenRect::new(5, 6, 100, 50), &[], 1.0);
        assert!(mon.is_none());
        assert_eq!(g.output_name, "");
        assert_eq!(g.physical_offset_in_output, (5, 6));
    }
}
