//! Grayscale GDI glyphs on a per-pixel alpha surface. A color key cannot represent
//! partially covered edge pixels and leaves a dark fringe even with outlines off.
use std::{cell::RefCell, collections::VecDeque, mem, ptr, rc::Rc, slice};
use windows_sys::Win32::Foundation::{COLORREF, HWND, POINT, RECT, SIZE};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::WindowsAndMessaging::{UpdateLayeredWindow, ULW_ALPHA};

use super::{normalize_anchor, OverlayRenderData};
use crate::config::{HudTextStyle, DEFAULT_OVERLAY_FONT};
use crate::win32_util::{color_to_colorref, rgb, to_wide};

pub(super) struct Surface {
    pub(super) dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u32,
    w: i32,
    h: i32,
}

impl Surface {
    pub(super) unsafe fn new(w: i32, h: i32) -> Option<Self> {
        if w <= 0 || h <= 0 || w.checked_mul(h)? > 32 * 1024 * 1024 { return None; }
        let mut info: BITMAPINFO = mem::zeroed();
        info.bmiHeader.biSize = mem::size_of::<BITMAPINFOHEADER>() as u32;
        info.bmiHeader.biWidth = w;
        info.bmiHeader.biHeight = -h; // top-down, tightly packed BGRA
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 32;
        let dc = CreateCompatibleDC(0);
        if dc == 0 { return None; }
        let mut bits = ptr::null_mut();
        let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, 0, 0);
        let old = if bitmap != 0 { SelectObject(dc, bitmap) } else { 0 };
        if old == 0 || bits.is_null() {
            DeleteDC(dc);
            DeleteObject(bitmap);
            return None;
        }
        Some(Self { dc, bitmap, old, bits: bits.cast(), w, h })
    }

    // Call only after flushing GDI writes; no DC operations while this slice is live.
    unsafe fn pixels(&mut self) -> &mut [u32] {
        slice::from_raw_parts_mut(self.bits, (self.w * self.h) as usize)
    }

    pub(super) unsafe fn begin_shapes(&mut self) {
        // GDI solid pens/brushes write 0x00RRGGBB. Mark untouched pixels in the
        // reserved byte, so even pure black remains a usable border color.
        self.pixels().fill(0x01000000);
    }

    pub(super) unsafe fn finish_shapes(&mut self) {
        GdiFlush();
        for p in self.pixels() {
            *p = if *p == 0x01000000 { 0 } else { *p | 0xff000000 };
        }
    }

    pub(super) unsafe fn present(&self, hwnd: HWND) -> bool {
        self.present_at(hwnd, ptr::null())
    }

    pub(super) unsafe fn present_at(&self, hwnd: HWND, destination: *const POINT) -> bool {
        let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0,
            SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
        let size = SIZE { cx: self.w, cy: self.h };
        let origin = POINT { x: 0, y: 0 };
        UpdateLayeredWindow(hwnd, 0, destination, &size, self.dc, &origin, 0, &blend, ULW_ALPHA) != 0
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}

const SAMPLE: i32 = 4;

struct Font {
    handle: HFONT,
    scale: i32,
    bold: bool,
    family: Vec<u16>,
    px: i32,
}

impl Font {
    unsafe fn new(face: &str, px: i32, bold: bool, sharp: bool) -> Self {
        let face = face.trim();
        let family = to_wide(if face.is_empty() { DEFAULT_OVERLAY_FONT } else { face });
        let weight = if bold { FW_BOLD } else { FW_NORMAL };
        let scale = if sharp { SAMPLE } else { 1 };
        let handle = CreateFontW(-px * scale, 0, 0, 0, weight as i32, 0, 0, 0, DEFAULT_CHARSET as u32,
            OUT_DEFAULT_PRECIS as u32, 0, ANTIALIASED_QUALITY as u32,
            (DEFAULT_PITCH | FF_DONTCARE) as u32, family.as_ptr());
        Self { handle, scale, bold, family, px }
    }
}

impl Drop for Font {
    fn drop(&mut self) { unsafe { DeleteObject(self.handle); } }
}

