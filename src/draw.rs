// SPDX-License-Identifier: GPL-3.0-only
//! Anti-aliased shapes and icons on a pixel buffer. Pure code: no WinAPI, no
//! bitmaps in the program. Coordinates are physical pixels.
//!
//! Every shape is a signed distance (negative inside), so edges stay smooth at
//! any scale factor.

/// Pixels are `0x00RRGGBB`, row by row from the top.
pub struct Canvas<'a> {
    pixels: &'a mut [u32],
    width: usize,
    height: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Plus,
    ChevronDown,
    Trash,
    Info,
    Gear,
    Pause,
    Play,
    /// An arrow going back round.
    Restore,
    Power,
    Sliders,
    /// Applied.
    CheckCircle,
    /// Waiting for the program to start.
    DashedCircle,
    /// The rule is off.
    SlashCircle,
    /// Needs administrator, protected.
    Shield,
    /// Denied or failed.
    AlertCircle,
    /// Partly applied, warnings.
    Triangle,
    Check,
    Search,
    Folder,
    /// A running program.
    Window,
    Heart,
}

/// One stroke of an icon, on a 24 x 24 grid.
enum Stroke {
    /// Connected lines.
    Line(&'static [(f32, f32)]),
    /// Outline of a rounded box: left, top, right, bottom, radius.
    Box(f32, f32, f32, f32, f32),
    /// Part of a circle: centre, radius, from and to in degrees, clockwise
    /// from the right.
    Arc(f32, f32, f32, f32, f32),
}

use Stroke::{Arc, Box, Line};

const fn circle(x: f32, y: f32, r: f32) -> Stroke {
    Arc(x, y, r, 0.0, 360.0)
}

fn strokes(icon: Icon) -> &'static [Stroke] {
    match icon {
        Icon::Plus => &[
            Line(&[(12.0, 5.0), (12.0, 19.0)]),
            Line(&[(5.0, 12.0), (19.0, 12.0)]),
        ],
        Icon::ChevronDown => &[Line(&[(6.0, 9.0), (12.0, 15.0), (18.0, 9.0)])],
        Icon::Trash => &[
            Line(&[(4.0, 7.0), (20.0, 7.0)]),
            Line(&[(9.0, 7.0), (9.0, 4.0), (15.0, 4.0), (15.0, 7.0)]),
            Line(&[(6.0, 7.0), (7.0, 20.0), (17.0, 20.0), (18.0, 7.0)]),
            Line(&[(10.0, 11.0), (10.0, 16.0)]),
            Line(&[(14.0, 11.0), (14.0, 16.0)]),
        ],
        Icon::Info => &[
            const { circle(12.0, 12.0, 9.0) },
            Line(&[(12.0, 11.0), (12.0, 16.5)]),
            Line(&[(12.0, 7.6), (12.0, 7.7)]),
        ],
        Icon::Gear => &[
            const { circle(12.0, 12.0, 3.0) },
            const { circle(12.0, 12.0, 7.0) },
            Line(&[(12.0, 2.5), (12.0, 5.0)]),
            Line(&[(12.0, 19.0), (12.0, 21.5)]),
            Line(&[(2.5, 12.0), (5.0, 12.0)]),
            Line(&[(19.0, 12.0), (21.5, 12.0)]),
            Line(&[(5.3, 5.3), (7.0, 7.0)]),
            Line(&[(17.0, 17.0), (18.7, 18.7)]),
            Line(&[(18.7, 5.3), (17.0, 7.0)]),
            Line(&[(7.0, 17.0), (5.3, 18.7)]),
        ],
        Icon::Pause => &[
            Box(7.0, 5.0, 10.0, 19.0, 1.0),
            Box(14.0, 5.0, 17.0, 19.0, 1.0),
        ],
        Icon::Play => &[Line(&[(7.0, 4.5), (19.0, 12.0), (7.0, 19.5), (7.0, 4.5)])],
        Icon::Restore => &[
            Arc(12.0, 12.5, 8.5, -145.0, 155.0),
            Line(&[(4.0, 3.0), (5.0, 7.6), (9.6, 7.6)]),
        ],
        Icon::Power => &[
            Arc(12.0, 13.0, 8.5, -55.0, 235.0),
            Line(&[(12.0, 3.0), (12.0, 11.0)]),
        ],
        Icon::Sliders => &[
            Line(&[(3.0, 7.0), (12.0, 7.0)]),
            Line(&[(18.0, 7.0), (21.0, 7.0)]),
            const { circle(15.0, 7.0, 3.0) },
            Line(&[(3.0, 17.0), (6.0, 17.0)]),
            Line(&[(12.0, 17.0), (21.0, 17.0)]),
            const { circle(9.0, 17.0, 3.0) },
        ],
        Icon::CheckCircle => &[
            const { circle(12.0, 12.0, 9.0) },
            Line(&[(8.0, 12.2), (11.0, 15.0), (16.0, 9.5)]),
        ],
        Icon::DashedCircle => &[
            Arc(12.0, 12.0, 9.0, -12.0, 12.0),
            Arc(12.0, 12.0, 9.0, 33.0, 57.0),
            Arc(12.0, 12.0, 9.0, 78.0, 102.0),
            Arc(12.0, 12.0, 9.0, 123.0, 147.0),
            Arc(12.0, 12.0, 9.0, 168.0, 192.0),
            Arc(12.0, 12.0, 9.0, 213.0, 237.0),
            Arc(12.0, 12.0, 9.0, 258.0, 282.0),
            Arc(12.0, 12.0, 9.0, 303.0, 327.0),
        ],
        Icon::SlashCircle => &[
            const { circle(12.0, 12.0, 9.0) },
            Line(&[(9.0, 15.0), (15.0, 9.0)]),
        ],
        Icon::Shield => &[
            Line(&[
                (12.0, 3.0),
                (19.5, 6.0),
                (19.5, 12.0),
                (17.0, 17.5),
                (12.0, 21.0),
                (7.0, 17.5),
                (4.5, 12.0),
                (4.5, 6.0),
                (12.0, 3.0),
            ]),
            Line(&[(12.0, 8.0), (12.0, 12.5)]),
            Line(&[(12.0, 16.0), (12.0, 16.1)]),
        ],
        Icon::AlertCircle => &[
            const { circle(12.0, 12.0, 9.0) },
            Line(&[(12.0, 7.5), (12.0, 12.5)]),
            Line(&[(12.0, 16.2), (12.0, 16.3)]),
        ],
        Icon::Triangle => &[
            Line(&[(12.0, 4.0), (21.5, 20.0), (2.5, 20.0), (12.0, 4.0)]),
            Line(&[(12.0, 10.0), (12.0, 14.0)]),
            Line(&[(12.0, 17.0), (12.0, 17.1)]),
        ],
        Icon::Check => &[Line(&[(5.0, 12.5), (10.0, 17.0), (19.0, 7.0)])],
        Icon::Search => &[
            const { circle(11.0, 11.0, 7.0) },
            Line(&[(16.2, 16.2), (20.5, 20.5)]),
        ],
        Icon::Folder => &[Line(&[
            (3.0, 18.5),
            (3.0, 5.5),
            (9.0, 5.5),
            (11.5, 8.0),
            (20.0, 8.0),
            (20.0, 11.0),
            (6.5, 11.0),
            (3.0, 18.5),
            (18.0, 18.5),
            (21.5, 11.0),
            (20.0, 11.0),
        ])],
        Icon::Window => &[
            Box(3.0, 4.0, 21.0, 20.0, 2.5),
            Line(&[(3.0, 9.0), (21.0, 9.0)]),
            Line(&[(7.0, 6.5), (7.1, 6.5)]),
        ],
        Icon::Heart => &[Line(&[
            (12.0, 20.0),
            (4.5, 12.5),
            (3.5, 10.0),
            (3.8, 7.5),
            (5.5, 5.4),
            (8.0, 4.8),
            (10.3, 5.6),
            (12.0, 7.6),
            (13.7, 5.6),
            (16.0, 4.8),
            (18.5, 5.4),
            (20.2, 7.5),
            (20.5, 10.0),
            (19.5, 12.5),
            (12.0, 20.0),
        ])],
    }
}

