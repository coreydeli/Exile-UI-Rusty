//! Geometry shared by the whole workspace (ADR-0004 §2, ADR-0005).
//!
//! Three coordinate spaces exist and are kept apart by distinct types:
//!
//! * **Game space** ([`GamePoint`], [`GameRect`]): physical pixels, origin at the top-left of the
//!   game window's *client area*. All feature code works in game space. It equals the AHK
//!   `vars.client.x/y/w/h` values minus the client origin.
//! * **X11 root space** ([`ScreenPoint`], [`ScreenRect`]): coordinates as Xwayland reports them
//!   (`TranslateCoordinates` to the root window). Depending on the KWin "Legacy X11 app scaling"
//!   mode these are physical pixels or logical pixels.
//! * **Output-logical space** (plain `f64` tuples / [`Rect<f64>`]): Wayland logical coordinates,
//!   which is what the layer-shell surface uses.
//!
//! [`GameGeometry`] ties the spaces together, [`ClientMetrics`] ports the values AHK derives in
//! `Init_client()` / `Init_screenchecks()`.

use serde::{Deserialize, Serialize};

/// A generic axis-aligned rectangle with position and size (`w`/`h`).
///
/// Used for floating-point logical rectangles ([`OutputInfo::logical`]). Integer pixel
/// rectangles use the dedicated [`GameRect`] / [`ScreenRect`] types.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Rect<T> {
    /// Left edge.
    pub x: T,
    /// Top edge.
    pub y: T,
    /// Width.
    pub w: T,
    /// Height.
    pub h: T,
}

impl<T> Rect<T> {
    /// Creates a rectangle from its position and size.
    pub const fn new(x: T, y: T, w: T, h: T) -> Self {
        Self { x, y, w, h }
    }
}

macro_rules! int_space {
    ($Point:ident, $Rect:ident, $what:literal) => {
        #[doc = concat!("A point in ", $what, " (integer pixels).")]
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
        pub struct $Point {
            /// Horizontal coordinate.
            pub x: i32,
            /// Vertical coordinate.
            pub y: i32,
        }

        impl $Point {
            /// Creates a point.
            pub const fn new(x: i32, y: i32) -> Self {
                Self { x, y }
            }
        }

        #[doc = concat!("An axis-aligned rectangle in ", $what, " (integer pixels).")]
        ///
        /// The rectangle covers `x..x + w` horizontally and `y..y + h` vertically
        /// (right/bottom edges exclusive). A rectangle with `w <= 0` or `h <= 0` is empty.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
        pub struct $Rect {
            /// Left edge.
            pub x: i32,
            /// Top edge.
            pub y: i32,
            /// Width.
            pub w: i32,
            /// Height.
            pub h: i32,
        }

        impl $Rect {
            /// Creates a rectangle from its position and size.
            pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
                Self { x, y, w, h }
            }

            /// Creates the normalised rectangle spanning two opposite corners (either order).
            /// The right/bottom edges are the larger corner coordinates (exclusive).
            pub fn from_corners(a: $Point, b: $Point) -> Self {
                let (x0, x1) = (a.x.min(b.x), a.x.max(b.x));
                let (y0, y1) = (a.y.min(b.y), a.y.max(b.y));
                Self {
                    x: x0,
                    y: y0,
                    w: x1 - x0,
                    h: y1 - y0,
                }
            }

            /// Exclusive right edge (`x + w`).
            pub const fn right(&self) -> i32 {
                self.x + self.w
            }

            /// Exclusive bottom edge (`y + h`).
            pub const fn bottom(&self) -> i32 {
                self.y + self.h
            }

            /// `true` if the rectangle has no area.
            pub const fn is_empty(&self) -> bool {
                self.w <= 0 || self.h <= 0
            }

            /// `true` if `p` lies inside the rectangle (left/top inclusive, right/bottom exclusive).
            pub const fn contains(&self, p: $Point) -> bool {
                p.x >= self.x && p.y >= self.y && p.x < self.x + self.w && p.y < self.y + self.h
            }

            /// The overlapping area of two rectangles, or `None` if they do not overlap.
            pub fn intersect(&self, other: &Self) -> Option<Self> {
                let x0 = self.x.max(other.x);
                let y0 = self.y.max(other.y);
                let x1 = self.right().min(other.right());
                let y1 = self.bottom().min(other.bottom());
                (x1 > x0 && y1 > y0).then(|| Self {
                    x: x0,
                    y: y0,
                    w: x1 - x0,
                    h: y1 - y0,
                })
            }

            /// The bounding box of two rectangles. Empty rectangles are ignored.
            pub fn union(&self, other: &Self) -> Self {
                if self.is_empty() {
                    return *other;
                }
                if other.is_empty() {
                    return *self;
                }
                let x0 = self.x.min(other.x);
                let y0 = self.y.min(other.y);
                let x1 = self.right().max(other.right());
                let y1 = self.bottom().max(other.bottom());
                Self {
                    x: x0,
                    y: y0,
                    w: x1 - x0,
                    h: y1 - y0,
                }
            }

            /// The center point (integer division, rounds toward the top-left like AHK's `//`).
            pub const fn center(&self) -> $Point {
                $Point {
                    x: self.x + self.w / 2,
                    y: self.y + self.h / 2,
                }
            }

            /// Multiplies position and size by `factor`, rounding each value to the nearest pixel.
            pub fn scale(&self, factor: f32) -> Self {
                let f = f64::from(factor);
                let r = |v: i32| (f64::from(v) * f).round() as i32;
                Self {
                    x: r(self.x),
                    y: r(self.y),
                    w: r(self.w),
                    h: r(self.h),
                }
            }
        }
    };
}

