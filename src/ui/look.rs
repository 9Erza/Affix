// SPDX-License-Identifier: GPL-3.0-only
//! What painting needs: colours, fonts, and what each control shows. Painting
//! reads only this, so it may run while the window state is borrowed.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use windows::Win32::Foundation::{COLORREF, HWND, RECT, SIZE};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleDC, CreateDIBSection,
    CreateFontIndirectW, CreateSolidBrush, DEFAULT_CHARSET, DIB_RGB_COLORS, DRAW_TEXT_FORMAT,
    DT_CALCRECT, DT_EDITCONTROL, DT_NOPREFIX, DT_WORDBREAK, DeleteDC, DeleteObject, DrawTextW,
    FW_BOLD, FW_HEAVY, FW_NORMAL, GetDC, GetTextExtentPoint32W, GetTextFaceW, HBRUSH, HDC, HFONT,
    HGDIOBJ, ReleaseDC, SRCCOPY, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
};
use windows::Win32::UI::HiDpi::SystemParametersInfoForDpi;
use windows::Win32::UI::WindowsAndMessaging::{NONCLIENTMETRICSW, SPI_GETNONCLIENTMETRICS};

use crate::draw::{Area, Canvas, Icon};
use crate::layout::Dot;
use crate::status::Tone as StateTone;
use crate::theme::Palette;

/// A colour of the palette, chosen when painting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Ink {
    #[default]
    Text,
    Dim,
    Faint,
    Success,
    Warn,
    Danger,
}

impl Ink {
    pub(crate) fn of(tone: StateTone) -> Self {
        match tone {
            StateTone::Good => Self::Success,
            StateTone::Quiet => Self::Dim,
            StateTone::Off => Self::Faint,
            StateTone::Warning => Self::Warn,
            StateTone::Danger => Self::Danger,
        }
    }

    pub(crate) fn color(self, c: &Palette) -> COLORREF {
        match self {
            Self::Text => c.text,
            Self::Dim => c.dim,
            Self::Faint => c.faint,
            Self::Success => c.success,
            Self::Warn => c.warn,
            Self::Danger => c.danger,
        }
    }
}

/// How a control is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    /// Plain statics, drawn by Windows with our colours.
    Text,
    Dim,
    Heading,
    Title,
    Name,
    /// A static we draw: icon, strong words, then quiet ones.
    Rich,
    /// The same, as a button.
    RichButton,
    /// The icon of a program, or its first letter.
    ProgramIcon,
    /// The program's own logo.
    Logo,
    Button,
    Primary,
    Danger,
    /// A check box drawn as a switch, its words before it.
    Switch,
    /// A small outlined button.
    Chip,
    /// A check box drawn as a chip.
    Toggle,
    Segment,
    /// One logical processor; `first` and `last` thread of its core.
    Cell {
        first: bool,
        last: bool,
    },
    /// The name under a core; a click takes the whole core.
    CoreName,
    /// The heading of a block of cores, with a rule after it.
    Group,
    Dropdown,
    IconButton,
    /// "Settings" at the foot of the rules pane; `true` while shown.
    Nav(bool),
}

/// What a control shows besides its window text.
#[derive(Debug, Clone, Default)]
pub(crate) struct Mark {
    pub(crate) icon: Option<Icon>,
    pub(crate) tail: Option<Icon>,
    /// Drawn instead of the window text, which screen readers say.
    pub(crate) text: Option<String>,
    pub(crate) ink: Ink,
    /// Quiet words after the strong ones.
    pub(crate) rest: String,
    /// A coloured dot instead of an icon; `false` = hollow.
    pub(crate) dot: Option<bool>,
    /// The program whose icon is shown.
    pub(crate) path: Option<String>,
    /// Text on more than one line.
    pub(crate) wrap: bool,
    /// Held against the right edge.
    pub(crate) right: bool,
}