/// A rectangle given by its edges.
#[derive(Debug, Clone, Copy)]
pub struct Area {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl Area {
    pub fn new(left: f32, top: f32, right: f32, bottom: f32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    pub fn inset(self, by: f32) -> Self {
        Self::new(
            self.left + by,
            self.top + by,
            self.right - by,
            self.bottom - by,
        )
    }

    /// Distance to the edge of the rectangle with corners of `radius`.
    fn rounded(self, radius: f32, x: f32, y: f32) -> f32 {
        self.cornered([radius; 4], x, y)
    }

    /// The same with a radius per corner: top left, top right, bottom right,
    /// bottom left.
    fn cornered(self, [tl, tr, br, bl]: [f32; 4], x: f32, y: f32) -> f32 {
        let (hw, hh) = (
            (self.right - self.left) / 2.0,
            (self.bottom - self.top) / 2.0,
        );
        let (dx, dy) = (x - (self.left + hw), y - (self.top + hh));
        let radius = match (dx < 0.0, dy < 0.0) {
            (true, true) => tl,
            (false, true) => tr,
            (false, false) => br,
            (true, false) => bl,
        };
        let r = radius.min(hw).min(hh).max(0.0);
        let qx = dx.abs() - (hw - r);
        let qy = dy.abs() - (hh - r);
        qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r
    }
}

fn segment(a: (f32, f32), b: (f32, f32), x: f32, y: f32) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let length = dx * dx + dy * dy;
    let t = if length > 0.0 {
        (((x - a.0) * dx + (y - a.1) * dy) / length).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (x - a.0 - t * dx).hypot(y - a.1 - t * dy)
}

fn blend(under: u32, over: u32, alpha: f32) -> u32 {
    let channel = |shift: u32| {
        let a = ((under >> shift) & 0xFF) as f32;
        let b = ((over >> shift) & 0xFF) as f32;
        ((a + (b - a) * alpha).round() as u32) << shift
    };
    channel(16) | channel(8) | channel(0)
}

impl<'a> Canvas<'a> {
    /// None when the buffer is not `width` × `height`.
    pub fn new(pixels: &'a mut [u32], width: usize, height: usize) -> Option<Self> {
        (pixels.len() == width * height).then_some(Self {
            pixels,
            width,
            height,
        })
    }