int_space!(
    GamePoint,
    GameRect,
    "game space (physical pixels relative to the game client origin)"
);
int_space!(
    ScreenPoint,
    ScreenRect,
    "X11 root coordinates (as reported by Xwayland)"
);

/// A Wayland output as reported by the overlay host (`wl_output` v4 + xdg-output).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OutputInfo {
    /// Connector name (`DP-1`, `HDMI-A-1`). Equals the RandR monitor name on Xwayland.
    pub name: String,
    /// Position and size in compositor-global logical coordinates.
    pub logical: Rect<f64>,
    /// Output scale factor (1.0, 1.25, 1.5, 2.0, ...).
    pub scale: f64,
    /// Native mode size in physical pixels.
    pub physical_size: (u32, u32),
}

/// Where the game client sits and how its coordinates map to the screen (ADR-0005).
///
/// Produced by the platform layer from the X11 geometry plus the RandR monitor / Wayland output pair.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GameGeometry {
    /// Client-area rectangle in X11 root coordinates.
    pub client: ScreenRect,
    /// Connector name of the output holding the game.
    pub output_name: String,
    /// Game (physical) pixels per X11 pixel. `1.0` when Xwayland coordinates are physical
    /// ("apps scale themselves" mode); equal to the output scale when KWin scales X11 apps.
    pub game_px_per_x11_px: f64,
    /// Position of the client origin inside the output, in physical pixels.
    pub physical_offset_in_output: (i32, i32),
    /// Client width in game (physical) pixels.
    pub width: u32,
    /// Client height in game (physical) pixels.
    pub height: u32,
}

impl GameGeometry {
    /// The client area as a game-space rectangle (`0, 0, width, height`).
    pub fn game_rect(&self) -> GameRect {
        GameRect::new(0, 0, self.width as i32, self.height as i32)
    }

    /// Converts an X11 root point (e.g. from `XQueryPointer`) to game space.
    pub fn x11_to_game(&self, p: ScreenPoint) -> GamePoint {
        let r = |d: i32| (f64::from(d) * self.game_px_per_x11_px).round() as i32;
        GamePoint {
            x: r(p.x - self.client.x),
            y: r(p.y - self.client.y),
        }
    }

    /// Converts a game-space point back to X11 root coordinates.
    pub fn game_to_x11(&self, p: GamePoint) -> ScreenPoint {
        let r = |d: i32| (f64::from(d) / self.game_px_per_x11_px).round() as i32;
        ScreenPoint {
            x: self.client.x + r(p.x),
            y: self.client.y + r(p.y),
        }
    }

