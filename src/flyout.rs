// SPDX-License-Identifier: GPL-3.0-only
//! Where the tray menu goes and how the keyboard moves in it. Pure code.

/// A rectangle of the screen, in physical pixels.
#[derive(Debug, Clone, Copy)]
pub struct Bounds {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

/// Top left corner of a menu of `size` opened at `anchor`: up and to the right
/// of it when there is room, and always `gap` inside the work area. The anchor
/// of a tray icon lies on the taskbar, so this puts the menu next to it on any
/// edge of the screen.
pub fn place(anchor: (i32, i32), size: (i32, i32), work: Bounds, gap: i32) -> (i32, i32) {
    let ((x, y), (width, height)) = (anchor, size);
    let x = if x + width + gap <= work.right {
        x
    } else {
        x - width
    };
    let y = if y - height >= work.top + gap {
        y - height
    } else {
        y
    };
    // Not `clamp`: a menu larger than the work area keeps its top left inside.
    (
        x.min(work.right - width - gap).max(work.left + gap),
        y.min(work.bottom - height - gap).max(work.top + gap),
    )
}

/// Top left corner of a list of `size` dropped under `anchor`, kept inside the
/// work area.
pub fn below(anchor: (i32, i32), size: (i32, i32), work: Bounds, gap: i32) -> (i32, i32) {
    (
        anchor.0.min(work.right - size.0 - gap).max(work.left + gap),
        anchor.1.min(work.bottom - size.1 - gap).max(work.top + gap),
    )
}

/// The next item that can be chosen, going round; the first (or last) one when
/// none is highlighted. None when nothing can be chosen.
pub fn step(enabled: &[bool], current: Option<usize>, forward: bool) -> Option<usize> {
    let count = enabled.len();
    let start = match (current, forward) {
        (Some(at), true) => at + 1,
        (Some(at), false) => at + count.checked_sub(1)?,
        (None, true) => 0,
        (None, false) => count.checked_sub(1)?,
    };
    (0..count)
        .map(|n| {
            if forward {
                (start + n) % count
            } else {
                (start + count - n) % count
            }
        })
        .find(|&at| enabled[at])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dropped_list_stays_on_screen() {
        let work = Bounds {
            left: 0,
            top: 0,
            right: 800,
            bottom: 600,
        };
        assert_eq!(below((100, 100), (200, 100), work, 8), (100, 100));
        assert_eq!(below((790, 590), (200, 100), work, 8), (592, 492));
    }

    fn work(left: i32, top: i32, right: i32, bottom: i32) -> Bounds {
        Bounds {
            left,
            top,
            right: 1920 - right,
            bottom: 1080 - bottom,
        }
    }

    #[test]
    fn next_to_the_taskbar_on_every_edge() {
        let size = (240, 180);
        // Bottom, top, left and right taskbar, 48 px thick.
        let bottom = place((1700, 1056), size, work(0, 0, 0, 48), 8);
        assert_eq!(bottom, (1460, 844));
        let top = place((1700, 24), size, work(0, 48, 0, 0), 8);
        assert_eq!(top, (1460, 56));
        let left = place((24, 900), size, work(48, 0, 0, 0), 8);
        assert_eq!(left, (56, 720));
        let right = place((1896, 900), size, work(0, 0, 48, 0), 8);
        assert_eq!(right, (1624, 720));
    }

    #[test]
    fn opens_rightwards_when_there_is_room_and_stays_inside() {
        assert_eq!(
            place((600, 600), (240, 180), work(0, 0, 0, 0), 8),
            (600, 420)
        );
        // A second monitor to the left has negative coordinates.
        let second = Bounds {
            left: -1280,
            top: 0,
            right: 0,
            bottom: 984,
        };
        assert_eq!(place((-20, 1000), (240, 180), second, 8), (-260, 796));
        assert_eq!(place((5, 5), (4000, 3000), work(0, 0, 0, 0), 8), (8, 8));
    }

    #[test]
    fn keys_skip_what_cannot_be_chosen_and_go_round() {
        let enabled = [true, false, false, true];
        assert_eq!(step(&enabled, None, true), Some(0));
        assert_eq!(step(&enabled, None, false), Some(3));
        assert_eq!(step(&enabled, Some(0), true), Some(3));
        assert_eq!(step(&enabled, Some(3), true), Some(0));
        assert_eq!(step(&enabled, Some(0), false), Some(3));
        assert_eq!(step(&[false], None, true), None);
        assert_eq!(step(&[], None, false), None);
    }
}
