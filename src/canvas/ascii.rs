//! Draw a row of ordinary monospace characters in one Direct2D call. The
//! individually centered layout remains authoritative for the baseline, for
//! fallback fonts and for cells that need shaping or decorations.
use std::mem::ManuallyDrop;

use alacritty_terminal::term::cell::Cell;

use super::*;

const MAX_RUN: usize = 128;

pub(super) struct Typeface {
    face: IDWriteFontFace,
    glyphs: [u16; 95],
    advances: [f32; MAX_RUN],
    size: f32,
    height: f32,
    offset: Pt,
}

impl Typeface {
    fn new(c: &Canvas, cell: Pt) -> Option<Self> {
        let size = (cell.y - 2. * c.pixel).min(c.style.1 as f32);
        // In small cells a fractional fitted em can round differently in
        // DrawGlyphRun and DrawTextLayout (e.g. 8 x 16 pixels at 150%).
        // Keep those cells on the same layout path as the cursor/selection.
        if (cell.y / c.pixel).round() <= 16. && size.fract() != 0. {
            return None;
        }
        let style = Font {
            size: c.style.1,
            mono: Some(c.style.0),
            align: Align::Center,
            ..Font::default()
        };
        let format = c.format(style).ok()?;
        let family = wide(FONTS[c.style.0]);
        let codes: [u32; 95] = std::array::from_fn(|i| i as u32 + 32);
        let mut glyphs = [0; 95];
        let mut metrics = [DWRITE_GLYPH_METRICS::default(); 95];
        let mut index = 0;
        let mut exists = Default::default();
        let mut line = [DWRITE_LINE_METRICS::default()];
        let mut layout_metrics = DWRITE_TEXT_METRICS::default();
        // SAFETY: all three glyph arrays have the same length, and every
        // interface returned by DirectWrite is owned by the UI thread.
        unsafe {
            let fonts = format.GetFontCollection().ok()?;
            fonts
                .FindFamilyName(PCWSTR(family.as_ptr()), &mut index, &mut exists)
                .ok()?;
            if !exists.as_bool() {
                return None;
            }
            let face = fonts
                .GetFontFamily(index)
                .ok()?
                .GetFirstMatchingFont(
                    format.GetFontWeight(),
                    format.GetFontStretch(),
                    format.GetFontStyle(),
                )
                .ok()?
                .CreateFontFace()
                .ok()?;
            face.GetGlyphIndices(codes.as_ptr(), codes.len() as u32, glyphs.as_mut_ptr())
                .ok()?;
            face.GetDesignGlyphMetrics(
                glyphs.as_ptr(),
                glyphs.len() as u32,
                metrics.as_mut_ptr(),
                false,
            )
            .ok()?;
            if glyphs.contains(&0)
                || metrics
                    .iter()
                    .any(|m| m.advanceWidth != metrics[0].advanceWidth)
            {
                return None;
            }
            // A single draw can blend adjacent antialiased edges together.
            // Keep glyphs reaching within half a device pixel of a cell
            // boundary on the independent path.
            let mut face_metrics = DWRITE_FONT_METRICS::default();
            face.GetMetrics(&mut face_metrics);
            let unit = size / face_metrics.designUnitsPerEm as f32;
            let pad = (cell.x - metrics[0].advanceWidth as f32 * unit) * 0.5;
            for (g, m) in glyphs.iter_mut().zip(metrics) {
                if pad + unit * (m.leftSideBearing.min(m.rightSideBearing) as f32) < 0.5 * c.pixel {
                    *g = 0;
                }
            }
            let layout = c
                .text
                .CreateTextLayout(&[b'0' as u16], &format, cell.x, cell.y)
                .ok()?;
            if size < style.size as f32 {
                layout
                    .SetFontSize(
                        size,
                        DWRITE_TEXT_RANGE {
                            startPosition: 0,
                            length: 1,
                        },
                    )
                    .ok()?;
            }
            layout.GetLineMetrics(Some(&mut line), &mut 0).ok()?;
            layout.GetMetrics(&mut layout_metrics).ok()?;
            Some(Self {
                face,
                glyphs,
                advances: [cell.x; MAX_RUN],
                size,
                height: cell.y,
                offset: pt(layout_metrics.left, layout_metrics.top + line[0].baseline),
            })
        }
    }
}

impl Canvas {
    /// Returns (columns advanced, non-space glyphs). A separator advances
    /// the pen but should not make a sparse pane look dense enough to cache.
    pub fn ascii_run(&self, r: Rect, cells: &[Cell], tint: Color) -> Option<(usize, usize)> {
        if cells.len() < 3 {
            return None;
        }
        let font = self
            .ascii
            .get_or_init(|| Typeface::new(self, pt(r.w, r.h)))
            .as_ref()?;
        if r.h != font.height || r.w != font.advances[0] {
            return None;
        }
        let mut indices = [0; MAX_RUN];
        let mut count = 0;
        let mut ink = 0;
        for (index, cell) in indices.iter_mut().zip(cells) {
            let separator = cell.c == ' '
                && cells
                    .get(count + 1)
                    .is_some_and(|next| next.c.is_ascii_graphic());
            if !(cell.c.is_ascii_graphic() || separator)
                || !cell.flags.is_empty()
                || cell.fg != cells[0].fg
                || cell.bg != cells[0].bg
                || cell.zerowidth().is_some()
            {
                break;
            }
            *index = font.glyphs[cell.c as usize - 32];
            if *index == 0 {
                break;
            }
            count += 1;
            ink += usize::from(!separator);
        }
        if count < 3 {
            return None;
        }
        let origin = point(pt(
            r.x + font.offset.x,
            ((r.y + font.offset.y) / self.pixel).round() * self.pixel,
        ));
        let brush = self.ink(tint, 1.);
        let mut run = DWRITE_GLYPH_RUN {
            fontFace: ManuallyDrop::new(Some(font.face.clone())),
            fontEmSize: font.size,
            glyphCount: count as u32,
            glyphIndices: indices.as_ptr(),
            glyphAdvances: font.advances.as_ptr(),
            ..Default::default()
        };
        // SAFETY: both arrays and the face remain alive for DrawGlyphRun.
        // windows-rs exposes the interface field as ManuallyDrop.
        unsafe {
            self.d2d
                .DrawGlyphRun(origin, &run, brush, DWRITE_MEASURING_MODE_NATURAL);
            ManuallyDrop::drop(&mut run.fontFace);
        }
        Some((count, ink))
    }
}
