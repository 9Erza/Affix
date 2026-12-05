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
    /// Theme follows Windows.
    Monitor,
    Sun,
    Moon,
    Link,
    Coffee,
    /// Source code.
    Branch,
    Globe,
    /// A small chip, struck out: "without E cores".
    NoECores,
    /// Two threads, the second one struck out: "without HT/SMT".
    NoSmt,
    /// Settings: two sliders.
    Sliders,
    Pause,
    Play,
    /// An arrow going back round.
    Restore,
    Power,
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
        let (hw, hh) = (
            (self.right - self.left) / 2.0,
            (self.bottom - self.top) / 2.0,
        );
        let r = radius.min(hw).min(hh).max(0.0);
        let qx = (x - (self.left + hw)).abs() - (hw - r);
        let qy = (y - (self.top + hh)).abs() - (hh - r);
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

    /// `icon` centred in `area`, drawn on a 24 × 24 grid.
    pub fn icon(&mut self, icon: Icon, area: Area, color: u32) {
        let side = (area.right - area.left).min(area.bottom - area.top);
        let unit = side / 24.0;
        let left = (area.left + area.right - side) / 2.0;
        let top = (area.top + area.bottom - side) / 2.0;
        let at = |x: f32, y: f32| (left + x * unit, top + y * unit);
        let boxed = |l: f32, t: f32, r: f32, b: f32| {
            let (a, z) = (at(l, t), at(r, b));
            Area::new(a.0, a.1, z.0, z.1)
        };
        let width = (1.7 * unit).max(1.0);
        let half = width / 2.0;
        let all = boxed(0.0, 0.0, 24.0, 24.0);
        let ring = |c: &mut Self, centre: (f32, f32), r: f32| {
            c.outline(
                Area::new(
                    centre.0 - r * unit - half,
                    centre.1 - r * unit - half,
                    centre.0 + r * unit + half,
                    centre.1 + r * unit + half,
                ),
                r * unit + half,
                width,
                color,
            );
        };
        let path = |c: &mut Self, points: &[(f32, f32)]| {
            let points: Vec<(f32, f32)> = points.iter().map(|&(x, y)| at(x, y)).collect();
            c.line(&points, width, color);
        };
        match icon {
            Icon::Monitor => {
                self.outline(boxed(3.0, 4.0, 21.0, 17.0), 2.5 * unit, width, color);
                path(self, &[(12.0, 17.0), (12.0, 20.0)]);
                path(self, &[(8.0, 20.0), (16.0, 20.0)]);
            }
            Icon::Sun => {
                ring(self, at(12.0, 12.0), 4.0);
                for n in 0..8 {
                    let (sin, cos) = (n as f32 * std::f32::consts::FRAC_PI_4).sin_cos();
                    let ray = |r: f32| (12.0 + cos * r, 12.0 + sin * r);
                    path(self, &[ray(7.5), ray(9.5)]);
                }
            }
            Icon::Moon => {
                // The outline of one disc with another taken out of it.
                let (a, b) = (at(12.0, 12.5), at(17.5, 7.0));
                let (ra, rb) = (8.5 * unit, 7.2 * unit);
                self.paint(all, color, |x, y| {
                    let outer = (x - a.0).hypot(y - a.1) - ra;
                    let bite = (x - b.0).hypot(y - b.1) - rb;
                    outer.max(-bite).abs() - half
                });
            }
            Icon::Link => {
                for (from, to) in [((6.8, 17.2), (9.8, 14.2)), ((14.2, 9.8), (17.2, 6.8))] {
                    let (a, b) = (at(from.0, from.1), at(to.0, to.1));
                    self.paint(all, color, |x, y| {
                        (segment(a, b, x, y) - 3.4 * unit).abs() - half
                    });
                }
                path(self, &[(9.6, 14.4), (14.4, 9.6)]);
            }
            Icon::Coffee => {
                // A wide mug, its handle and two wisps of steam.
                self.outline(boxed(3.5, 10.0, 17.0, 20.5), 4.5 * unit, width, color);
                path(
                    self,
                    &[
                        (16.8, 11.8),
                        (19.6, 12.0),
                        (20.6, 13.8),
                        (19.5, 15.8),
                        (16.6, 16.4),
                    ],
                );
                for x in [8.0, 12.5] {
                    path(self, &[(x, 7.4), (x - 0.7, 5.8), (x + 0.5, 4.2), (x, 2.8)]);
                }
            }
            Icon::Branch => {
                for (x, y) in [(7.0, 5.5), (7.0, 18.5), (17.0, 7.5)] {
                    ring(self, at(x, y), 2.3);
                }
                path(self, &[(7.0, 7.8), (7.0, 16.2)]);
                path(
                    self,
                    &[
                        (17.0, 9.8),
                        (16.4, 12.2),
                        (14.4, 13.6),
                        (10.0, 14.3),
                        (7.0, 16.2),
                    ],
                );
            }
            Icon::Globe => {
                ring(self, at(12.0, 12.0), 9.0);
                path(self, &[(3.0, 12.0), (21.0, 12.0)]);
                let meridian: Vec<(f32, f32)> = (0..=32)
                    .map(|n| {
                        let (sin, cos) = (n as f32 * std::f32::consts::TAU / 32.0).sin_cos();
                        (12.0 + cos * 4.0, 12.0 + sin * 9.0)
                    })
                    .collect();
                path(self, &meridian);
            }
            Icon::NoECores => {
                for (x, y) in [(4.0, 4.0), (13.0, 4.0), (4.0, 13.0)] {
                    self.outline(boxed(x, y, x + 7.0, y + 7.0), 1.5 * unit, width, color);
                }
                path(self, &[(14.0, 14.0), (20.0, 20.0)]);
                path(self, &[(20.0, 14.0), (14.0, 20.0)]);
            }
            Icon::NoSmt => {
                path(self, &[(7.0, 4.0), (7.0, 20.0)]);
                path(self, &[(16.0, 4.0), (16.0, 11.0)]);
                path(self, &[(13.0, 14.0), (19.0, 20.0)]);
                path(self, &[(19.0, 14.0), (13.0, 20.0)]);
            }
            Icon::Sliders => {
                for (y, knob) in [(7.0, 15.0), (17.0, 9.0)] {
                    path(self, &[(3.0, y), (knob - 3.0, y)]);
                    path(self, &[(knob + 3.0, y), (21.0, y)]);
                    ring(self, at(knob, y), 3.0);
                }
            }
            Icon::Pause => {
                for x in [8.5, 15.5] {
                    path(self, &[(x, 5.0), (x, 19.0)]);
                }
            }
            Icon::Play => path(self, &[(7.0, 4.5), (19.0, 12.0), (7.0, 19.5), (7.0, 4.5)]),
            Icon::Restore => {
                // Most of a circle, with an arrow head at the top left.
                let arc: Vec<(f32, f32)> = (0..=24)
                    .map(|n| {
                        let angle = (-145.0 + n as f32 * 12.5).to_radians();
                        (12.0 + angle.cos() * 8.5, 12.5 + angle.sin() * 8.5)
                    })
                    .collect();
                path(self, &arc);
                path(self, &[(4.0, 3.0), (5.0, 7.6), (9.6, 7.6)]);
            }
            Icon::Power => {
                let arc: Vec<(f32, f32)> = (0..=24)
                    .map(|n| {
                        let angle = (-55.0 + n as f32 * (290.0 / 24.0)).to_radians();
                        (12.0 + angle.cos() * 8.5, 13.0 + angle.sin() * 8.5)
                    })
                    .collect();
                path(self, &arc);
                path(self, &[(12.0, 3.0), (12.0, 11.0)]);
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
            Monitor, Sun, Moon, Link, Coffee, Branch, Globe, NoECores, NoSmt, Sliders, Pause, Play,
            Restore, Power,
        ] {
            let mut pixels = vec![0; 48 * 48];
            let mut canvas = Canvas::new(&mut pixels, 48, 48).unwrap();
            canvas.icon(icon, Area::new(0.0, 0.0, 48.0, 48.0), 0xFFFFFF);
            canvas.fill(Area::new(-90.0, -90.0, -50.0, -50.0), 4.0, 0xFF);
            canvas.disc((200.0, 200.0), 5.0, 0xFF);
            let lit = pixels.iter().filter(|&&p| p != 0).count();
            assert!(lit > 100 && lit < 48 * 48 / 2, "{icon:?}: {lit}");
        }
    }
}
