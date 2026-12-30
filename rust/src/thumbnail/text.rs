//! Grayscale GDI glyphs on a per-pixel alpha surface. A color key cannot represent
//! partially covered edge pixels and leaves a dark fringe even with outlines off.
use std::{mem, ptr, slice};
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
        let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0,
            SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
        let size = SIZE { cx: self.w, cy: self.h };
        let origin = POINT { x: 0, y: 0 };
        UpdateLayeredWindow(hwnd, 0, ptr::null(), &size, self.dc, &origin, 0, &blend, ULW_ALPHA) != 0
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

struct Font(HFONT);

impl Font {
    unsafe fn new(face: &str, px: i32, bold: bool) -> Self {
        let face = face.trim();
        let family = to_wide(if face.is_empty() { DEFAULT_OVERLAY_FONT } else { face });
        let weight = if bold { FW_BOLD } else { FW_NORMAL };
        Self(CreateFontW(-px, 0, 0, 0, weight as i32, 0, 0, 0, DEFAULT_CHARSET as u32,
            OUT_DEFAULT_PRECIS as u32, 0, ANTIALIASED_QUALITY as u32,
            (DEFAULT_PITCH | FF_DONTCARE) as u32, family.as_ptr()))
    }
}

impl Drop for Font {
    fn drop(&mut self) { unsafe { DeleteObject(self.0); } }
}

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
    unsafe fn new(face: &str, pt: f64, bold: bool, edge: COLORREF, radius: i32,
                  anchor: &'a str, (x, y): (i32, i32)) -> Self {
        Self {
            font: Font::new(face, (pt.clamp(8.0, 42.0) * 4.0 / 3.0).round() as i32, bold),
            edge, radius: radius.clamp(0, 6), anchor, offset: (x.clamp(-40, 80), y.clamp(-40, 80)),
        }
    }

    unsafe fn hud(style: &HudTextStyle, anchor: &'a str) -> Self {
        Self::new(&style.font_name, style.font_size as f64, style.bold,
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

const FLAGS: u32 = DT_SINGLELINE | DT_NOPREFIX;

impl<'a> Label<'a> {
    unsafe fn new(s: &Surface, font: &'a Font, name: &str, color: COLORREF, edge: COLORREF,
                  radius: i32, anchor: &str, offset: (i32, i32)) -> Self {
        let text = to_wide(name);
        let mut rect: RECT = mem::zeroed();
        let old = SelectObject(s.dc, font.0);
        DrawTextW(s.dc, text.as_ptr(), -1, &mut rect, FLAGS | DT_CALCRECT);
        SelectObject(s.dc, old);
        let anchor = normalize_anchor(anchor);
        let margin = if anchor.ends_with("center") { radius } else { offset.0.max(radius).min(s.w / 4) };
        let w = rect.right.min((s.w - 2 * margin).max(1));
        Self { font, text, color, edge, radius, anchor, offset, w, h: rect.bottom }
    }

    unsafe fn paint(&self, s: &mut Surface, x: i32, y: i32) {
        let r = self.radius;
        let stride = self.w + 2 * r;
        let Some(mut mask) = Surface::new(stride, self.h + 2 * r) else { return };
        mask.pixels().fill(0);
        let old = SelectObject(mask.dc, self.font.0);
        SetBkMode(mask.dc, TRANSPARENT as i32);
        SetTextColor(mask.dc, rgb(255, 255, 255));
        let mut rect = RECT { left: r, top: r, right: r + self.w, bottom: r + self.h };
        DrawTextW(mask.dc, self.text.as_ptr(), -1, &mut rect, FLAGS | DT_END_ELLIPSIS);
        SelectObject(mask.dc, old);
        GdiFlush();
        let pixels = mask.pixels();
        let stroke = outline(pixels, stride as usize, r);
        let (w, h) = (s.w, s.h);
        let dst = s.pixels();
        for (i, &pixel) in pixels.iter().enumerate() {
            let a = pixel as u8;
            if a == 0 && stroke[i] == 0 { continue; }
            let px = x - r + i as i32 % stride;
            let py = y - r + i as i32 / stride;
            if !(0..w).contains(&px) || !(0..h).contains(&py) { continue; }
            let p = &mut dst[(py * w + px) as usize];
            *p = over(over(*p, self.edge, stroke[i]), self.color, a);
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

pub(super) unsafe fn draw_labels(s: &mut Surface, d: &OverlayRenderData, title_color: COLORREF) {
    let cfg = &d.combat_cfg;
    let stats = &d.combat;
    let title;
    let system;
    let combat;
    let mut labels = Vec::with_capacity(6);
    if d.show_title && !d.title.is_empty() {
        title = TextStyle::new(&d.font_name, d.font_size, d.font_bold, d.outline_color, d.outline_width,
            &d.title_position, (d.title_offset_x, d.title_offset_y));
        labels.push(title.label(s, &d.title, title_color));
    }
    let tracking = cfg.enabled || cfg.simulating;
    if tracking && cfg.show_solar_system && !stats.solar_system.is_empty() {
        system = TextStyle::hud(&cfg.system_text, &cfg.system_position);
        labels.push(system.label(s, &stats.solar_system, color_to_colorref(&cfg.system_color, rgb(192, 132, 252))));
    }
    if tracking && cfg.show_combat_text {
        combat = TextStyle::hud(&cfg.text, &cfg.overlay_position);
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
        let font = Font::new(DEFAULT_OVERLAY_FONT, 11, true);
        let color = if d.skip_style == "dim" { d.skip_color } else { rgb(255, 255, 255) };
        Label::new(s, &font, "SKIP", color, rgb(10, 12, 18), 1, "top-right", (0, 0)).paint(s, s.w - 37, 7);
    }
    if let Some(hint) = &d.dock_hint {
        let (w, h) = (s.w, s.h);
        for row in s.pixels().chunks_mut(w as usize).skip((h / 2 - 14).max(0) as usize).take(28) {
            if row.len() > 8 { row[4..w as usize - 4].fill(0xfffacc15); }
        }
        let font = Font::new(DEFAULT_OVERLAY_FONT, 14, true);
        let line = Label::new(s, &font, hint, rgb(10, 14, 22), 0, 0, "middle-left", (10, 0));
        line.paint(s, 10, (h - line.h) / 2);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
            let font = Font::new(DEFAULT_OVERLAY_FONT, 17, true);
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
