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
use windows::core::{BOOL, w};

#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub dark: bool,
    /// High contrast: system colours, every box outlined.
    pub contrast: bool,
    pub window: COLORREF,
    /// Sidebar, cards, fields.
    pub surface: COLORREF,
    /// Buttons and processor cells.
    pub control: COLORREF,
    pub hover: COLORREF,
    pub pressed: COLORREF,
    /// The chosen row or segment.
    pub selected: COLORREF,
    pub on_selected: COLORREF,
    pub border: COLORREF,
    pub text: COLORREF,
    pub dim: COLORREF,
    pub accent: COLORREF,
    pub accent_hover: COLORREF,
    pub on_accent: COLORREF,
    pub warning: COLORREF,
    pub error: COLORREF,
}

const fn rgb(hex: u32) -> COLORREF {
    // COLORREF is 0x00BBGGRR.
    COLORREF(((hex & 0xFF) << 16) | (hex & 0xFF00) | (hex >> 16))
}

const LIGHT: Palette = Palette {
    dark: false,
    contrast: false,
    window: rgb(0xF5F6F8),
    surface: rgb(0xFFFFFF),
    control: rgb(0xE9EBEF),
    hover: rgb(0xDFE2E8),
    pressed: rgb(0xD2D6DE),
    selected: rgb(0xE5F2F0),
    on_selected: rgb(0x16181D),
    border: rgb(0xDADDE3),
    text: rgb(0x16181D),
    dim: rgb(0x626976),
    accent: rgb(0x0F6E66),
    accent_hover: rgb(0x0C5C55),
    on_accent: rgb(0xFFFFFF),
    warning: rgb(0x8A5300),
    error: rgb(0xB3261E),
};

const DARK: Palette = Palette {
    dark: true,
    contrast: false,
    window: rgb(0x151619),
    surface: rgb(0x1E2024),
    control: rgb(0x2B2E34),
    hover: rgb(0x353941),
    pressed: rgb(0x40444E),
    selected: rgb(0x1F3432),
    on_selected: rgb(0xECEEF1),
    border: rgb(0x32353C),
    text: rgb(0xECEEF1),
    dim: rgb(0x9BA1AD),
    accent: rgb(0x3CC8B4),
    accent_hover: rgb(0x5DD7C5),
    on_accent: rgb(0x05201D),
    warning: rgb(0xF0B455),
    error: rgb(0xFF8F86),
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
    Some(Palette {
        dark: false,
        contrast: true,
        window: sys(COLOR_WINDOW),
        surface: sys(COLOR_WINDOW),
        control: sys(COLOR_WINDOW),
        hover: sys(COLOR_3DFACE),
        pressed: sys(COLOR_3DFACE),
        selected: sys(COLOR_HIGHLIGHT),
        on_selected: sys(COLOR_HIGHLIGHTTEXT),
        border: sys(COLOR_BTNTEXT),
        text: sys(COLOR_WINDOWTEXT),
        dim: sys(COLOR_GRAYTEXT),
        accent: sys(COLOR_HIGHLIGHT),
        accent_hover: sys(COLOR_HIGHLIGHT),
        on_accent: sys(COLOR_HIGHLIGHTTEXT),
        warning: sys(COLOR_WINDOWTEXT),
        error: sys(COLOR_WINDOWTEXT),
    })
}

/// The "app mode" chosen in Windows Settings; light when it cannot be read.
fn windows_uses_dark() -> bool {
    let mut value = 1u32;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: `value` is writable and `size` is its byte length.
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut value).cast()),
            Some(&mut size),
        )
    };
    result.is_ok() && value == 0
}

/// `setting`: "light", "dark", anything else follows Windows.
pub fn palette(setting: &str) -> Palette {
    if let Some(palette) = high_contrast() {
        return palette;
    }
    let dark = match setting {
        "light" => false,
        "dark" => true,
        _ => windows_uses_dark(),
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
        [palette.window, palette.text]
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