// Reduce only the glyph run, not the thumbnail or its background. Each output
// sample precedes the next unread block, so we can reuse the start of the DIB.
fn reduce_mask(pixels: &mut [u32], stride: usize) -> &mut [u32] {
    const N: usize = SAMPLE as usize;
    let pitch = stride * N;
    let rows = pixels.len() / (pitch * N);
    for y in 0..rows {
        for x in 0..stride {
            let mut sum = 0u32;
            let start = (y * pitch + x) * N;
            for dy in 0..N {
                let i = start + dy * pitch;
                // GDI draws white on black; all three color channels are equal.
                for &pixel in &pixels[i..i + N] { sum += pixel & 255; }
            }
            pixels[y * stride + x] = (sum + (N * N / 2) as u32) / (N * N) as u32;
        }
    }
    &mut pixels[..rows * stride]
}

// A mild S-curve restores contrast after area averaging. Regular weights need
// more mid-tone lift than bold. Never apply this to the outline or background.
const fn coverage_curve(lift: i32) -> [u8; 256] {
    let mut table = [0; 256];
    let mut a = 0;
    while a <= 255 {
        let raised = a + (lift * a * (255 - a) + 12750) / 25500;
        let value = (5 * raised - 128 + 2) / 4;
        table[a as usize] = if value < 0 { 0 } else if value > 255 { 255 } else { value as u8 };
        a += 1;
    }
    table
}

const BOLD_COVERAGE: [u8; 256] = coverage_curve(36);
const REGULAR_COVERAGE: [u8; 256] = coverage_curve(61);

// Source-over with an unassociated COLORREF and a premultiplied BGRA destination.
fn over(dst: u32, color: COLORREF, alpha: u8) -> u32 {
    let a = alpha as u32;
    let mix = |src: u32, bg: u32| ((src & 255) * a + (bg & 255) * (255 - a) + 127) / 255;
    (mix(255, dst >> 24) << 24) | (mix(color, dst >> 16) << 16)
        | (mix(color >> 8, dst >> 8) << 8) | mix(color >> 16, dst)
}

// One round dilation of the coverage mask, not repeated overpainting. Diagonal
// samples straddling the radius contribute only their fractional coverage.
fn outline(mask: &[u32], stride: usize, radius: i32) -> Vec<u8> {
    let mut stroke = vec![0; mask.len()];
    if radius == 0 { return stroke; }
    let mut disk = Vec::new();
    for dy in -radius..=radius {
        for dx in -radius..=radius {
            let dist = ((dx * dx + dy * dy) as f32).sqrt();
            let weight = ((radius as f32 + 1.0 - dist).clamp(0.0, 1.0) * 255.0).round() as u16;
            if weight > 0 { disk.push((dy * stride as i32 + dx, weight)); }
        }
    }
    // Only expand the measured glyph area; the padding belongs to the stroke.
    let pad = radius as usize;
    for y in pad..mask.len() / stride - pad {
        for i in (y * stride + pad)..((y + 1) * stride - pad) {
            let a = mask[i] as u8;
            if a == 0 { continue; }
            for &(delta, weight) in &disk {
                let j = (i as i32 + delta) as usize;
                stroke[j] = stroke[j].max(((a as u16 * weight + 127) / 255) as u8);
            }
        }
    }
    stroke
}

struct TextStyle<'a> {
    font: Font,
    edge: COLORREF,
    radius: i32,
    anchor: &'a str,
    offset: (i32, i32),
}

impl<'a> TextStyle<'a> {
    unsafe fn new(face: &str, pt: f64, bold: bool, sharp: bool, edge: COLORREF, radius: i32,
                  anchor: &'a str, (x, y): (i32, i32)) -> Self {
        Self {
            font: Font::new(face, (pt.clamp(8.0, 42.0) * 4.0 / 3.0).round() as i32, bold, sharp),
            edge, radius: radius.clamp(0, 6), anchor, offset: (x.clamp(-40, 80), y.clamp(-40, 80)),
        }
    }

    unsafe fn hud(style: &HudTextStyle, anchor: &'a str, sharp: bool) -> Self {
        Self::new(&style.font_name, style.font_size as f64, style.bold, sharp,
            color_to_colorref(&style.outline_color, rgb(4, 6, 10)), style.outline_width.min(6) as i32,
            anchor, (style.offset_x, style.offset_y))
    }

    unsafe fn label(&self, s: &Surface, text: &str, color: COLORREF) -> Label<'_> {
        Label::new(s, &self.font, text, color, self.edge, self.radius, self.anchor, self.offset)
    }
}