/// One row of a list box.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Row {
    pub(crate) main: String,
    pub(crate) detail: String,
    pub(crate) dim: bool,
    /// The program, for its icon; None = no icon at all.
    pub(crate) icon: Option<Option<String>>,
    /// The small core map of a rule.
    pub(crate) map: Vec<Dot>,
    pub(crate) state: Option<(Icon, Ink)>,
    /// What screen readers say besides `main`.
    pub(crate) spoken: String,
}

impl Row {
    pub(crate) fn line(main: &str) -> Self {
        Self {
            main: main.to_owned(),
            ..Self::default()
        }
    }

    pub(crate) fn spoken(&self) -> String {
        let more = if self.spoken.is_empty() {
            &self.detail
        } else {
            &self.spoken
        };
        format!("{} {more}", self.main)
    }
}

/// A box painted on the window background.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tone {
    /// The rules pane.
    Side,
    /// A separator.
    Line,
    Card,
    /// Holds the edit box.
    Field,
    Warning,
    /// The track of a segmented control.
    Track,
}

pub(crate) struct Fonts {
    pub(crate) normal: HFONT,
    pub(crate) bold: HFONT,
    pub(crate) small: HFONT,
    /// Core names and block headings.
    pub(crate) tiny: HFONT,
    pub(crate) cell: HFONT,
    pub(crate) title: HFONT,
    pub(crate) name: HFONT,
}

pub(crate) struct Look {
    pub(crate) palette: Palette,
    pub(crate) bg_brush: HBRUSH,
    pub(crate) side_brush: HBRUSH,
    pub(crate) surface_brush: HBRUSH,
    pub(crate) warn_brush: HBRUSH,
    pub(crate) dpi: u32,
    pub(crate) fonts: Fonts,
    pub(crate) kinds: RefCell<HashMap<u16, Kind>>,
    pub(crate) marks: RefCell<HashMap<u16, Mark>>,
    pub(crate) lists: RefCell<HashMap<u16, Vec<Row>>>,
    /// Boxes (physical pixels) painted on the background.
    pub(crate) frames: RefCell<Vec<(RECT, Tone)>>,
    /// Where each control starts, to know what is behind it.
    pub(crate) places: RefCell<HashMap<u16, (i32, i32)>>,
}

impl Look {
    pub(crate) fn new(palette: Palette, dpi: u32) -> Rc<Self> {
        let mut metrics = NONCLIENTMETRICSW {
            cbSize: size_of::<NONCLIENTMETRICSW>() as u32,
            ..Default::default()
        };
        // SAFETY: `metrics` is writable and its size is set.
        let _ = unsafe {
            SystemParametersInfoForDpi(
                SPI_GETNONCLIENTMETRICS.0,
                metrics.cbSize,
                Some((&raw mut metrics).cast()),
                0,
                dpi,
            )
        };
        let base = metrics.lfMessageFont;
        // `size` in logical pixels. Segoe UI Variable is the Windows 11 face;
        // without it the message font of the system is used.
        let font = |size: f32, weight: u32, face: &str| {
            let mut logical = windows::Win32::Graphics::Gdi::LOGFONTW {
                lfHeight: -((size * dpi as f32 / 96.0).round() as i32),
                lfWidth: 0,
                lfWeight: weight as i32,
                lfCharSet: DEFAULT_CHARSET,
                ..base
            };
            logical.lfFaceName = [0; 32];
            for (to, from) in logical.lfFaceName.iter_mut().zip(face.encode_utf16()) {
                *to = from;
            }
            // SAFETY: a complete structure.
            let made = unsafe { CreateFontIndirectW(&logical) };
            if has_face(made, face) {
                return made;
            }
            // SAFETY: created above and never selected.
            let _ = unsafe { DeleteObject(made.into()) };
            logical.lfFaceName = base.lfFaceName;
            // SAFETY: a complete structure.
            unsafe { CreateFontIndirectW(&logical) }
        };
        let (body, display) = ("Segoe UI Variable Text", "Segoe UI Variable Display");
        let small = "Segoe UI Variable Small";
        // SAFETY: plain colour values.
        let brush = |color: COLORREF| unsafe { CreateSolidBrush(color) };
        Rc::new(Self {
            palette,
            bg_brush: brush(palette.bg),
            side_brush: brush(palette.side),
            surface_brush: brush(palette.surface),
            warn_brush: brush(palette.warn_soft),
            dpi,
            fonts: Fonts {
                normal: font(13.0, FW_NORMAL.0, body),
                bold: font(13.0, FW_BOLD.0, body),
                small: font(12.0, FW_NORMAL.0, body),
                tiny: font(11.0, FW_BOLD.0, small),
                cell: font(13.0, FW_HEAVY.0, body),
                title: font(18.0, FW_BOLD.0, display),
                name: font(22.0, FW_BOLD.0, display),
            },
            kinds: RefCell::default(),
            marks: RefCell::default(),
            lists: RefCell::default(),
            frames: RefCell::default(),
            places: RefCell::default(),
        })
    }