    pub fn clear(&mut self, color: u32) {
        self.pixels.fill(color);
    }

    /// Paints `color` where `distance` is negative, looking only inside `bounds`.
    fn paint(&mut self, bounds: Area, color: u32, distance: impl Fn(f32, f32) -> f32) {
        let clamp = |v: f32, max: usize| (v.max(0.0) as usize).min(max);
        let columns = clamp(bounds.left - 1.0, self.width)..clamp(bounds.right + 2.0, self.width);
        let rows = clamp(bounds.top - 1.0, self.height)..clamp(bounds.bottom + 2.0, self.height);
        for y in rows {
            for x in columns.clone() {
                let alpha = (0.5 - distance(x as f32 + 0.5, y as f32 + 0.5)).clamp(0.0, 1.0);
                if alpha > 0.0
                    && let Some(pixel) = self.pixels.get_mut(y * self.width + x)
                {
                    *pixel = blend(*pixel, color, alpha);
                }
            }
        }
    }

    pub fn fill(&mut self, area: Area, radius: f32, color: u32) {
        self.paint(area, color, |x, y| area.rounded(radius, x, y));
    }

    /// A border of `width` inside the rounded rectangle.
    pub fn outline(&mut self, area: Area, radius: f32, width: f32, color: u32) {
        self.paint(area, color, |x, y| {
            let d = area.rounded(radius, x, y);
            d.max(-d - width)
        });
    }

    /// Fill and border of a rectangle with its own radius at each corner.
    pub fn capsule(&mut self, area: Area, radii: [f32; 4], fill: u32, border: Option<(f32, u32)>) {
        self.paint(area, fill, |x, y| area.cornered(radii, x, y));
        if let Some((width, color)) = border {
            self.paint(area, color, |x, y| {
                let d = area.cornered(radii, x, y);
                d.max(-d - width)
            });
        }
    }

    pub fn disc(&mut self, (cx, cy): (f32, f32), radius: f32, color: u32) {
        self.fill(
            Area::new(cx - radius, cy - radius, cx + radius, cy + radius),
            radius,
            color,
        );
    }

    /// Connected lines with round ends.
    pub fn line(&mut self, points: &[(f32, f32)], width: f32, color: u32) {
        let half = width / 2.0;
        let Some(&first) = points.first() else { return };
        let mut bounds = Area::new(first.0, first.1, first.0, first.1);
        for &(x, y) in points {
            bounds.left = bounds.left.min(x - half);
            bounds.top = bounds.top.min(y - half);
            bounds.right = bounds.right.max(x + half);
            bounds.bottom = bounds.bottom.max(y + half);
        }
        // One distance for the whole path: joints are not painted twice.
        self.paint(bounds, color, |x, y| {
            points
                .windows(2)
                .map(|p| segment(p[0], p[1], x, y))
                .fold(f32::MAX, f32::min)
                - half
        });
    }