struct Label<'a> {
    font: &'a Font,
    text: Vec<u16>,
    color: COLORREF,
    edge: COLORREF,
    radius: i32,
    anchor: &'static str,
    offset: (i32, i32),
    w: i32,
    h: i32,
}

struct GlyphMask {
    fill: Vec<u8>,
    stroke: Vec<u8>,
}

// Keep only small, high-resolution runs. Colors/positions change during flashes
// and moves, but coverage does not. No HDC, HFONT or supersampled DIB is retained.
const CACHE_RUNS: usize = 48;
const CACHE_PIXELS: usize = 8192;
struct CachedRun {
    family: Vec<u16>,
    px: i32,
    bold: bool,
    text: Vec<u16>,
    bounds: (i32, i32, i32),
    mask: Rc<GlyphMask>,
}

thread_local! {
    static RUNS: RefCell<VecDeque<CachedRun>> = const { RefCell::new(VecDeque::new()) };
}

const FLAGS: u32 = DT_SINGLELINE | DT_NOPREFIX;

impl<'a> Label<'a> {
    unsafe fn new(s: &Surface, font: &'a Font, name: &str, color: COLORREF, edge: COLORREF,
                  radius: i32, anchor: &str, offset: (i32, i32)) -> Self {
        let text = to_wide(name);
        let mut rect: RECT = mem::zeroed();
        let old = SelectObject(s.dc, font.handle);
        DrawTextW(s.dc, text.as_ptr(), -1, &mut rect, FLAGS | DT_CALCRECT);
        SelectObject(s.dc, old);
        let anchor = normalize_anchor(anchor);
        let margin = if anchor.ends_with("center") { radius } else { offset.0.max(radius).min(s.w / 4) };
        let w = ((rect.right + font.scale - 1) / font.scale).min((s.w - 2 * margin).max(1));
        let h = (rect.bottom + font.scale / 2) / font.scale;
        Self { font, text, color, edge, radius, anchor, offset, w, h }
    }

    unsafe fn mask(&self) -> Option<Rc<GlyphMask>> {
        let r = self.radius;
        let stride = self.w + 2 * r;
        let scale = self.font.scale;
        let bounds = (self.w, self.h, r);
        let cacheable = scale == SAMPLE && self.text.len() <= 256 && self.font.family.len() <= 64
            && stride as usize * (self.h + 2 * r) as usize <= CACHE_PIXELS;
        if cacheable {
            let hit = RUNS.with_borrow_mut(|runs| {
                let index = runs.iter().position(|run| run.bounds == bounds && run.bold == self.font.bold
                    && run.px == self.font.px && run.text == self.text && run.family == self.font.family)?;
                let run = runs.remove(index)?;
                let mask = Rc::clone(&run.mask);
                runs.push_front(run);
                Some(mask)
            });
            if hit.is_some() { return hit; }
        }
        let mut mask = Surface::new(stride * scale, (self.h + 2 * r) * scale)?;
        mask.pixels().fill(0);
        let old = SelectObject(mask.dc, self.font.handle);
        if old == 0 { return None; }
        SetBkMode(mask.dc, TRANSPARENT as i32);
        SetTextColor(mask.dc, rgb(255, 255, 255));
        let mut rect = RECT { left: r * scale, top: r * scale,
            right: (r + self.w) * scale, bottom: (r + self.h) * scale };
        let drawn = DrawTextW(mask.dc, self.text.as_ptr(), -1, &mut rect, FLAGS | DT_END_ELLIPSIS);
        SelectObject(mask.dc, old);
        if drawn == 0 { return None; }
        GdiFlush();
        let pixels = mask.pixels();
        let pixels = if scale == SAMPLE { reduce_mask(pixels, stride as usize) } else { pixels };
        let curve = if self.font.bold { &BOLD_COVERAGE } else { &REGULAR_COVERAGE };
        let stroke = outline(pixels, stride as usize, r);
        let fill = pixels.iter().map(|&p| {
            let a = p as u8;
            if scale == SAMPLE { curve[a as usize] } else { a }
        }).collect();
        let result = Rc::new(GlyphMask { fill, stroke });
        if cacheable {
            RUNS.with_borrow_mut(|runs| {
                if runs.len() == CACHE_RUNS { runs.pop_back(); }
                runs.push_front(CachedRun {
                    family: self.font.family.clone(), px: self.font.px, bold: self.font.bold,
                    text: self.text.clone(), bounds, mask: Rc::clone(&result),
                });
            });
        }
        Some(result)
    }