    /// Converts a game-space point to **output-relative logical** coordinates, i.e. the position
    /// inside a layer-shell surface that covers `output`. Add `output.logical.x/y` for
    /// compositor-global logical coordinates.
    pub fn game_to_output_logical(&self, p: GamePoint, output: &OutputInfo) -> (f64, f64) {
        let px = f64::from(self.physical_offset_in_output.0) + f64::from(p.x);
        let py = f64::from(self.physical_offset_in_output.1) + f64::from(p.y);
        (px / output.scale, py / output.scale)
    }
}

/// Port of the client rectangle values AHK derives in `Init_client()` and `Init_screenchecks()`
/// (`vars.client.x0/y0/w0/h0`, `vars.client.x/y/w/h`, `settings.general.oGamescreen`).
///
/// `x0..h0` is the raw client area, `x..h` the area after **black-bar compensation**: on
/// displays wider than 12:5 (21.6:9) the game renders a 12:5 picture with black bars on both
/// sides; when compensation is enabled the usable area shrinks to that picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClientMetrics {
    /// Raw client left edge (`vars.client.x0`).
    pub x0: i32,
    /// Raw client top edge (`vars.client.y0`).
    pub y0: i32,
    /// Raw client width (`vars.client.w0`).
    pub w0: i32,
    /// Raw client height (`vars.client.h0`).
    pub h0: i32,
    /// Left edge after black-bar compensation (`vars.client.x`).
    pub x: i32,
    /// Top edge (`vars.client.y`, unchanged by compensation).
    pub y: i32,
    /// Width after black-bar compensation (`vars.client.w`).
    pub w: i32,
    /// Height (`vars.client.h`, unchanged by compensation).
    pub h: i32,
    /// Width of one black bar in pixels (`settings.general.oGamescreen`), `0` if not applied.
    pub blackbar_offset: i32,
}

impl ClientMetrics {
    /// The aspect ratio (`h / w`) below which black bars can appear: 5/12.
    pub const BLACKBAR_RATIO: f64 = 5.0 / 12.0;

    /// Derives the metrics from the raw client rectangle.
    ///
    /// `blackbar_compensation` is the user setting (`config.ini [Settings] black-bar compensation`);
    /// it only takes effect if `h0 / w0 < 5/12`, exactly like AHK:
    /// `offset = round((w0 - h0 / (5/12)) / 2)`.
    ///
    /// Port of AHK `Init_screenchecks()` (modules/screen-checks.ahk).
    pub fn new(raw: GameRect, blackbar_compensation: bool) -> Self {
        let (w0, h0) = (raw.w, raw.h);
        let applies = blackbar_compensation && w0 > 0 && f64::from(h0) / f64::from(w0) < Self::BLACKBAR_RATIO;
        let blackbar_offset = if applies {
            // AHK `Format("{:0.0f}", ...)` is printf rounding (ties to even).
            ((f64::from(w0) - f64::from(h0) / Self::BLACKBAR_RATIO) / 2.0).round_ties_even() as i32
        } else {
            0
        };
        Self {
            x0: raw.x,
            y0: raw.y,
            w0,
            h0,
            x: raw.x + blackbar_offset,
            y: raw.y,
            w: w0 - 2 * blackbar_offset,
            h: h0,
            blackbar_offset,
        }
    }

    /// Metrics for a client whose origin is the game-space origin (`0, 0`), the common case.
    pub fn from_size(w: u32, h: u32, blackbar_compensation: bool) -> Self {
        Self::new(GameRect::new(0, 0, w as i32, h as i32), blackbar_compensation)
    }

    /// The compensated (usable) client area.
    pub fn area(&self) -> GameRect {
        GameRect::new(self.x, self.y, self.w, self.h)
    }