    /// Forgets the controls of the page being replaced.
    pub(crate) fn clear(&self) {
        self.places.borrow_mut().clear();
        self.kinds.borrow_mut().clear();
        self.marks.borrow_mut().clear();
        self.lists.borrow_mut().clear();
        self.frames.borrow_mut().clear();
    }

    /// The box under the control `id`.
    pub(crate) fn under(&self, id: u16) -> Option<Tone> {
        let &(x, y) = self.places.borrow().get(&id)?;
        self.frames
            .borrow()
            .iter()
            .rev()
            .filter(|(_, tone)| *tone != Tone::Line)
            .find(|(r, _)| x >= r.left && x < r.right && y >= r.top && y < r.bottom)
            .map(|&(_, tone)| tone)
    }

    /// The colour behind the control `id`.
    pub(crate) fn behind(&self, id: u16) -> COLORREF {
        let c = &self.palette;
        match self.under(id) {
            Some(Tone::Side | Tone::Track) => c.side,
            Some(Tone::Card | Tone::Field) => c.surface,
            Some(Tone::Warning) => c.warn_soft,
            Some(Tone::Line) | None => c.bg,
        }
    }

    pub(crate) fn mark(&self, id: u16) -> Mark {
        self.marks.borrow().get(&id).cloned().unwrap_or_default()
    }

    pub(crate) fn px(&self, logical: i32) -> i32 {
        logical * self.dpi as i32 / 96
    }

    pub(crate) fn font(&self, kind: Kind) -> HFONT {
        match kind {
            Kind::Title => self.fonts.title,
            Kind::Name => self.fonts.name,
            Kind::Heading => self.fonts.bold,
            Kind::Dim => self.fonts.small,
            Kind::Group => self.fonts.tiny,
            _ => self.fonts.normal,
        }
    }

    /// Width of `text` in logical pixels.
    pub(crate) fn measure(&self, window: HWND, text: &str, font: HFONT) -> i32 {
        let text: Vec<u16> = text.encode_utf16().collect();
        let mut size = SIZE::default();
        // SAFETY: our window; the DC is released below, `size` is writable.
        unsafe {
            let dc = GetDC(Some(window));
            let old = SelectObject(dc, font.into());
            let _ = GetTextExtentPoint32W(dc, &text, &mut size);
            SelectObject(dc, old);
            ReleaseDC(Some(window), dc);
        }
        size.cx * 96 / self.dpi as i32 + 1
    }

    /// Height of `text` wrapped to `width` logical pixels.
    pub(crate) fn wrapped_height(&self, window: HWND, text: &str, width: i32, font: HFONT) -> i32 {
        let mut text: Vec<u16> = text.encode_utf16().collect();
        let mut rect = RECT {
            right: self.px(width),
            ..RECT::default()
        };
        // SAFETY: our window; the DC is released below, `rect` is writable.
        unsafe {
            let dc = GetDC(Some(window));
            let old = SelectObject(dc, font.into());
            let flags = DT_CALCRECT | DT_WORDBREAK | DT_EDITCONTROL | DT_NOPREFIX;
            DrawTextW(dc, &mut text, &mut rect, flags);
            SelectObject(dc, old);
            ReleaseDC(Some(window), dc);
        }
        rect.bottom * 96 / self.dpi as i32 + 2
    }
}