    unsafe fn paint(&self, s: &mut Surface, x: i32, y: i32) {
        let Some(mask) = self.mask() else { return };
        let r = self.radius;
        let stride = self.w + 2 * r;
        let (w, h) = (s.w, s.h);
        let dst = s.pixels();
        for (i, (&a, &edge)) in mask.fill.iter().zip(&mask.stroke).enumerate() {
            if a == 0 && edge == 0 { continue; }
            let px = x - r + i as i32 % stride;
            let py = y - r + i as i32 / stride;
            if !(0..w).contains(&px) || !(0..h).contains(&py) { continue; }
            let p = &mut dst[(py * w + px) as usize];
            *p = over(over(*p, self.edge, edge), self.color, a);
        }
    }
}

fn position(anchor: &str, w: i32, h: i32, tw: i32, th: i32, (ox, oy): (i32, i32)) -> (i32, i32) {
    // On centered axes the original 8/6 inset is neutral, not a shift off center.
    let x = if anchor.ends_with("right") { w - tw - ox }
        else if anchor.ends_with("left") { ox } else { (w - tw) / 2 + ox - 8 };
    let y = if anchor.starts_with("bottom") { h - th - oy }
        else if anchor.starts_with("top") { oy } else { (h - th) / 2 + oy - 6 };
    (if ox < 0 { x } else { x.clamp(0, (w - tw).max(0)) },
     if oy < 0 { y } else { y.clamp(0, (h - th).max(0)) })
}

