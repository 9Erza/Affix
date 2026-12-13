// SPDX-License-Identifier: GPL-3.0-only
//! Colours of the settings window: light, dark, or the system colours in high
//! contrast. Only documented calls; nothing from uxtheme.

use windows::Win32::Foundation::{COLORREF, HWND};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CAPTION_COLOR, DWMWA_COLOR_DEFAULT, DWMWA_TEXT_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE,
    DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    COLOR_3DFACE, COLOR_BTNTEXT, COLOR_GRAYTEXT, COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT,
    COLOR_WINDOW, COLOR_WINDOWTEXT, GetSysColor, SYS_COLOR_INDEX,
};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows::Win32::UI::WindowsAndMessaging::{
    SPI_GETHIGHCONTRAST, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
};
use windows::core::{BOOL, PCWSTR, w};

/// The A2 colours: warm erza.studio tones, one apricot accent.
#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub dark: bool,
    /// High contrast: system colours, every box outlined.
    pub contrast: bool,
    /// The editor.
    pub bg: COLORREF,
    /// The rules pane and the caption.
    pub side: COLORREF,
    /// Cards, fields, processor cells.
    pub surface: COLORREF,
    /// Hover, the active segment.
    pub raised: COLORREF,
    /// Separators.
    pub line: COLORREF,
    /// Outlines of controls.
    pub strong: COLORREF,
    pub text: COLORREF,
    pub dim: COLORREF,
    /// Core names.
    pub faint: COLORREF,
    pub accent: COLORREF,
    pub accent_hover: COLORREF,
    pub on_accent: COLORREF,
    /// Behind a chip that is on.
    pub soft: COLORREF,
    pub success: COLORREF,
    pub warn: COLORREF,
    pub warn_soft: COLORREF,
    pub danger: COLORREF,
}

const fn rgb(hex: u32) -> COLORREF {
    // COLORREF is 0x00BBGGRR.
    COLORREF(((hex & 0xFF) << 16) | (hex & 0xFF00) | (hex >> 16))
}

const LIGHT: Palette = Palette {
    dark: false,
    contrast: false,
    bg: rgb(0xFBF9F6),
    side: rgb(0xF1ECE5),
    surface: rgb(0xFFFFFF),
    raised: rgb(0xEFE9E1),
    line: rgb(0xE5DED3),
    strong: rgb(0xB5A999),
    text: rgb(0x1F1A15),
    dim: rgb(0x5C5348),
    faint: rgb(0x71675B),
    accent: rgb(0xA84E1B),
    accent_hover: rgb(0x8E4015),
    on_accent: rgb(0xFFFFFF),
    soft: rgb(0xF8E6D8),
    success: rgb(0x35702D),
    warn: rgb(0x7F5900),
    warn_soft: rgb(0xFBF0D4),
    danger: rgb(0xB3261E),
};

const DARK: Palette = Palette {
    dark: true,
    contrast: false,
    bg: rgb(0x171412),
    side: rgb(0x110F0D),
    surface: rgb(0x201C19),
    raised: rgb(0x2C2722),
    line: rgb(0x332E29),
    strong: rgb(0x5E554B),
    text: rgb(0xF5F0E7),
    dim: rgb(0xBCB2A4),
    faint: rgb(0x8E8477),
    accent: rgb(0xEFA774),
    accent_hover: rgb(0xF6BC93),
    on_accent: rgb(0x24130A),
    soft: rgb(0x3A2619),
    success: rgb(0xA8CF8E),
    warn: rgb(0xE9C46A),
    warn_soft: rgb(0x2E2616),
    danger: rgb(0xF4948B),
};

fn high_contrast() -> Option<Palette> {
    let mut info = HIGHCONTRASTW {
        cbSize: size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    // SAFETY: `info` is writable and its size is set.
    unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            info.cbSize,
            Some((&raw mut info).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    }
    .ok()?;
    if !info.dwFlags.contains(HCF_HIGHCONTRASTON) {
        return None;
    }
    // SAFETY: no pointers.
    let sys = |index: SYS_COLOR_INDEX| COLORREF(unsafe { GetSysColor(index) });
    let (window, text) = (sys(COLOR_WINDOW), sys(COLOR_WINDOWTEXT));
    let (selected, on_selected) = (sys(COLOR_HIGHLIGHT), sys(COLOR_HIGHLIGHTTEXT));
    let outline = sys(COLOR_BTNTEXT);
    Some(Palette {
        dark: false,
        contrast: true,
        bg: window,
        side: window,
        surface: window,
        raised: sys(COLOR_3DFACE),
        line: outline,
        strong: outline,
        text,
        dim: text,
        // Disabled controls have to look it.
        faint: sys(COLOR_GRAYTEXT),
        accent: selected,
        accent_hover: selected,
        on_accent: on_selected,
        soft: window,
        success: text,
        warn: text,
        warn_soft: window,
        danger: text,
    })
}

/// A light/dark switch of Windows Settings; light when it cannot be read.
fn windows_light(name: PCWSTR) -> bool {
    let mut value = 1u32;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: `value` is writable and `size` is its byte length.
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            name,
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut value).cast()),
            Some(&mut size),
        )
    };
    result.is_err() || value != 0
}

/// Whether the taskbar is light: it has its own switch.
pub fn taskbar_light() -> bool {
    match high_contrast() {
        // COLORREF is 0x00BBGGRR; the green channel stands for brightness.
        Some(palette) => (palette.bg.0 >> 8) & 0xFF > 0x7F,
        None => windows_light(w!("SystemUsesLightTheme")),
    }
}

/// `setting`: "light", "dark", anything else follows Windows.
pub fn palette(setting: &str) -> Palette {
    if let Some(palette) = high_contrast() {
        return palette;
    }
    let dark = match setting {
        "light" => false,
        "dark" => true,
        _ => !windows_light(w!("AppsUseLightTheme")),
    };
    if dark { DARK } else { LIGHT }
}

/// Dark or light title bar; on Windows 11 in the colours of the window.
pub fn title_bar(window: HWND, palette: &Palette) {
    let value = BOOL::from(palette.dark);
    // SAFETY: the attribute is a BOOL of the given size. Older Windows
    // refuses it and keeps the light title bar.
    let _ = unsafe {
        DwmSetWindowAttribute(
            window,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&raw const value).cast(),
            size_of::<BOOL>() as u32,
        )
    };
    let default = COLORREF(DWMWA_COLOR_DEFAULT);
    let colors = if palette.contrast {
        [default, default]
    } else {
        [palette.side, palette.text]
    };
    for (attribute, color) in [DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR]
        .into_iter()
        .zip(colors)
    {
        // SAFETY: the attribute is a COLORREF of the given size. Windows 10
        // refuses it and keeps its own colours.
        let _ = unsafe {
            DwmSetWindowAttribute(
                window,
                attribute,
                (&raw const color).cast(),
                size_of::<COLORREF>() as u32,
            )
        };
    }
}