    /// The raw client area.
    pub fn raw_area(&self) -> GameRect {
        GameRect::new(self.x0, self.y0, self.w0, self.h0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contains_is_half_open() {
        let r = GameRect::new(10, 20, 5, 4);
        assert!(r.contains(GamePoint::new(10, 20)));
        assert!(r.contains(GamePoint::new(14, 23)));
        assert!(!r.contains(GamePoint::new(15, 23)));
        assert!(!r.contains(GamePoint::new(14, 24)));
        assert!(!r.contains(GamePoint::new(9, 20)));
    }

    #[test]
    fn intersect_and_union() {
        let a = GameRect::new(0, 0, 10, 10);
        let b = GameRect::new(5, 5, 10, 10);
        assert_eq!(a.intersect(&b), Some(GameRect::new(5, 5, 5, 5)));
        assert_eq!(a.union(&b), GameRect::new(0, 0, 15, 15));
        let c = GameRect::new(10, 0, 3, 3); // touching edge only
        assert_eq!(a.intersect(&c), None);
        assert_eq!(a.union(&GameRect::default()), a);
        assert_eq!(GameRect::default().union(&a), a);
    }

    #[test]
    fn center_scale_corners() {
        let r = ScreenRect::new(100, 50, 801, 601);
        assert_eq!(r.center(), ScreenPoint::new(500, 350));
        assert_eq!(
            GameRect::new(10, 10, 100, 40).scale(1.5),
            GameRect::new(15, 15, 150, 60)
        );
        assert_eq!(GameRect::new(1, 1, 3, 3).scale(0.5), GameRect::new(1, 1, 2, 2)); // .5 rounds away
        let a = GamePoint::new(30, 40);
        let b = GamePoint::new(10, 5);
        assert_eq!(GameRect::from_corners(a, b), GameRect::new(10, 5, 20, 35));
        assert_eq!(GameRect::from_corners(b, a), GameRect::from_corners(a, b));
    }

    fn output(scale: f64, physical: (u32, u32)) -> OutputInfo {
        OutputInfo {
            name: "DP-1".into(),
            logical: Rect::new(
                0.0,
                0.0,
                f64::from(physical.0) / scale,
                f64::from(physical.1) / scale,
            ),
            scale,
            physical_size: physical,
        }
    }

    /// Xwayland mode A: X11 coordinates are physical pixels (ratio 1.0).
    fn geometry_physical(offset: (i32, i32), size: (u32, u32)) -> GameGeometry {
        GameGeometry {
            client: ScreenRect::new(offset.0, offset.1, size.0 as i32, size.1 as i32),
            output_name: "DP-1".into(),
            game_px_per_x11_px: 1.0,
            physical_offset_in_output: offset,
            width: size.0,
            height: size.1,
        }
    }

    /// Xwayland mode B: X11 coordinates are logical pixels (ratio = output scale).
    fn geometry_scaled(scale: f64, offset_physical: (i32, i32), size: (u32, u32)) -> GameGeometry {
        let to_x11 = |v: i32| (f64::from(v) / scale).round() as i32;
        GameGeometry {
            client: ScreenRect::new(
                to_x11(offset_physical.0),
                to_x11(offset_physical.1),
                to_x11(size.0 as i32),
                to_x11(size.1 as i32),
            ),
            output_name: "DP-1".into(),
            game_px_per_x11_px: scale,
            physical_offset_in_output: offset_physical,
            width: size.0,
            height: size.1,
        }
    }

    #[test]
    fn output_logical_mapping_all_scales_and_modes() {
        // Offsets and sizes chosen divisible by every scale so both modes are exact.
        let offset = (300, 150);
        let size = (1200, 600);
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let out = output(scale, (3840, 2160));
            for geo in [
                geometry_physical(offset, size),
                geometry_scaled(scale, offset, size),
            ] {
                // Game origin lands at the physical offset divided by the scale.
                let (x, y) = geo.game_to_output_logical(GamePoint::new(0, 0), &out);
                assert!((x - 300.0 / scale).abs() < 1e-9, "scale {scale}");
                assert!((y - 150.0 / scale).abs() < 1e-9, "scale {scale}");
                // A point inside the client.
                let (x, y) = geo.game_to_output_logical(GamePoint::new(600, 300), &out);
                assert!((x - 900.0 / scale).abs() < 1e-9, "scale {scale}");
                assert!((y - 450.0 / scale).abs() < 1e-9, "scale {scale}");
            }
        }
    }

    #[test]
    fn x11_to_game_both_modes() {
        let offset = (300, 150);
        let size = (1200, 600);
        for scale in [1.0, 1.25, 1.5, 2.0] {
            // Mode A: ratio 1.0, X11 px == game px.
            let a = geometry_physical(offset, size);
            assert_eq!(a.x11_to_game(ScreenPoint::new(300, 150)), GamePoint::new(0, 0));
            assert_eq!(
                a.x11_to_game(ScreenPoint::new(900, 450)),
                GamePoint::new(600, 300)
            );

            // Mode B: X11 px are logical, game px = x11 px * scale.
            let b = geometry_scaled(scale, offset, size);
            let cx = b.client.x + b.client.w / 2;
            let cy = b.client.y + b.client.h / 2;
            let g = b.x11_to_game(ScreenPoint::new(cx, cy));
            let expect_x = (f64::from(b.client.w / 2) * scale).round() as i32;
            let expect_y = (f64::from(b.client.h / 2) * scale).round() as i32;
            assert_eq!(g, GamePoint::new(expect_x, expect_y), "scale {scale}");
            // Inverse is consistent to within one X11 pixel.
            let back = b.game_to_x11(g);
            assert!(
                (back.x - cx).abs() <= 1 && (back.y - cy).abs() <= 1,
                "scale {scale}"
            );
        }
    }

    #[test]
    fn game_rect_matches_size() {
        let g = geometry_physical((0, 0), (2560, 1440));
        assert_eq!(g.game_rect(), GameRect::new(0, 0, 2560, 1440));
    }

    #[test]
    fn metrics_no_blackbars_for_16_9() {
        let m = ClientMetrics::from_size(1920, 1080, true);
        assert_eq!(m.blackbar_offset, 0);
        assert_eq!(m.area(), m.raw_area());
    }

    #[test]
    fn metrics_disabled_setting_never_offsets() {
        let m = ClientMetrics::from_size(3840, 1080, false);
        assert_eq!(m.blackbar_offset, 0);
        assert_eq!((m.x, m.w), (0, 3840));
    }

    #[test]
    fn metrics_ultrawide_cases() {
        // 32:9 (3840x1080): 12:5 picture is 2592 wide -> bars of 624.
        let m = ClientMetrics::from_size(3840, 1080, true);
        assert_eq!(m.blackbar_offset, 624);
        assert_eq!((m.x, m.w), (624, 2592));
        assert_eq!((m.x0, m.w0), (0, 3840));
        assert_eq!((m.y, m.h), (0, 1080));

        // 21:9 (3440x1440): ratio 0.4186 > 5/12 (0.41667) -> no bars.
        assert_eq!(ClientMetrics::from_size(3440, 1440, true).blackbar_offset, 0);

        // 32:9 at 5120x1440: 1440/(5/12) = 3456 -> (5120-3456)/2 = 832.
        let m = ClientMetrics::from_size(5120, 1440, true);
        assert_eq!(m.blackbar_offset, 832);
        assert_eq!(m.w, 3456);

        // 48:9 triple monitor 5760x1080 -> 2592 picture, bars 1584.
        let m = ClientMetrics::from_size(5760, 1080, true);
        assert_eq!(m.blackbar_offset, 1584);
    }

    #[test]
    fn metrics_respect_client_origin() {
        let m = ClientMetrics::new(GameRect::new(100, 40, 3840, 1080), true);
        assert_eq!((m.x0, m.y0), (100, 40));
        assert_eq!((m.x, m.y), (724, 40));
    }

    #[test]
    fn metrics_rounding_ties_to_even() {
        // w0 = 2593, h0 = 1080: (2593 - 2592) / 2 = 0.5 -> printf rounds to even (0).
        // The ratio check still passes because 1080/2593 < 5/12.
        let m = ClientMetrics::from_size(2593, 1080, true);
        assert_eq!(m.blackbar_offset, 0);
        // w0 = 2595: 1.5 -> 2.
        let m = ClientMetrics::from_size(2595, 1080, true);
        assert_eq!(m.blackbar_offset, 2);
    }
}