unsafe fn paint_stacks(s: &mut Surface, labels: &[Label<'_>]) {
    for (idx, first) in labels.iter().enumerate() {
        if labels[..idx].iter().any(|l| l.anchor == first.anchor) { continue; }
        let mut height = 0;
        let mut stack = Vec::new();
        let mut previous_radius = 0;
        for line in labels.iter().filter(|l| l.anchor == first.anchor) {
            let gap = if stack.is_empty() { 0 } else { (previous_radius + line.radius - 2).max(0) };
            if height > 0 && height + gap + line.h > s.h { break; }
            height += gap;
            stack.push((line, height));
            height += line.h;
            previous_radius = line.radius;
        }
        // All lines share a baseline grid. Resolve individual shifts from the anchored
        // edge inwards, reserving enough space for the rest of the stack.
        let bottom = first.anchor.starts_with("bottom");
        if bottom { stack.reverse(); }
        let mut limit = if bottom { i32::MAX } else { i32::MIN };
        for (line, dy) in stack {
            let (x, y) = position(line.anchor, s.w, s.h, line.w, height, line.offset);
            limit = if bottom { y.min(limit) } else { y.max(limit) };
            line.paint(s, x, limit + dy);
        }
    }
}

pub(super) unsafe fn drop_hint_surface(w: i32, h: i32, slot: usize, total: usize, name: &str, en: bool) -> Option<Surface> {
    let mut s = Surface::new(w, h)?;
    let px = (h / 5).min(w / 8).clamp(13, 28);
    let font = Font::new("Microsoft YaHei UI", px, true, true);
    let sub = Font::new("Microsoft YaHei UI", (px * 2 / 3).clamp(12, 16), false, true);
    let verb = if en { "Insert" } else { "插入" };
    let number = |text: &str| Label::new(&s, &font, text, rgb(240, 255, 255), 0, 0, "middle-left", (8, 0));
    let mut title = number(&format!("{verb} {slot} / {total}"));
    if title.w >= w - 24 { title = number(&format!("{slot}/{total}")); }
    if title.w >= w - 16 { title = number(&slot.to_string()); }
    let caption = Label::new(&s, &sub, name, rgb(104, 255, 224), 0, 0, "middle-left", (18, 0));
    let show_name = !name.is_empty() && w >= 92 && h >= title.h + caption.h + 23;
    let label_h = title.h + if show_name { caption.h + 2 } else { 0 };
    let label_w = title.w.max(if show_name { caption.w } else { 0 });
    let inset_x = ((w - label_w) / 2 - 14).max(6);
    let inset_y = ((h - label_h) / 2 - 8).max(6);
    // Premultiplied BGRA: thin dark keyline on bright scenes, mint frame and
    // translucent wash on dark scenes, near-opaque rounded panel under the text.
    for (y, row) in s.pixels().chunks_mut(w as usize).enumerate() {
        let dy = (y as i32).min(h - 1 - y as i32);
        for (x, p) in row.iter_mut().enumerate() {
            let dx = (x as i32).min(w - 1 - x as i32);
            let edge = dx.min(dy);
            *p = if edge == 0 { 0xff08242c }
                else if edge <= 3 { 0xff43ffce }
                else if dx >= inset_x && dy >= inset_y && dx - inset_x + dy - inset_y >= 4 { 0xf20a1a2b }
                else { 0x60145251 };
        }
    }
    let top = (h - label_h) / 2;
    title.paint(&mut s, (w - title.w) / 2, top);
    if show_name { caption.paint(&mut s, (w - caption.w) / 2, top + title.h + 2); }
    Some(s)
}

pub(super) unsafe fn draw_labels(s: &mut Surface, d: &OverlayRenderData, title_color: COLORREF) {
    let cfg = &d.combat_cfg;
    let stats = &d.combat;
    let title;
    let system;
    let combat;
    let mut labels = Vec::with_capacity(6);
    if d.show_title && !d.title.is_empty() {
        title = TextStyle::new(&d.font_name, d.font_size, d.font_bold, cfg.sharp_text, d.outline_color, d.outline_width,
            &d.title_position, (d.title_offset_x, d.title_offset_y));
        labels.push(title.label(s, &d.title, title_color));
    }
    let tracking = cfg.enabled || cfg.simulating;
    if tracking && cfg.show_solar_system && !stats.solar_system.is_empty() {
        system = TextStyle::hud(&cfg.system_text, &cfg.system_position, cfg.sharp_text);
        labels.push(system.label(s, &stats.solar_system, color_to_colorref(&cfg.system_color, rgb(192, 132, 252))));
    }
    if tracking && cfg.show_combat_text {
        combat = TextStyle::hud(&cfg.text, &cfg.overlay_position, cfg.sharp_text);
        let mut add = |text: &str, color| labels.push(combat.label(s, text, color));
        let incoming = color_to_colorref(&cfg.incoming_color, rgb(255, 122, 112));
        let outgoing = color_to_colorref(&cfg.outgoing_color, rgb(99, 230, 190));
        if cfg.show_incoming && stats.incoming_dps > 0.0 {
            add(&format!("IN {:.0}/s", stats.incoming_dps), incoming);
        }
        if cfg.show_outgoing && stats.outgoing_dps > 0.0 {
            add(&format!("OUT {:.0}/s", stats.outgoing_dps), outgoing);
        }
        let rep = stats.incoming_rep + stats.outgoing_rep;
        if cfg.show_repairs && rep > 0.0 {
            add(&format!("REP +{rep:.0}/s"), color_to_colorref(&cfg.repair_color, rgb(99, 179, 255)));
        }
        if cfg.show_damage_events && !stats.latest_event_line.is_empty() {
            let color = if stats.latest_event_line.starts_with('-') { incoming } else { outgoing };
            add(&stats.latest_event_line, color);
        }
    }
    paint_stacks(s, &labels);
    if d.skipped && matches!(d.skip_style.as_str(), "badge" | "dim") {
        let font = Font::new(DEFAULT_OVERLAY_FONT, 11, true, false);
        let color = if d.skip_style == "dim" { d.skip_color } else { rgb(255, 255, 255) };
        Label::new(s, &font, "SKIP", color, rgb(10, 12, 18), 1, "top-right", (0, 0)).paint(s, s.w - 37, 7);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drop_hint_frames_and_labels_fit_the_target_cell() {
        unsafe {
            for (w, h, slot, total, name, en) in [
                (192, 108, 2, 7, "停靠组 1", false),
                (192, 108, 3, 7, "Very long name for a small dock", true),
                (64, 48, 10, 25, "停靠组 1", false),
            ] {
                let mut s = drop_hint_surface(w, h, slot, total, name, en).unwrap();
                let pixels = s.pixels();
                let rows = pixels.chunks(w as usize);
                assert_eq!(rows.len(), h as usize);
                for row in rows.skip(1).take((h - 2) as usize) {
                    assert_eq!(row[1], 0xff43ffce);
                    assert_eq!(row[row.len() - 2], 0xff43ffce);
                }
                assert!(pixels.iter().any(|p| *p >> 24 < 200));
                assert!(pixels.iter().any(|p| (*p >> 16) & 255 > 210));
            }
        }
    }

    #[test]
    fn coverage_cache_reuses_only_matching_masks_and_is_bounded() {
        unsafe {
            let s = Surface::new(192, 108).unwrap();
            let font = Font::new("Segoe UI", 15, false, true);
            let mask = |text: &str, color, radius| {
                Label::new(&s, &font, text, color, 0, radius, "top-left", (8, 6)).mask().unwrap()
            };
            let first = mask("1-GBBP", 0, 2);
            assert!(Rc::ptr_eq(&first, &mask("1-GBBP", 0xffffff, 2)));
            assert!(!Rc::ptr_eq(&first, &mask("1-GBBP", 0, 1)));
            for i in 0..CACHE_RUNS { mask(&format!("IN {i}/s"), 0, 1); }
            assert_eq!(RUNS.with_borrow(|runs| runs.len()), CACHE_RUNS);
            let reloaded = mask("1-GBBP", 0, 2);
            assert!(!Rc::ptr_eq(&first, &reloaded));
            assert_eq!(first.fill, reloaded.fill);
            assert_eq!(first.stroke, reloaded.stroke);
        }
    }

    #[test]
    fn area_sampling_preserves_pixel_boundaries_and_stem_contrast() {
        let mut raw = [0u32; 8 * 8];
        for (i, p) in raw.iter_mut().enumerate() {
            let (x, y) = (i % 8, i / 8);
            if (y < 4 && x >= 4) || (y >= 4 && x < 2) || (y == 4 && x >= 4) { *p = 0xffffff; }
        }
        assert_eq!(reduce_mask(&mut raw, 2), &[0, 255, 128, 64]);
        for curve in [&REGULAR_COVERAGE, &BOLD_COVERAGE] {
            assert_eq!((curve[0], curve[255]), (0, 255));
            assert!(curve.windows(2).all(|pair| pair[0] <= pair[1]));
            assert!(curve[32] < 32 && curve[128] > 128);
        }
        assert!(REGULAR_COVERAGE[128] > BOLD_COVERAGE[128]);
    }

    #[test]
    fn small_titles_gain_coverage_levels_without_rendering_rgb_fringes() {
        unsafe {
            let mut s = Surface::new(192, 108).unwrap();
            let mut d = OverlayRenderData { title: "EVE - Loi Bella".into(), font_name: "Microsoft YaHei".into(),
                font_size: 11.0, outline_width: 0, ..Default::default() };
            d.combat_cfg.enabled = false;
            let mut levels = |d: &OverlayRenderData| {
                s.pixels().fill(0);
                draw_labels(&mut s, d, 0xffffff);
                let mut used = [false; 256];
                for &p in s.pixels().iter() {
                    assert_eq!(p, (p >> 24) * 0x01010101);
                    used[(p >> 24) as usize] = true;
                }
                assert!(used[0] && used[255]);
                used.into_iter().filter(|v| *v).count()
            };
            let stamp = d.visual_stamp();
            let sharp = levels(&d);
            d.combat_cfg.sharp_text = false;
            assert!(stamp != d.visual_stamp());
            let classic = levels(&d);
            assert!(sharp >= 48 && classic >= 2, "sharp={sharp}, classic={classic}");
        }
    }

    #[test]
    fn nine_anchors_and_round_edges() {
        for (anchor, expected) in [
            ("top-left", (8, 6)), ("top-center", (80, 6)), ("top-right", (152, 6)),
            ("middle-left", (8, 40)), ("center", (80, 40)), ("middle-right", (152, 40)),
            ("bottom-left", (8, 74)), ("bottom-center", (80, 74)), ("bottom-right", (152, 74)),
        ] {
            assert_eq!(position(anchor, 200, 100, 40, 20, (8, 6)), expected);
        }
        let mut mask = [0; 25];
        mask[12] = 255;
        let stroke = outline(&mask, 5, 2);
        assert_eq!(stroke[2], 255);
        assert!(stroke[0] > 0 && stroke[0] < stroke[1] && stroke[1] < 255);
        assert_eq!(over(0, rgb(255, 0, 0), 128), 0x80800000);
        assert_eq!(over(0xff0000ff, rgb(255, 0, 0), 128), 0xff80007f);
    }

    #[test]
    fn actual_gdi_mask_has_translucent_edges_and_no_system_prefix() {
        unsafe {
            let mut s = Surface::new(256, 144).unwrap();
            let mut d = OverlayRenderData { show_title: false, ..Default::default() };
            d.combat.solar_system = "Jita".into();
            d.combat_cfg.system_position = "top-right".into();
            d.combat_cfg.system_text.outline_width = 0;
            d.combat_cfg.system_color = "#FFFFFF".into();
            s.begin_shapes();
            s.finish_shapes();
            draw_labels(&mut s, &d, 0);
            let system = s.pixels().to_vec();
            assert!(system.iter().any(|p| (1..255).contains(&(p >> 24))));
            assert!(system.iter().all(|p| *p == (p >> 24) * 0x01010101));
            assert!(system.iter().enumerate().all(|(i, &p)| p == 0 || (i % 256 > 190 && i / 256 < 40)));
            s.pixels().fill(0);
            let font = Font::new(DEFAULT_OVERLAY_FONT, 17, true, true);
            let line = Label::new(&s, &font, "Jita", 0xffffff, 0, 0, "top-right", (8, 6));
            line.paint(&mut s, 256 - 8 - line.w, 6);
            assert!(system == s.pixels());

            d.combat_cfg.system_position = "bottom-left".into();
            d.combat_cfg.overlay_position = "bottom-left".into();
            d.combat.incoming_dps = 100.0;
            d.show_title = true;
            d.title = "EVE - A & B".into();
            d.title_position = "bottom-left".into();
            s.pixels().fill(0);
            draw_labels(&mut s, &d, rgb(0, 255, 0));
            let rows = s.pixels().chunks(256).collect::<Vec<_>>();
            let first = |color| rows.iter().position(|row| row.contains(&color)).unwrap();
            assert!(first(0xff00ff00) < first(0xffffffff));
            assert!(first(0xffffffff) < first(0xffff7a70));
        }
    }

    #[test]
    fn independent_styles_and_visibility_trigger_redraw() {
        let mut d = OverlayRenderData::default();
        let old = d.visual_stamp();
        d.combat_cfg.text.font_name = "Arial".into();
        assert!(d.visual_stamp() != old);
        let old = d.visual_stamp();
        d.combat_cfg.system_position = "middle-right".into();
        assert!(d.visual_stamp() != old);
        let old = d.visual_stamp();
        d.combat_cfg.system_text.outline_width = 0;
        assert!(d.visual_stamp() != old);
        let old = d.visual_stamp();
        d.combat_cfg.show_combat_text = false;
        assert!(d.visual_stamp() != old);
    }

    #[test]
    fn equal_styles_align_and_offsets_do_not_leak_between_layers() {
        unsafe {
            let mut s = Surface::new(320, 180).unwrap();
            let mut d = OverlayRenderData { title: "IN 100/s".into(), ..Default::default() };
            d.combat.solar_system = d.title.clone();
            d.combat.incoming_dps = 100.0;
            d.combat_cfg.system_color = "#00FF00".into();
            d.combat_cfg.incoming_color = "#0000FF".into();
            let mut bounds = |d: &OverlayRenderData| {
                s.pixels().fill(0);
                draw_labels(&mut s, d, rgb(255, 0, 0));
                [0xffff0000, 0xff00ff00, 0xff0000ff].map(|c| {
                    let mut pixels = s.pixels().iter().enumerate().filter(|(_, p)| **p == c);
                    pixels.next().map(|(i, _)| (i % 320, i / 320))
                })
            };
            for anchor in ["top-left", "center", "bottom-right"] {
                d.title_position = anchor.into();
                d.combat_cfg.system_position = anchor.into();
                d.combat_cfg.overlay_position = anchor.into();
                let [t, s, c] = bounds(&d).map(Option::unwrap);
                assert_eq!((t.0, t.0), (s.0, c.0));
                assert!(t.1 < s.1 && s.1 < c.1);
            }
            d.combat_cfg.system_position = "top-left".into();
            let [t, sys, c] = bounds(&d);
            d.combat_cfg.system_text.offset_x += 12;
            d.combat_cfg.system_text.offset_y += 7;
            let (x, y) = sys.unwrap();
            assert_eq!(bounds(&d), [t, Some((x + 12, y + 7)), c]);
            d.combat_cfg.show_combat_text = false;
            d.show_title = false;
            assert_eq!(bounds(&d), [None, Some((x + 12, y + 7)), None]);
            d.combat_cfg.show_solar_system = false;
            assert_eq!(bounds(&d), [None; 3]);
        }
    }
}