impl Drop for Look {
    fn drop(&mut self) {
        let brushes = [
            self.bg_brush,
            self.side_brush,
            self.surface_brush,
            self.warn_brush,
        ];
        let f = &self.fonts;
        let fonts = [f.normal, f.bold, f.small, f.tiny, f.cell, f.title, f.name];
        let objects = brushes
            .into_iter()
            .map(HGDIOBJ::from)
            .chain(fonts.into_iter().map(HGDIOBJ::from));
        for object in objects {
            // SAFETY: owned by this value and no longer selected anywhere.
            let _ = unsafe { DeleteObject(object) };
        }
    }
}

/// Whether Windows really gave `font` the face asked for.
fn has_face(font: HFONT, face: &str) -> bool {
    let mut name = [0u16; 32];
    // SAFETY: the screen DC is released below; the slice carries its length.
    let len = unsafe {
        let dc = GetDC(None);
        let old = SelectObject(dc, font.into());
        let len = GetTextFaceW(dc, Some(&mut name));
        SelectObject(dc, old);
        ReleaseDC(None, dc);
        len
    };
    let name = &name[..(len.max(1) as usize - 1).min(32)];
    String::from_utf16_lossy(name).eq_ignore_ascii_case(face)
}

/// `0x00RRGGBB`, as the pixel buffer wants it.
pub(crate) fn pixel(color: COLORREF) -> u32 {
    let v = color.0;
    ((v & 0xFF) << 16) | (v & 0xFF00) | ((v >> 16) & 0xFF)
}

/// Draws `rect` off screen and copies it to `dc` in one step: `shapes` fills
/// the pixels, then `words` writes on them. Both work from (0, 0).
pub(crate) fn buffered(
    dc: HDC,
    rect: &RECT,
    shapes: impl FnOnce(&mut Canvas, Area),
    words: impl FnOnce(HDC, RECT),
) {
    let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
    if w <= 0 || h <= 0 {
        return;
    }
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            // Negative: the first row is the top one.
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits = std::ptr::null_mut();
    // SAFETY: a complete header; `bits` is writable.
    let Ok(bitmap) =
        (unsafe { CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) })
    else {
        return;
    };
    let len = w as usize * h as usize;
    if !bits.is_null() {
        // SAFETY: a new 32-bit section holds exactly w × h pixels and lives
        // until `bitmap` is deleted below; GDI has not drawn on it yet.
        let pixels = unsafe { std::slice::from_raw_parts_mut(bits.cast::<u32>(), len) };
        let local = RECT {
            left: 0,
            top: 0,
            right: w,
            bottom: h,
        };
        if let Some(mut canvas) = Canvas::new(pixels, w as usize, h as usize) {
            shapes(&mut canvas, Area::new(0.0, 0.0, w as f32, h as f32));
        }
        // SAFETY: a memory DC created, used and deleted here.
        unsafe {
            let memory = CreateCompatibleDC(Some(dc));
            let old = SelectObject(memory, bitmap.into());
            words(memory, local);
            let _ = BitBlt(dc, rect.left, rect.top, w, h, Some(memory), 0, 0, SRCCOPY);
            SelectObject(memory, old);
            let _ = DeleteDC(memory);
        }
    }
    // SAFETY: no longer selected anywhere.
    let _ = unsafe { DeleteObject(bitmap.into()) };
}

pub(crate) fn text(
    dc: HDC,
    value: &str,
    mut rect: RECT,
    font: HFONT,
    color: COLORREF,
    flags: DRAW_TEXT_FORMAT,
) {
    // DrawTextW reads the pointer of an empty slice, which points nowhere.
    if value.is_empty() {
        return;
    }
    let mut value: Vec<u16> = value.encode_utf16().collect();
    // SAFETY: a valid DC; the buffer is not modified without DT_MODIFYSTRING.
    unsafe {
        let old = SelectObject(dc, font.into());
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, color);
        DrawTextW(dc, &mut value, &mut rect, flags | DT_NOPREFIX);
        SelectObject(dc, old);
    }
}