    /// `icon` centred in `area`, drawn on a 24 x 24 grid.
    pub fn icon(&mut self, icon: Icon, area: Area, color: u32) {
        let side = (area.right - area.left).min(area.bottom - area.top);
        let unit = side / 24.0;
        let left = (area.left + area.right - side) / 2.0;
        let top = (area.top + area.bottom - side) / 2.0;
        let at = |x: f32, y: f32| (left + x * unit, top + y * unit);
        let width = (1.7 * unit).max(1.0);
        for stroke in strokes(icon) {
            match *stroke {
                Line(points) => {
                    let points: Vec<(f32, f32)> = points.iter().map(|&(x, y)| at(x, y)).collect();
                    self.line(&points, width, color);
                }
                Box(l, t, r, b, radius) => {
                    let (a, z) = (at(l, t), at(r, b));
                    let area = Area::new(a.0, a.1, z.0, z.1);
                    self.outline(area, radius * unit, width, color);
                }
                Arc(x, y, r, from, to) => {
                    let steps = ((to - from) / 12.0).ceil().max(2.0) as usize;
                    let points: Vec<(f32, f32)> = (0..=steps)
                        .map(|n| {
                            let angle = (from + (to - from) * n as f32 / steps as f32).to_radians();
                            at(x + angle.cos() * r, y + angle.sin() * r)
                        })
                        .collect();
                    self.line(&points, width, color);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_must_match() {
        let mut pixels = vec![0; 8];
        assert!(Canvas::new(&mut pixels, 3, 3).is_none());
    }

    #[test]
    fn rounded_fill_leaves_corners_and_smooths_edges() {
        let mut pixels = vec![0; 20 * 20];
        let mut canvas = Canvas::new(&mut pixels, 20, 20).unwrap();
        canvas.fill(Area::new(0.0, 0.0, 20.0, 20.0), 8.0, 0xFFFFFF);
        assert_eq!(pixels[0], 0);
        assert_eq!(pixels[10 * 20 + 10], 0xFFFFFF);
        assert!(pixels.iter().any(|&p| p != 0 && p != 0xFFFFFF));
    }

    #[test]
    fn each_corner_has_its_own_radius() {
        let mut pixels = vec![0; 20 * 20];
        let mut canvas = Canvas::new(&mut pixels, 20, 20).unwrap();
        let area = Area::new(0.0, 0.0, 20.0, 20.0);
        canvas.capsule(area, [8.0, 8.0, 0.0, 0.0], 0xFFFFFF, None);
        assert_eq!((pixels[0], pixels[19 * 20]), (0, 0xFFFFFF));
    }

    #[test]
    fn outline_is_hollow() {
        let mut pixels = vec![0; 20 * 20];
        let mut canvas = Canvas::new(&mut pixels, 20, 20).unwrap();
        canvas.outline(Area::new(2.0, 2.0, 18.0, 18.0), 4.0, 2.0, 0xFF0000);
        assert_eq!(pixels[10 * 20 + 10], 0);
        assert_eq!(pixels[10 * 20 + 2], 0xFF0000);
    }

    #[test]
    fn every_icon_draws_and_shapes_may_leave_the_buffer() {
        use Icon::*;
        for icon in [
            Plus,
            ChevronDown,
            Trash,
            Info,
            Gear,
            Pause,
            Play,
            Restore,
            Power,
            Sliders,
            CheckCircle,
            DashedCircle,
            SlashCircle,
            Shield,
            AlertCircle,
            Triangle,
            Check,
            Search,
            Folder,
            Window,
            Heart,
        ] {
            let mut pixels = vec![0; 48 * 48];
            let mut canvas = Canvas::new(&mut pixels, 48, 48).unwrap();
            canvas.icon(icon, Area::new(0.0, 0.0, 48.0, 48.0), 0xFFFFFF);
            canvas.fill(Area::new(-90.0, -90.0, -50.0, -50.0), 4.0, 0xFF);
            canvas.disc((200.0, 200.0), 5.0, 0xFF);
            let lit = pixels.iter().filter(|&&p| p != 0).count();
            assert!(lit > 60 && lit < 48 * 48 / 2, "{icon:?}: {lit}");
        }
    }
}
