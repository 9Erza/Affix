// SPDX-License-Identifier: GPL-3.0-only
//! The "Dok" mark without its tile, for the tray: a program with a socket and
//! one core docked in it. Hand fitted to whole pixels. Pure code.
//!
//! The same geometry, on a tile, is in `tools/make_icon.py`.

use crate::draw::{Area, Canvas};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayState {
    Active,
    /// Grey, the core hollow.
    Paused,
    /// The core becomes "!".
    Error,
}

/// (size, body, core, socket corner, body radius, core radius).
type Fit = (u32, [f32; 4], [f32; 4], [f32; 2], f32, f32);

const FITS: [Fit; 4] = [
    (
        16,
        [1.0, 2.0, 14.0, 15.0],
        [9.0, 1.0, 15.0, 7.0],
        [8.0, 8.0],
        3.0,
        1.5,
    ),
    (
        20,
        [1.0, 3.0, 17.0, 19.0],
        [12.0, 1.0, 19.0, 8.0],
        [11.0, 9.0],
        4.0,
        2.0,
    ),
    (
        24,
        [2.0, 4.0, 20.0, 22.0],
        [14.0, 2.0, 22.0, 10.0],
        [12.0, 12.0],
        5.0,
        2.5,
    ),
    (
        32,
        [2.0, 5.0, 27.0, 30.0],
        [19.0, 2.0, 30.0, 13.0],
        [17.0, 15.0],
        6.0,
        3.0,
    ),
];

/// Body and core on a dark or a light taskbar, and both when paused.
fn colors(state: TrayState, light: bool) -> (u32, u32) {
    let body = if light { 0x2A231E } else { 0xF5EEE2 };
    match state {
        TrayState::Active => (body, if light { 0xD45F1F } else { 0xF59A5C }),
        TrayState::Paused => {
            let grey = if light { 0x9A948E } else { 0x8A8580 };
            (grey, grey)
        }
        TrayState::Error => (body, if light { 0xCD2B31 } else { 0xFF6B6E }),
    }
}

/// How much of each pixel a shape covers, 0 to 255.
fn coverage(size: u32, paint: impl FnOnce(&mut Canvas)) -> Vec<u32> {
    let side = size as usize;
    let mut pixels = vec![0; side * side];
    if let Some(mut canvas) = Canvas::new(&mut pixels, side, side) {
        paint(&mut canvas);
    }
    pixels.iter().map(|p| p & 0xFF).collect()
}

/// `size` x `size` pixels as `0xAARRGGBB`, top row first.
pub fn render(size: u32, state: TrayState, light: bool) -> Vec<u32> {
    let (base, body, core, socket, body_radius, core_radius) = FITS
        .into_iter()
        .rev()
        .find(|f| f.0 <= size)
        .unwrap_or(FITS[0]);
    let scale = size as f32 / base as f32;
    let area = |[l, t, r, b]: [f32; 4]| Area::new(l * scale, t * scale, r * scale, b * scale);
    let (body, core) = (area(body), area(core));
    let (body_radius, core_radius) = (body_radius * scale, core_radius * scale);

    let mut shape = coverage(size, |c| c.fill(body, body_radius, 0xFF));
    // The socket: cut the top right corner, with a rounded inner corner.
    let notch = Area::new(
        socket[0] * scale,
        -body_radius,
        size as f32 * 2.0,
        socket[1] * scale,
    );
    let cut = coverage(size, |c| c.fill(notch, core_radius, 0xFF));
    for (pixel, cut) in shape.iter_mut().zip(cut) {
        *pixel = (*pixel).min(255 - cut);
    }

    let dock = coverage(size, |c| match state {
        TrayState::Active => c.fill(core, core_radius, 0xFF),
        TrayState::Paused => {
            let width = (1.5 * scale).max(1.0);
            c.outline(core, core_radius, width, 0xFF);
        }
        TrayState::Error => {
            let middle = (core.left + core.right) / 2.0;
            let half = ((core.right - core.left) / 5.0).max(1.0);
            let tall = core.bottom - core.top;
            let stem = Area::new(
                middle - half,
                core.top,
                middle + half,
                core.top + tall * 0.6,
            );
            c.fill(stem, half / 2.0, 0xFF);
            let dot = Area::new(
                middle - half,
                core.bottom - half * 2.0,
                middle + half,
                core.bottom,
            );
            c.fill(dot, half / 2.0, 0xFF);
        }
    });

    let (body_color, core_color) = colors(state, light);
    shape
        .into_iter()
        .zip(dock)
        .map(|(body, core)| {
            let (alpha, color) = if core > body {
                (core, core_color)
            } else {
                (body, body_color)
            };
            alpha << 24 | color
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(pixels: &[u32], size: u32, x: u32, y: u32) -> u32 {
        pixels[(y * size + x) as usize]
    }

    #[test]
    fn the_core_sits_in_the_socket_with_a_gap() {
        let icon = render(16, TrayState::Active, false);
        assert_eq!(at(&icon, 16, 4, 8), 0xFFF5_EEE2);
        assert_eq!(at(&icon, 16, 12, 4), 0xFFF5_9A5C);
        assert_eq!(at(&icon, 16, 8, 4) >> 24, 0, "gap");
        assert_eq!(at(&icon, 16, 0, 0) >> 24, 0);
    }

    #[test]
    fn states_differ_by_shape_not_only_colour() {
        for size in [16, 20, 24, 32, 40] {
            let alpha =
                |state| -> Vec<u32> { render(size, state, true).iter().map(|p| p >> 24).collect() };
            let (active, paused, error) = (
                alpha(TrayState::Active),
                alpha(TrayState::Paused),
                alpha(TrayState::Error),
            );
            assert!(
                active != paused && active != error && paused != error,
                "{size}"
            );
        }
    }
}
