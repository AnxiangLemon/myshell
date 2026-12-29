//! All Direct2D and DirectWrite resources live on the window thread. A device
//! reset discards the target, never the workspace, scrollback, or child processes.
use std::cell::{OnceCell, RefCell};
use std::collections::HashMap;

use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::HDC;
use windows::core::{Interface, PCWSTR, Result, w};
use windows_numerics::Vector2;

use crate::layout::{Pt, Rect, pt, rect};
use crate::pty::wide;
use crate::theme::{Color, rgb};
use crate::workspace::{FONTS, Id};

mod ascii;
mod wallpaper;
pub use wallpaper::Wallpaper;

#[cfg(test)]
#[path = "canvas_tests.rs"]
mod tests;

fn color(value: Color, opacity: f32) -> D2D1_COLOR_F {
    let c = rgb(value);
    D2D1_COLOR_F {
        r: c.r as f32 / 255.,
        g: c.g as f32 / 255.,
        b: c.b as f32 / 255.,
        a: opacity,
    }
}

fn bounds(r: Rect) -> D2D_RECT_F {
    D2D_RECT_F {
        left: r.x,
        top: r.y,
        right: r.right(),
        bottom: r.bottom(),
    }
}

fn point(p: Pt) -> Vector2 {
    Vector2::new(p.x, p.y)
}

#[derive(PartialEq, Eq, Hash, Clone, Copy, Default)]
enum Align {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(PartialEq, Eq, Hash, Clone, Copy, Default)]
struct Font {
    size: u16,
    bold: bool,
    italic: bool,
    mono: Option<usize>,
    align: Align,
}

struct Label {
    text: Box<str>,
    style: Font,
    size: Pt,
    layout: IDWriteTextLayout,
}

/// The sidebar, title and working directory usually repeat in the same
/// order. Match by slot and all layout inputs, dropping hidden labels at
/// the end of the frame instead of accumulating every path ever displayed.
#[derive(Default)]
struct LabelCache {
    labels: Vec<Label>,
    used: usize,
}

#[derive(Clone, Copy, Hash, Eq, PartialEq)]
struct Glyph {
    c: char,
    marks: [Option<char>; 2],
    bold: bool,
    italic: bool,
    wide: bool,
}

impl Glyph {
    fn plain_ascii(&self) -> bool {
        self.c.is_ascii() && self.marks[0].is_none() && !self.bold && !self.italic && !self.wide
    }
}

/// Let a dense page keep its whole working set, within a hard memory cap.
/// Reclaim unused layouts between frames, never during a scan of the page.
#[derive(Default)]
struct GlyphCache {
    ascii: Vec<Option<IDWriteTextLayout>>,
    layouts: HashMap<Glyph, (IDWriteTextLayout, u64)>,
    frame: u64,
    used: usize,
}

impl GlyphCache {
    const WARM: usize = 1536;
    const LIMIT: usize = 4096;

    fn begin(&mut self) {
        // A sparse prompt can hit exclusively cached glyphs after a dense
        // page. Trim stale entries even then, but skip scans of a hot page.
        if self.layouts.len() > Self::WARM && self.used < self.layouts.len() {
            let mut excess = self.layouts.len() - Self::WARM;
            self.layouts.retain(|key, (_, seen)| {
                if excess == 0
                    || *seen == self.frame
                    || (key.c.is_ascii() && key.marks[0].is_none())
                {
                    return true;
                }
                excess -= 1;
                false
            });
        }
        self.frame = self.frame.wrapping_add(1);
        self.used = 0;
    }

    fn lookup(&mut self, key: &Glyph) -> Option<&IDWriteTextLayout> {
        if key.plain_ascii() {
            return self.ascii.get(key.c as usize)?.as_ref();
        }
        let (layout, seen) = self.layouts.get_mut(key)?;
        if *seen != self.frame {
            *seen = self.frame;
            self.used += 1;
        }
        Some(layout)
    }

    fn insert(&mut self, key: Glyph, layout: IDWriteTextLayout) {
        if key.plain_ascii() {
            self.ascii.resize_with(128, || None);
            self.ascii[key.c as usize] = Some(layout);
        } else if self.layouts.len() < Self::LIMIT {
            self.layouts.insert(key, (layout, self.frame));
            self.used += 1;
        }
    }
}

