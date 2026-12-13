// SPDX-License-Identifier: GPL-3.0-only
//! Program icons, read from the `.exe` itself. Asked for while painting and
//! read afterwards, so no paint waits for a disk. `PrivateExtractIconsW` reads
//! the file as data: no shell extension is loaded, which matters for the
//! administrator copy.

use std::cell::RefCell;
use std::collections::HashMap;

use windows::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, HICON, LR_DEFAULTCOLOR, PrivateExtractIconsW,
};

/// More than any window shows; past it the cache starts over.
const LIMIT: usize = 128;

type Key = (String, i32);

#[derive(Default)]
struct Cache {
    /// None = the file has no icon.
    known: HashMap<Key, Option<isize>>,
    wanted: Vec<Key>,
}

impl Cache {
    fn clear(&mut self) {
        for icon in self.known.drain().filter_map(|(_, icon)| icon) {
            // SAFETY: created by PrivateExtractIconsW and destroyed once.
            let _ = unsafe { DestroyIcon(HICON(icon as *mut _)) };
        }
        self.wanted.clear();
    }
}

thread_local! {
    static CACHE: RefCell<Cache> = RefCell::default();
}

/// The icon of `path` at `size` pixels, if it was read already; otherwise it
/// is queued for [`load`].
pub(super) fn get(path: &str, size: i32) -> Option<HICON> {
    CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        let key = (path.to_owned(), size);
        match cache.known.get(&key) {
            Some(icon) => icon.map(|i| HICON(i as *mut _)),
            None => {
                if !cache.wanted.contains(&key) {
                    cache.wanted.push(key);
                }
                None
            }
        }
    })
}

/// Whether [`load`] has anything to do.
pub(super) fn pending() -> bool {
    CACHE.with(|cache| !cache.borrow().wanted.is_empty())
}

/// Reads the queued icons. True when at least one was found.
pub(super) fn load() -> bool {
    let wanted = CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if cache.known.len() > LIMIT {
            cache.clear();
        }
        std::mem::take(&mut cache.wanted)
    });
    let mut found = false;
    for key in wanted {
        let icon = extract(&key.0, key.1);
        found |= icon.is_some();
        CACHE.with(|cache| cache.borrow_mut().known.insert(key, icon));
    }
    found
}

/// Releases every icon.
pub(super) fn clear() {
    CACHE.with(|cache| cache.borrow_mut().clear());
}

fn extract(path: &str, size: i32) -> Option<isize> {
    // A network path could block the window for a long time.
    if path.starts_with(r"\\") {
        return None;
    }
    let mut file = [0u16; 260];
    let wide: Vec<u16> = path.encode_utf16().collect();
    if wide.len() >= file.len() {
        return None;
    }
    file[..wide.len()].copy_from_slice(&wide);
    let mut icons = [HICON::default()];
    // SAFETY: a NUL-terminated path and room for the one icon asked for.
    let count = unsafe {
        PrivateExtractIconsW(
            &file,
            0,
            size,
            size,
            Some(&mut icons),
            None,
            LR_DEFAULTCOLOR.0,
        )
    };
    (count == 1 && !icons[0].is_invalid()).then_some(icons[0].0 as isize)
}