pub struct Snapshot {
    bitmap: ID2D1Bitmap,
    area: D2D_RECT_F,
}

pub struct Canvas {
    d2d: ID2D1RenderTarget,
    text: IDWriteFactory,
    brush: ID2D1SolidColorBrush,
    brush_color: std::cell::Cell<(Color, f32)>,
    formats: RefCell<HashMap<Font, IDWriteTextFormat>>,
    labels: RefCell<LabelCache>,
    glyphs: RefCell<GlyphCache>,
    ascii: OnceCell<Option<ascii::Typeface>>,
    wallpaper: Option<ID2D1Bitmap>,
    pub panes: Option<RefCell<HashMap<Id, crate::grid_view::PaneImage>>>,
    style: (usize, u16, f32),
    pub pixel: f32,
    pub font_width: f32,
}

impl Canvas {
    pub fn software_forced() -> bool {
        static FORCED: std::sync::LazyLock<bool> =
            std::sync::LazyLock::new(|| std::env::var_os("MYSHELL_SOFTWARE").is_some());
        *FORCED
    }

    pub fn new(hwnd: isize, pixels: (u32, u32, u32), software: bool) -> Result<Self> {
        let (width, height, dpi) = pixels;
        // SAFETY: Win32 owns the HWND for the lifetime of the target. The factories,
        // brushes and text formats are reference-counted COM objects on this thread.
        unsafe {
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let d2d = factory.CreateHwndRenderTarget(
                &D2D1_RENDER_TARGET_PROPERTIES {
                    r#type: if software || Self::software_forced() {
                        D2D1_RENDER_TARGET_TYPE_SOFTWARE
                    } else {
                        D2D1_RENDER_TARGET_TYPE_DEFAULT
                    },
                    dpiX: dpi as f32,
                    dpiY: dpi as f32,
                    ..Default::default()
                },
                &D2D1_HWND_RENDER_TARGET_PROPERTIES {
                    hwnd: HWND(hwnd as _),
                    pixelSize: D2D_SIZE_U {
                        width: width.max(1),
                        height: height.max(1),
                    },
                    presentOptions: D2D1_PRESENT_OPTIONS_IMMEDIATELY,
                },
            )?;
            Self::from_target(d2d.into(), dpi, Self::can_cache(width, height))
        }
    }

    /// WM_PRINTCLIENT supplies a temporary device context. Use the same scene
    /// even if the compositor has discarded the window's presentation buffer.
    pub fn for_print(dc: usize, width: u32, height: u32, dpi: u32) -> Result<Self> {
        // SAFETY: the temporary target is drawn and dropped within WM_PRINTCLIENT.
        unsafe {
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let target = factory.CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_IGNORE,
                },
                dpiX: dpi as f32,
                dpiY: dpi as f32,
                ..Default::default()
            })?;
            target.BindDC(
                HDC(dc as _),
                &RECT {
                    left: 0,
                    top: 0,
                    right: width as i32,
                    bottom: height as i32,
                },
            )?;
            Self::from_target(target.into(), dpi, false)
        }
    }

    fn can_cache(width: u32, height: u32) -> bool {
        // The visible panes tile one window. Cap their BGRA images at 32 MiB.
        width > 1 && height > 1 && u64::from(width) * u64::from(height) <= 8 * 1024 * 1024
    }

    fn from_target(d2d: ID2D1RenderTarget, dpi: u32, cache: bool) -> Result<Self> {
        unsafe {
            let text: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            d2d.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let brush = d2d.CreateSolidColorBrush(&color(0, 1.), None)?;
            Ok(Self {
                d2d,
                text,
                brush,
                brush_color: std::cell::Cell::new((0, 1.)),
                formats: RefCell::default(),
                labels: RefCell::default(),
                glyphs: RefCell::default(),
                ascii: OnceCell::new(),
                wallpaper: None,
                panes: cache.then(RefCell::default),
                style: (0, 0, 0.),
                pixel: 96. / dpi as f32,
                font_width: 9.,
            })
        }
    }

    pub fn resize(&mut self, width: u32, height: u32, dpi: u32) -> Result<()> {
        self.panes = Self::can_cache(width, height).then(RefCell::default);
        *self.labels.get_mut() = LabelCache::default();
        if width == 1 && height == 1 {
            *self.glyphs.get_mut() = GlyphCache::default();
            self.ascii.take();
        }
        self.pixel = 96. / dpi as f32;
        unsafe {
            self.d2d.SetDpi(dpi as f32, dpi as f32);
            self.d2d
                .cast::<ID2D1HwndRenderTarget>()?
                .Resize(&D2D_SIZE_U {
                    width: width.max(1),
                    height: height.max(1),
                })
        }
    }

    pub fn font_available(&self, font: usize) -> bool {
        // Keep the original workspace choices stable. Additional families
        // may not be installed on every machine running the portable build.
        if font < 2 {
            return true;
        }
        let family = wide(FONTS[font]);
        let mut collection = None;
        let mut exists = Default::default();
        unsafe {
            self.text
                .GetSystemFontCollection(&mut collection, false)
                .is_ok()
                && collection.is_some_and(|fonts| {
                    fonts
                        .FindFamilyName(PCWSTR(family.as_ptr()), &mut 0, &mut exists)
                        .is_ok()
                })
                && exists.as_bool()
        }
    }

    pub fn font_index(&self) -> usize {
        self.style.0
    }

    pub fn set_font(&mut self, font: usize, size: u16) {
        // Fall back to Consolas without overwriting the saved preference.
        let font = if font != self.style.0 && !self.font_available(font) {
            1
        } else {
            font
        };
        if self.style != (font, size, self.pixel) {
            self.style = (font, size, self.pixel);
            *self.glyphs.get_mut() = GlyphCache::default();
            self.ascii.take();
            if let Some(panes) = &mut self.panes {
                panes.get_mut().clear();
            }
            let style = Font {
                size,
                mono: Some(font),
                ..Font::default()
            };
            self.font_width = self.measure_style("0", style).max(size as f32 * 0.5);
        }
    }

    pub fn begin(&self, background: Color) {
        self.labels.borrow_mut().used = 0;
        self.glyphs.borrow_mut().begin();
        unsafe {
            self.d2d.BeginDraw();
            self.d2d.Clear(Some(&color(background, 1.)));
        }
    }

    pub fn end(&self) -> Result<()> {
        let result = unsafe { self.d2d.EndDraw(None, None) };
        let LabelCache { labels, used } = &mut *self.labels.borrow_mut();
        labels.truncate(*used);
        result
    }

    /// Copy before painting the scrollbar, tabs or overlays. CopyFromRenderTarget
    /// may flush the batch, so only do it for panes stable across two paints.
    pub fn capture(&self, r: Rect) -> Option<Snapshot> {
        // D2D's aliased clip can include the pixel *before* a half-pixel
        // boundary (e.g. the header at 125% DPI). Copy outwards, then replay
        // under the original clip so adjacent panes never overwrite each other.
        let target = unsafe { self.d2d.GetPixelSize() };
        let src = D2D_RECT_U {
            left: (r.x / self.pixel).floor() as u32,
            top: (r.y / self.pixel).floor() as u32,
            right: target.width.min((r.right() / self.pixel).ceil() as u32),
            bottom: target.height.min((r.bottom() / self.pixel).ceil() as u32),
        };
        let size = D2D_SIZE_U {
            width: src.right.checked_sub(src.left)?,
            height: src.bottom.checked_sub(src.top)?,
        };
        if size.width == 0 || size.height == 0 {
            return None;
        }
        // SAFETY: the bitmap and the source share a target and pixel format.
        // A failed copy leaves the original, directly drawn pane on screen.
        unsafe {
            let bitmap = self
                .d2d
                .CreateBitmap(
                    size,
                    None,
                    0,
                    &D2D1_BITMAP_PROPERTIES {
                        pixelFormat: self.d2d.GetPixelFormat(),
                        dpiX: 96. / self.pixel,
                        dpiY: 96. / self.pixel,
                    },
                )
                .ok()?;
            bitmap
                .CopyFromRenderTarget(None, &self.d2d, Some(&src))
                .ok()?;
            let area = D2D_RECT_F {
                left: src.left as f32 * self.pixel,
                top: src.top as f32 * self.pixel,
                right: src.right as f32 * self.pixel,
                bottom: src.bottom as f32 * self.pixel,
            };
            Some(Snapshot { bitmap, area })
        }
    }

    pub fn blit(&self, image: &Snapshot) {
        unsafe {
            self.d2d.DrawBitmap(
                &image.bitmap,
                Some(&image.area),
                1.,
                D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
                None,
            );
        }
    }

    fn ink(&self, tint: Color, opacity: f32) -> &ID2D1SolidColorBrush {
        if self.brush_color.get() != (tint, opacity) {
            self.brush_color.set((tint, opacity));
            unsafe {
                self.brush.SetColor(&color(tint, opacity));
            }
        }
        &self.brush
    }

    pub fn clip(&self, r: Rect) {
        unsafe {
            self.d2d
                .PushAxisAlignedClip(&bounds(r), D2D1_ANTIALIAS_MODE_ALIASED);
        }
    }

    pub fn unclip(&self) {
        unsafe {
            self.d2d.PopAxisAlignedClip();
        }
    }

    pub fn fill(&self, r: Rect, tint: Color) {
        if r.w > 0. && r.h > 0. {
            unsafe {
                self.d2d.FillRectangle(&bounds(r), self.ink(tint, 1.));
            }
        }
    }

    pub fn rounded(&self, r: Rect, radius: f32, tint: Color) {
        self.translucent(r, radius, tint, 1.);
    }

    pub fn translucent(&self, r: Rect, radius: f32, tint: Color, opacity: f32) {
        if r.w <= 0. || r.h <= 0. {
            return;
        }
        let shape = D2D1_ROUNDED_RECT {
            rect: bounds(r),
            radiusX: radius,
            radiusY: radius,
        };
        unsafe {
            self.d2d
                .FillRoundedRectangle(&shape, self.ink(tint, opacity));
        }
    }

    pub fn outline(&self, r: Rect, radius: f32, tint: Color, width: f32) {
        if r.w <= width || r.h <= width {
            return;
        }
        let shape = D2D1_ROUNDED_RECT {
            rect: bounds(r.inset(width / 2., width / 2.)),
            radiusX: radius,
            radiusY: radius,
        };
        unsafe {
            self.d2d
                .DrawRoundedRectangle(&shape, self.ink(tint, 1.), width, None);
        }
    }

    pub fn line(&self, a: Pt, b: Pt, tint: Color, width: f32) {
        unsafe {
            self.d2d
                .DrawLine(point(a), point(b), self.ink(tint, 1.), width, None);
        }
    }

    pub fn dot(&self, p: Pt, radius: f32, tint: Color) {
        let shape = D2D1_ELLIPSE {
            point: point(p),
            radiusX: radius,
            radiusY: radius,
        };
        unsafe {
            self.d2d.FillEllipse(&shape, self.ink(tint, 1.));
        }
    }

    pub fn circle(&self, p: Pt, radius: f32, tint: Color, width: f32) {
        let shape = D2D1_ELLIPSE {
            point: point(p),
            radiusX: radius,
            radiusY: radius,
        };
        unsafe {
            self.d2d
                .DrawEllipse(&shape, self.ink(tint, 1.), width, None);
        }
    }

    pub fn horizontal(&self, x: f32, y: f32, w: f32, tint: Color) {
        self.fill(
            rect(x, (y / self.pixel).round() * self.pixel, w, self.pixel),
            tint,
        );
    }

    pub fn vertical(&self, x: f32, y: f32, h: f32, tint: Color) {
        self.fill(
            rect((x / self.pixel).round() * self.pixel, y, self.pixel, h),
            tint,
        );
    }

    fn format(&self, style: Font) -> Result<IDWriteTextFormat> {
        if let Some(f) = self.formats.borrow().get(&style) {
            return Ok(f.clone());
        }
        let family = wide(style.mono.map_or("Segoe UI", |i| FONTS[i]));
        let weight = match (style.bold, style.mono) {
            (true, Some(_)) => DWRITE_FONT_WEIGHT_BOLD,
            (true, None) => DWRITE_FONT_WEIGHT_SEMI_BOLD,
            _ => DWRITE_FONT_WEIGHT_NORMAL,
        };
        let slant = if style.italic {
            DWRITE_FONT_STYLE_ITALIC
        } else {
            DWRITE_FONT_STYLE_NORMAL
        };
        let format = unsafe {
            let f = self.text.CreateTextFormat(
                PCWSTR(family.as_ptr()),
                None,
                weight,
                slant,
                DWRITE_FONT_STRETCH_NORMAL,
                style.size as f32,
                w!("zh-CN"),
            )?;
            f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            f.SetTextAlignment(match style.align {
                Align::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                Align::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
            })?;
            // Truncate UI labels (including URLs), never centered terminal cells.
            if style.mono.is_none() || style.align == Align::Left {
                let trim = DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    ..Default::default()
                };
                let ellipsis = self.text.CreateEllipsisTrimmingSign(&f)?;
                f.SetTrimming(&trim, &ellipsis)?;
            }
            f
        };
        self.formats.borrow_mut().insert(style, format.clone());
        Ok(format)
    }

    fn text_layout(&self, value: &str, style: Font, size: Pt) -> Result<IDWriteTextLayout> {
        let mut cache = self.labels.borrow_mut();
        let slot = cache.used;
        let keep = slot < 64 && value.len() <= 512;
        if keep {
            cache.used += 1;
            if let Some(old) = cache.labels.get(slot)
                && old.style == style
                && old.size == size
                && &*old.text == value
            {
                return Ok(old.layout.clone());
            }
        }
        let format = self.format(style)?;
        let chars: Vec<_> = value.encode_utf16().collect();
        let layout = unsafe {
            self.text
                .CreateTextLayout(&chars, &format, size.x, size.y)?
        };
        if keep {
            let entry = Label {
                text: value.into(),
                style,
                size,
                layout: layout.clone(),
            };
            if let Some(old) = cache.labels.get_mut(slot) {
                *old = entry;
            } else {
                cache.labels.push(entry);
            }
        }
        Ok(layout)
    }

    fn measure_style(&self, value: &str, style: Font) -> f32 {
        let mut metrics = DWRITE_TEXT_METRICS::default();
        if let Ok(layout) = self.text_layout(value, style, pt(32768., 200.)) {
            unsafe {
                let _ = layout.GetMetrics(&mut metrics);
            }
        }
        metrics.widthIncludingTrailingWhitespace
    }

    pub fn measure(&self, s: &str, size: u16) -> f32 {
        self.measure_style(
            s,
            Font {
                size,
                ..Font::default()
            },
        )
    }

    /// Hit-test the complete shaped line once. DirectWrite reports cluster
    /// boundaries in UTF-16 units, while the editor stores UTF-8 byte offsets.
    pub fn text_position(&self, value: &str, size: u16, x: f32) -> Result<usize> {
        if value.is_empty() {
            return Ok(0);
        }
        let layout = self.text_layout(
            value,
            Font {
                size,
                ..Font::default()
            },
            pt(32768., 200.),
        )?;
        let mut hit = DWRITE_HIT_TEST_METRICS::default();
        let mut trailing = Default::default();
        let mut inside = Default::default();
        unsafe {
            layout.HitTestPoint(x, 100., &mut trailing, &mut inside, &mut hit)?;
        }
        let offset = hit.textPosition + if trailing.as_bool() { hit.length } else { 0 };
        let mut units = 0;
        for (i, ch) in value.char_indices() {
            if units >= offset {
                return Ok(i);
            }
            units += ch.len_utf16() as u32;
        }
        Ok(value.len())
    }

    fn label(&self, r: Rect, s: &str, tint: Color, style: Font) {
        if r.w <= 0. || r.h <= 0. || s.is_empty() {
            return;
        }
        let Ok(layout) = self.text_layout(s, style, pt(r.w, r.h)) else {
            return;
        };
        unsafe {
            self.d2d.DrawTextLayout(
                point(pt(r.x, r.y)),
                &layout,
                self.ink(tint, 1.),
                D2D1_DRAW_TEXT_OPTIONS_CLIP | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
            );
        }
    }

    pub fn text(&self, r: Rect, s: &str, size: u16, tint: Color) {
        self.label(
            r,
            s,
            tint,
            Font {
                size,
                ..Font::default()
            },
        );
    }

    pub fn monospace(&self, r: Rect, s: &str, size: u16, tint: Color) {
        self.styled_mono(r, s, size, tint, false);
    }

    pub fn styled_mono(&self, r: Rect, s: &str, size: u16, tint: Color, bold: bool) {
        self.label(
            r,
            s,
            tint,
            Font {
                size,
                mono: Some(self.style.0),
                bold,
                ..Font::default()
            },
        );
    }

    pub fn mono_width(&self, size: u16) -> f32 {
        self.measure_mono("0", size)
    }

    pub fn measure_mono(&self, text: &str, size: u16) -> f32 {
        self.measure_style(
            text,
            Font {
                size,
                mono: Some(self.style.0),
                ..Font::default()
            },
        )
    }

    pub fn strong(&self, r: Rect, s: &str, size: u16, tint: Color) {
        self.label(
            r,
            s,
            tint,
            Font {
                size,
                bold: true,
                ..Font::default()
            },
        );
    }

    pub fn center(&self, r: Rect, s: &str, size: u16, tint: Color) {
        self.label(
            r,
            s,
            tint,
            Font {
                size,
                align: Align::Center,
                ..Font::default()
            },
        );
    }

    pub fn right(&self, r: Rect, s: &str, size: u16, tint: Color) {
        self.label(
            r,
            s,
            tint,
            Font {
                size,
                align: Align::Right,
                ..Font::default()
            },
        );
    }

    /// A cached DirectWrite layout keeps each cell centered even when a CJK
    /// fallback face has different metrics. Combining marks share a single layout.
    pub fn glyph(&self, r: Rect, cell: &alacritty_terminal::term::cell::Cell, tint: Color) {
        use alacritty_terminal::term::cell::Flags;
        let extra = cell.zerowidth().unwrap_or_default();
        let key = Glyph {
            c: cell.c,
            marks: [extra.first().copied(), extra.get(1).copied()],
            bold: cell.flags.contains(Flags::BOLD),
            italic: cell.flags.contains(Flags::ITALIC),
            wide: cell.flags.contains(Flags::WIDE_CHAR),
        };
        let origin = point(pt(r.x, r.y));
        let draw = |layout: &IDWriteTextLayout| unsafe {
            self.d2d.DrawTextLayout(
                origin,
                layout,
                self.ink(tint, 1.),
                D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
            );
        };
        // Short combining sequences can use the same fast path as plain text.
        // A longer cluster must never alias a layout for just its prefix.
        let cacheable = extra.len() <= key.marks.len();
        if cacheable && let Some(layout) = self.glyphs.borrow_mut().lookup(&key) {
            draw(layout);
            return;
        }
        let Ok(format) = self.format(Font {
            size: self.style.1,
            mono: Some(self.style.0),
            bold: key.bold,
            italic: key.italic,
            align: Align::Center,
        }) else {
            return;
        };
        let mut units = [0u16; 32];
        let mut len = 0;
        for c in std::iter::once(&cell.c).chain(extra) {
            if len + c.len_utf16() > units.len() {
                break;
            }
            len += c.encode_utf16(&mut units[len..]).len();
        }
        let layout = unsafe { self.text.CreateTextLayout(&units[..len], &format, r.w, r.h) };
        if let Ok(layout) = layout {
            // Tall fallback glyphs need breathing room above and below the
            // baseline in a compact grid. Leave a pixel on either side.
            let size = r.h - 2. * self.pixel;
            if size < self.style.1 as f32 {
                let range = DWRITE_TEXT_RANGE {
                    startPosition: 0,
                    length: len as u32,
                };
                unsafe {
                    let _ = layout.SetFontSize(size, range);
                }
            }
            draw(&layout);
            if cacheable {
                self.glyphs.borrow_mut().insert(key, layout);
            }
        }
    }
}
