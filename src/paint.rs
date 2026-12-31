use crate::reading::Word;
use std::{
    mem::zeroed,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::{Gdi::*, GdiPlus::*},
    UI::WindowsAndMessaging::*,
};
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
pub unsafe fn create_window(
    class: &str,
    title: &str,
    ex_style: u32,
    w: i32,
    h: i32,
    proc: WNDPROC,
    icon: bool,
) -> HWND {
    let name = wide(class);
    let mut wc: WNDCLASSW = zeroed();
    wc.lpfnWndProc = proc;
    wc.lpszClassName = name.as_ptr();
    wc.hInstance = windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(null());
    if icon {
        wc.hIcon = app_icon();
    }
    wc.hCursor = LoadCursorW(null_mut(), IDC_HAND);
    RegisterClassW(&wc);
    CreateWindowExW(
        ex_style,
        name.as_ptr(),
        wide(title).as_ptr(),
        WS_POPUP,
        0,
        0,
        w,
        h,
        null_mut(),
        null_mut(),
        wc.hInstance,
        null(),
    )
}

// GDI+ paths own the glyph geometry. The same shape is measured, then
// drawn again as partial captions grow, with different positions and colors.
struct Glyphs {
    path: *mut GpPath,
    bounds: RectF,
}
impl Drop for Glyphs {
    fn drop(&mut self) {
        unsafe {
            GdipDeletePath(self.path);
        }
    }
}
#[derive(Default)]
struct GlyphCache {
    buckets: std::collections::HashMap<(u32, bool, bool), std::collections::HashMap<String, (Glyphs, u64)>>,
    count: usize,
    tick: u64,
}
impl GlyphCache {
    #[cfg(test)]
    fn clear(&mut self) {
        self.buckets.clear();
        self.count = 0;
        self.tick = 0;
    }
    fn evict_oldest_half(&mut self) {
        let mut stamps = Vec::with_capacity(self.count);
        for bucket in self.buckets.values() {
            for (_, stamp) in bucket.values() {
                stamps.push(*stamp);
            }
        }
        if stamps.is_empty() {
            return;
        }
        let mid = stamps.len() / 2;
        let (_, cutoff, _) = stamps.select_nth_unstable(mid);
        let cutoff = *cutoff;
        let mut kept = 0;
        self.buckets.retain(|_, bucket| {
            bucket.retain(|_, (_, stamp)| *stamp > cutoff);
            kept += bucket.len();
            !bucket.is_empty()
        });
        self.count = kept;
    }
    unsafe fn get_or_insert(
        &mut self,
        s: &str,
        size: f32,
        bold: bool,
        outline: bool,
    ) -> (*mut GpPath, RectF) {
        #[cfg(test)]
        if UNCACHED.get() {
            self.clear();
        }
        let (caption_font, ui_font) = font_families();
        let caption = outline && !caption_font.is_null();
        let key = (size.to_bits(), bold, caption);
        self.tick += 1;
        let tick = self.tick;
        if let Some(bucket) = self.buckets.get_mut(&key) {
            if let Some((glyphs, stamp)) = bucket.get_mut(s) {
                *stamp = tick;
                return (glyphs.path, glyphs.bounds);
            }
        }
        if self.count >= 512 {
            self.evict_oldest_half();
        }
        let mut path = null_mut();
        GdipCreatePath(FillModeWinding, &mut path);
        let font = if caption { caption_font } else { ui_font };
        GdipAddPathString(
            path,
            wide(s).as_ptr(),
            -1,
            font,
            bold as i32,
            size,
            &zeroed(),
            null(),
        );
        let mut bounds: RectF = zeroed();
        GdipGetPathWorldBounds(path, &mut bounds, null(), null());
        self.count += 1;
        let entry = self
            .buckets
            .entry(key)
            .or_default()
            .entry(s.to_owned())
            .insert_entry((Glyphs { path, bounds }, tick));
        let glyphs = &entry.get().0;
        (glyphs.path, glyphs.bounds)
    }
}
thread_local! {
    static PATHS: std::cell::RefCell<GlyphCache> = std::cell::RefCell::new(GlyphCache::default());
    static FONTS: std::cell::Cell<(*mut GpFontFamily, *mut GpFontFamily)> =
        const { std::cell::Cell::new((null_mut(), null_mut())) };
    #[cfg(test)]
    static UNCACHED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
unsafe fn font_families() -> (*mut GpFontFamily, *mut GpFontFamily) {
    let cached = FONTS.get();
    if !cached.1.is_null() || !cached.0.is_null() {
        return cached;
    }
    let mut font = null_mut();
    let mut ui = null_mut();
    GdipCreateFontFamilyFromName(wide("Yu Gothic UI").as_ptr(), null_mut(), &mut font);
    GdipCreateFontFamilyFromName(wide("Segoe UI").as_ptr(), null_mut(), &mut ui);
    if font.is_null() {
        GdipCreateFontFamilyFromName(wide("Meiryo").as_ptr(), null_mut(), &mut font);
    }
    FONTS.set((font, ui));
    (font, ui)
}
pub unsafe fn measure_text(s: &str, size: f32, bold: bool, outline: bool) -> f32 {
    if s.is_empty() {
        return 0.;
    }
    PATHS.with_borrow_mut(|paths| paths.get_or_insert(s, size, bold, outline).1.Width)
}
pub struct Canvas {
    paper: bool,
    pixels: *mut u8,
    g: *mut GpGraphics,
    b: *mut GpBitmap,
    dc: HDC,
    old: HGDIOBJ,
    bitmap: HBITMAP,
    w: i32,
    h: i32,
}
pub unsafe fn init() {
    let mut opts: GdiplusStartupInput = zeroed();
    opts.GdiplusVersion = 1;
    let mut token = 0;
    assert_eq!(GdiplusStartup(&mut token, &opts, null_mut()), 0);
}
impl Canvas {
    pub unsafe fn paper(w: i32, h: i32) -> Self {
        let mut c = Self::new(w, h);
        c.paper = true;
        c
    }
    pub unsafe fn brand(&self, x: f32, y: f32, size: f32, level: f32) {
        self.rounded(x, y, size, size, size / 3., 0xffed513e);
        let unit = size / 42.;
        for (i, h) in [8., 21., 29., 17., 9.].iter().enumerate() {
            let height = (h + level * 6.) * unit;
            self.rounded(
                x + (7.2 + i as f32 * 6.) * unit,
                y + (size - height) / 2.,
                3.6 * unit,
                height,
                1.8 * unit,
                0xffffffff,
            );
        }
    }
    pub unsafe fn left(&self, s: &str, x: f32, y: f32, z: f32, color: u32, bold: bool) {
        let w = measure_text(s, z, bold, false);
        self.text(s, x + w / 2., y, z, color, bold, false);
    }
    pub unsafe fn fitted(
        &self,
        s: &str,
        x: f32,
        y: f32,
        z: f32,
        max_w: f32,
        color: u32,
        bold: bool,
        outline: bool,
    ) -> f32 {
        let width = measure_text(s, z, bold, outline);
        let size = z * (max_w / width.max(1.)).min(1.);
        self.text(s, x, y, size, color, bold, outline)
    }
    pub unsafe fn fitted_left(
        &self,
        s: &str,
        x: f32,
        y: f32,
        z: f32,
        max_w: f32,
        color: u32,
        bold: bool,
        outline: bool,
    ) -> f32 {
        let width = measure_text(s, z, bold, outline);
        let size = z * (max_w / width.max(1.)).min(1.);
        self.text(s, x + width.min(max_w) / 2., y, size, color, bold, outline)
    }
    pub unsafe fn rounded(&self, x: f32, y: f32, w: f32, h: f32, r: f32, color: u32) {
        let mut p = null_mut();
        GdipCreatePath(FillModeWinding, &mut p);
        let d = 2. * r;
        for (a, b, t) in [
            (x, y, 180.),
            (x + w - d, y, 270.),
            (x + w - d, y + h - d, 0.),
            (x, y + h - d, 90.),
        ] {
            GdipAddPathArc(p, a, b, d, d, t, 90.);
        }
        GdipClosePathFigure(p);
        self.fill(p, color);
        GdipDeletePath(p);
    }
    pub unsafe fn rounded_stroke(
        &self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        r: f32,
        color: u32,
        width: f32,
    ) {
        let mut p = null_mut();
        GdipCreatePath(FillModeWinding, &mut p);
        let d = 2. * r;
        for (a, b, t) in [
            (x, y, 180.),
            (x + w - d, y, 270.),
            (x + w - d, y + h - d, 0.),
            (x, y + h - d, 90.),
        ] {
            GdipAddPathArc(p, a, b, d, d, t, 90.);
        }
        GdipClosePathFigure(p);
        let mut pen = null_mut();
        GdipCreatePen1(color, width, UnitPixel, &mut pen);
        GdipSetPenLineJoin(pen, LineJoinRound);
        GdipDrawPath(self.g, pen, p);
        GdipDeletePen(pen);
        GdipDeletePath(p);
    }
    pub unsafe fn background(&self, color: u32) {
        GdipGraphicsClear(self.g, color);
    }
    pub unsafe fn study_card(&self, card: &Canvas) {
        GdipFlush(card.g, 1);
        let height = card.h.min(277);
        let width = card.w * height / card.h;
        GdipDrawImageRectI(
            self.g,
            card.b.cast(),
            (self.w - width) / 2,
            257 - height / 2,
            width,
            height,
        );
    }
    pub unsafe fn new(w: i32, h: i32) -> Self {
        let dc = CreateCompatibleDC(null_mut());
        let mut info: BITMAPINFO = zeroed();
        info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        info.bmiHeader.biWidth = w;
        info.bmiHeader.biHeight = -h;
        info.bmiHeader.biBitCount = 32;
        info.bmiHeader.biPlanes = 1;
        let mut pixels = null_mut();
        let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut pixels, null_mut(), 0);
        let old = SelectObject(dc, bitmap);
        let mut b = null_mut();
        let mut g = null_mut();
        assert_eq!(
            GdipCreateBitmapFromScan0(w, h, 4 * w, 0xe200b, pixels.cast(), &mut b),
            0
        );
        GdipGetImageGraphicsContext(b.cast(), &mut g);
        GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
        Self {
            paper: false,
            pixels: pixels.cast(),
            g,
            b,
            dc,
            old,
            bitmap,
            w,
            h,
        }
    }
    pub fn height(&self) -> i32 {
        self.h
    }
    pub unsafe fn crop_bounded(&self, max_h: i32) -> Canvas {
        let h = max_h.clamp(1, self.h);
        let mut out = Canvas::new(self.w, h);
        out.paper = self.paper;
        GdipFlush(self.g, 1);
        let stride = (self.w * 4) as usize;
        let total = stride * h as usize;
        let src = std::slice::from_raw_parts(self.pixels, total);
        let dst = std::slice::from_raw_parts_mut(out.pixels, total);
        dst.copy_from_slice(src);
        if h < self.h {
            let fade = (h / 6).clamp(8, 28).min(h);
            for i in 0..fade {
                let y = (h - fade + i) as usize;
                let num = (fade - 1 - i) as u16;
                let den = fade as u16;
                let row = &mut dst[y * stride..(y + 1) * stride];
                for byte in row {
                    *byte = ((*byte as u16 * num + den / 2) / den) as u8;
                }
            }
        }
        out
    }
    pub unsafe fn export(&self, path: impl AsRef<std::path::Path>) -> std::io::Result<()> {
        GdipFlush(self.g, 1);
        std::fs::write(
            path,
            std::slice::from_raw_parts(self.pixels, (self.w * self.h * 4) as usize),
        )
    }
    unsafe fn fill(&self, path: *mut GpPath, col: u32) {
        let mut brush = null_mut();
        GdipCreateSolidFill(col, &mut brush);
        GdipFillPath(self.g, brush.cast(), path);
        GdipDeleteBrush(brush.cast());
    }
    pub unsafe fn pill(&self, x: f32, y: f32, w: f32, h: f32, color: u32) {
        let mut p = null_mut();
        GdipCreatePath(FillModeWinding, &mut p);
        GdipAddPathArc(p, x, y, h, h, 90., 180.);
        GdipAddPathArc(p, x + w - h, y, h, h, -90., 180.);
        GdipClosePathFigure(p);
        self.fill(p, color);
        GdipDeletePath(p);
    }
    pub unsafe fn text(
        &self,
        s: &str,
        x: f32,
        y: f32,
        size: f32,
        col: u32,
        bold: bool,
        outline: bool,
    ) -> f32 {
        if s.is_empty() {
            return 0.;
        }
        PATHS.with_borrow_mut(|paths| {
            let (path, bounds) = paths.get_or_insert(s, size, bold, outline);
            if col != 0 {
                GdipTranslateWorldTransform(
                    self.g,
                    x - bounds.X - bounds.Width / 2.,
                    y - bounds.Y - bounds.Height / 2.,
                    0,
                );
                if outline && !self.paper {
                    let mut pen = null_mut();
                    GdipCreatePen1(0xf20e121a, (size * 0.16).max(2.8), UnitPixel, &mut pen);
                    GdipSetPenLineJoin(pen, LineJoinRound);
                    GdipDrawPath(self.g, pen, path);
                    GdipDeletePen(pen);
                }
                self.fill(path, col);
                GdipResetWorldTransform(self.g);
            }
            bounds.Width
        })
    }
    pub unsafe fn show(&self, hwnd: HWND, x: i32, y: i32) {
        self.show_alpha(hwnd, x, y, 255);
    }
    pub unsafe fn show_alpha(&self, hwnd: HWND, x: i32, y: i32, alpha: u8) {
        GdipFlush(self.g, 1);
        let blend = BLENDFUNCTION {
            BlendOp: 0,
            BlendFlags: 0,
            SourceConstantAlpha: alpha,
            AlphaFormat: 1,
        };
        UpdateLayeredWindow(
            hwnd,
            null_mut(),
            &POINT { x, y },
            &SIZE {
                cx: self.w,
                cy: self.h,
            },
            self.dc,
            &POINT { x: 0, y: 0 },
            0,
            &blend,
            ULW_ALPHA,
        );
        ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    }
    unsafe fn blit_alpha(&self, src: &Canvas, dst_y: i32, alpha: u8) {
        debug_assert_eq!(self.w, src.w);
        debug_assert!(dst_y >= 0 && dst_y + src.h <= self.h);
        GdipFlush(src.g, 1);
        GdipFlush(self.g, 1);
        let count = (src.w * src.h * 4) as usize;
        let offset = (dst_y * self.w * 4) as usize;
        let src_bytes = std::slice::from_raw_parts(src.pixels, count);
        let dst_bytes = std::slice::from_raw_parts_mut(self.pixels.add(offset), count);
        let scale = alpha as u16;
        for (dst, &byte) in dst_bytes.iter_mut().zip(src_bytes) {
            *dst = ((byte as u16 * scale + 127) / 255) as u8;
        }
    }
    #[cfg(test)]
    pub(crate) unsafe fn composite_over(&self, src: &Canvas, dst_x: i32, dst_y: i32, alpha: u8) {
        GdipFlush(src.g, 1);
        GdipFlush(self.g, 1);
        let scale = alpha as u16;
        let x0 = dst_x.max(0);
        let y0 = dst_y.max(0);
        let x1 = (dst_x + src.w).min(self.w);
        let y1 = (dst_y + src.h).min(self.h);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let src_bytes = std::slice::from_raw_parts(src.pixels, (src.w * src.h * 4) as usize);
        let dst_bytes = std::slice::from_raw_parts_mut(self.pixels, (self.w * self.h * 4) as usize);
        for y in y0..y1 {
            let sy = (y - dst_y) as usize;
            let dy = y as usize;
            for x in x0..x1 {
                let sx = (x - dst_x) as usize;
                let dx = x as usize;
                let si = (sy * src.w as usize + sx) * 4;
                let di = (dy * self.w as usize + dx) * 4;
                let sa = (src_bytes[si + 3] as u16 * scale + 127) / 255;
                if sa == 0 {
                    continue;
                }
                let inv = 255 - sa;
                for c in 0..3 {
                    let sc = (src_bytes[si + c] as u16 * scale + 127) / 255;
                    let dc = dst_bytes[di + c] as u16;
                    dst_bytes[di + c] = (sc + (dc * inv + 127) / 255).min(255) as u8;
                }
                let da = dst_bytes[di + 3] as u16;
                dst_bytes[di + 3] = (sa + (da * inv + 127) / 255).min(255) as u8;
            }
        }
    }
}
impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            GdipDeleteGraphics(self.g);
            GdipDisposeImage(self.b.cast());
            SelectObject(self.dc, self.old);
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}

#[derive(Clone, Copy)]
pub enum Icon {
    Search,
    Home,
    Audio,
    Book,
    Cards,
    Quiz,
    File,
    Check,
    Clock,
    Copy,
    Eye,
    Guide,
    Chat,
}
impl Canvas {
    pub unsafe fn icon(&self, icon: Icon, x: f32, y: f32, size: f32, color: u32) {
        use Icon::*;
        let k = size / 20.;
        let mut pen = null_mut();
        GdipCreatePen1(color, 1.85 * k, UnitPixel, &mut pen);
        GdipSetPenLineCap197819(pen, LineCapRound, LineCapRound, DashCapRound);
        let line = |points: &[(i32, i32)]| {
            for p in points.windows(2) {
                GdipDrawLine(
                    self.g,
                    pen,
                    x + p[0].0 as f32 * k,
                    y + p[0].1 as f32 * k,
                    x + p[1].0 as f32 * k,
                    y + p[1].1 as f32 * k,
                );
            }
        };
        let circle = || {
            GdipDrawEllipse(self.g, pen, x - 8. * k, y - 8. * k, 16. * k, 16. * k);
        };
        match icon {
            Search => {
                GdipDrawEllipse(self.g, pen, x - 8. * k, y - 8. * k, 12. * k, 12. * k);
                line(&[(3, 3), (9, 9)]);
            }
            Home => {
                line(&[(-9, 0), (0, -8), (9, 0)]);
                line(&[
                    (-7, -1),
                    (-7, 8),
                    (-2, 8),
                    (-2, 2),
                    (2, 2),
                    (2, 8),
                    (7, 8),
                    (7, -1),
                ])
            }
            Audio => {
                for (i, h) in [3, 6, 9, 5, 2].into_iter().enumerate() {
                    let a = i as i32 * 4 - 8;
                    line(&[(a, -h), (a, h)])
                }
            }
            Book => {
                line(&[
                    (-8, -7),
                    (0, -5),
                    (8, -7),
                    (8, 6),
                    (0, 8),
                    (-8, 6),
                    (-8, -7),
                ]);
                line(&[(0, -5), (0, 8)])
            }
            Cards | Copy => {
                line(&[(-8, -3), (3, -3), (3, 8), (-8, 8), (-8, -3)]);
                line(&[(-4, -7), (8, -7), (8, 4)])
            }
            File => {
                line(&[(-6, -8), (3, -8), (7, -4), (7, 8), (-6, 8), (-6, -8)]);
                line(&[(-3, -1), (4, -1)]);
                line(&[(-3, 3), (2, 3)])
            }
            Quiz => line(&[
                (0, -9),
                (2, -2),
                (9, 0),
                (2, 2),
                (0, 9),
                (-2, 2),
                (-9, 0),
                (-2, -2),
                (0, -9),
            ]),
            Check => {
                circle();
                line(&[(-4, 0), (-1, 3), (4, -3)])
            }
            Clock => {
                circle();
                line(&[(0, -5), (0, 0), (4, 2)])
            }
            Eye => {
                GdipDrawArc(
                    self.g,
                    pen,
                    x - 9. * k,
                    y - 6. * k,
                    18. * k,
                    12. * k,
                    0.,
                    360.,
                );
                self.pill(x - 3. * k, y - 3. * k, 6. * k, 6. * k, color);
            }
            Guide => {
                circle();
                self.text("?", x, y, 12. * k, color, true, false);
            }
            Chat => {
                line(&[
                    (-8, -7),
                    (8, -7),
                    (8, 5),
                    (-2, 5),
                    (-6, 8),
                    (-6, 5),
                    (-8, 5),
                    (-8, -7),
                ]);
                line(&[(-4, -1), (4, -1)])
            }
        }
        GdipDeletePen(pen);
    }
}
impl Canvas {
    pub unsafe fn star(&self, x: f32, y: f32, color: u32, filled: bool) {
        let mut p = null_mut();
        GdipCreatePath(FillModeWinding, &mut p);
        let mut prev = (x, y - 10.);
        for i in 1..=10 {
            let a = i as f32 * std::f32::consts::PI / 5.;
            let r = if i % 2 == 0 { 10. } else { 5. };
            let point = (x + r * a.sin(), y - r * a.cos());
            GdipAddPathLine(p, prev.0, prev.1, point.0, point.1);
            prev = point;
        }
        GdipClosePathFigure(p);
        if filled {
            self.fill(p, color)
        }
        let mut pen = null_mut();
        GdipCreatePen1(color, 1.8, UnitPixel, &mut pen);
        GdipSetPenLineJoin(pen, LineJoinRound);
        GdipDrawPath(self.g, pen, p);
        GdipDeletePen(pen);
        GdipDeletePath(p);
    }
}
pub const WIDTH: i32 = 624;
pub const BAR_HEIGHT: i32 = 54;
pub const COMPACT_BAR_HEIGHT: i32 = 96;
const MIN_COMPACT_WIDTH: i32 = 320;
const INK: u32 = 0xff172d38;
const GREEN: u32 = 0xff126857;
const CORAL: u32 = 0xffcf3d32;

pub fn bar_width(work_w: i32) -> i32 {
    if work_w >= WIDTH {
        WIDTH
    } else {
        work_w.clamp(MIN_COMPACT_WIDTH, WIDTH - 1)
    }
}

pub fn bar_size(work_w: i32) -> (i32, i32) {
    let w = bar_width(work_w);
    let h = if w < WIDTH {
        COMPACT_BAR_HEIGHT
    } else {
        BAR_HEIGHT
    };
    (w, h)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ButtonBox {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub r: f32,
}

impl ButtonBox {
    pub fn contains(self, x: i32, y: i32) -> bool {
        let (fx, fy) = (x as f32, y as f32);
        fx >= self.x && fx < self.x + self.w && fy >= self.y && fy < self.y + self.h
    }
    #[cfg(test)]
    pub fn center(self) -> (i32, i32) {
        (
            (self.x + self.w / 2.).round() as i32,
            (self.y + self.h / 2.).round() as i32,
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BarLayout {
    pub width: i32,
    pub height: i32,
    pub compact: bool,
    pub brand: (f32, f32, f32),
    pub meter_erase: (i32, i32, i32, i32),
    pub listen: ButtonBox,
    pub record: ButtonBox,
    pub visibility: ButtonBox,
    pub smaller: ButtonBox,
    pub bigger: ButtonBox,
    pub options: ButtonBox,
    pub bookmark: ButtonBox,
    pub home: ButtonBox,
}

impl BarLayout {
    pub fn for_width(bar_w: i32) -> Self {
        if bar_w >= WIDTH {
            return Self {
                width: WIDTH,
                height: BAR_HEIGHT,
                compact: false,
                brand: (12., 10., 34.),
                meter_erase: (10, 8, 38, 38),
                listen: ButtonBox { x: 148., y: 9., w: 74., h: 36., r: 12. },
                record: ButtonBox { x: 229., y: 9., w: 102., h: 36., r: 12. },
                visibility: ButtonBox { x: 338., y: 11., w: 48., h: 32., r: 9. },
                smaller: ButtonBox { x: 389.5, y: 11., w: 31., h: 32., r: 9. },
                bigger: ButtonBox { x: 421.5, y: 11., w: 31., h: 32., r: 9. },
                options: ButtonBox { x: 458., y: 11., w: 34., h: 32., r: 9. },
                bookmark: ButtonBox { x: 497., y: 9., w: 36., h: 36., r: 12. },
                home: ButtonBox { x: 536., y: 9., w: 79., h: 36., r: 12. },
            };
        }
        let w = bar_w.max(MIN_COMPACT_WIDTH);
        let wf = w as f32;
        let tight = w < 340;
        let pad = if tight { 8. } else { 9. };
        let gap = if tight { 4. } else { 6. };
        let row1_gap = if tight { 5. } else { 7. };
        let rec_w = if tight { 98. } else { 100. };
        let lis_w = if tight { 72. } else { 74. };
        let rec_x = wf - pad - rec_w;
        let lis_x = rec_x - row1_gap - lis_w;
        let x0 = pad + 1.;
        let vis_x = x0;
        let sml_x = vis_x + 52. + gap;
        let big_x = sml_x + 34. + (gap - 1.).max(4.);
        let opt_x = big_x + 34. + gap;
        let home_x = wf - pad - 79.;
        let bm_x = home_x - row1_gap - 36.;
        Self {
            width: w,
            height: COMPACT_BAR_HEIGHT,
            compact: true,
            brand: (pad + 1., 9., 32.),
            meter_erase: ((pad - 1.) as i32, 7, 36, 36),
            listen: ButtonBox { x: lis_x, y: 8., w: lis_w, h: 34., r: 11. },
            record: ButtonBox { x: rec_x, y: 8., w: rec_w, h: 34., r: 11. },
            visibility: ButtonBox { x: vis_x, y: 55., w: 52., h: 32., r: 9. },
            smaller: ButtonBox { x: sml_x, y: 55., w: 34., h: 32., r: 9. },
            bigger: ButtonBox { x: big_x, y: 55., w: 34., h: 32., r: 9. },
            options: ButtonBox { x: opt_x, y: 55., w: 38., h: 32., r: 9. },
            bookmark: ButtonBox { x: bm_x, y: 54., w: 36., h: 34., r: 11. },
            home: ButtonBox { x: home_x, y: 54., w: 79., h: 34., r: 11. },
        }
    }

    pub fn button_box(&self, button: Control) -> Option<ButtonBox> {
        match button {
            Control::Listen => Some(self.listen),
            Control::Record => Some(self.record),
            Control::Visibility => Some(self.visibility),
            Control::Smaller => Some(self.smaller),
            Control::Bigger => Some(self.bigger),
            Control::Options => Some(self.options),
            Control::Bookmark => Some(self.bookmark),
            Control::Home => Some(self.home),
            Control::Drag | Control::None => None,
        }
    }
}
pub unsafe fn app_icon() -> HICON {
    use std::sync::OnceLock;
    static ICON: OnceLock<usize> = OnceLock::new();
    *ICON.get_or_init(|| {
        let c = Canvas::new(48, 48);
        c.brand(0., 0., 48., 0.);
        GdipFlush(c.g, 1);
        let mask = CreateBitmap(48, 48, 1, 1, [0u8; 288].as_ptr().cast());
        let info = ICONINFO {
            fIcon: 1,
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask,
            hbmColor: c.bitmap,
        };
        let icon = CreateIconIndirect(&info);
        DeleteObject(mask);
        icon as usize
    }) as _
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Control {
    Drag,
    Listen,
    Record,
    Visibility,
    Smaller,
    Bigger,
    Options,
    Bookmark,
    Home,
    None,
}
pub fn control(x: i32) -> Control {
    match x {
        0..=145 => Control::Drag,
        146..=224 => Control::Listen,
        225..=334 => Control::Record,
        335..=388 => Control::Visibility,
        389..=420 => Control::Smaller,
        421..=453 => Control::Bigger,
        454..=495 => Control::Options,
        496..=535 => Control::Bookmark,
        536..624 => Control::Home,
        _ => Control::None,
    }
}
pub fn control_at(bar_w: i32, x: i32, y: i32) -> Control {
    if bar_w >= WIDTH {
        return if (0..BAR_HEIGHT).contains(&y) {
            control(x)
        } else {
            Control::None
        };
    }
    let layout = BarLayout::for_width(bar_w);
    if !(0..layout.width).contains(&x) || !(0..layout.height).contains(&y) {
        return Control::None;
    }
    for (button, rect) in [
        (Control::Listen, layout.listen),
        (Control::Record, layout.record),
        (Control::Visibility, layout.visibility),
        (Control::Smaller, layout.smaller),
        (Control::Bigger, layout.bigger),
        (Control::Options, layout.options),
        (Control::Bookmark, layout.bookmark),
        (Control::Home, layout.home),
    ] {
        if rect.contains(x, y) {
            return button;
        }
    }
    Control::Drag
}
#[derive(PartialEq, Eq, Clone, Copy)]
pub struct BarStyle {
    pub live: bool,
    pub hide: bool,
    pub recording: Option<usize>,
    pub hover: Control,
    pub focus: Control,
    pub bookmark: Option<bool>,
}
impl BarStyle {
    unsafe fn draw(self, state: &str, level: f32) -> Canvas {
        self.draw_width(state, level, WIDTH)
    }
    pub(crate) unsafe fn draw_width(self, state: &str, level: f32, width: i32) -> Canvas {
        player_bar_for_width(
            state,
            self.live,
            self.hide,
            level,
            self.recording,
            self.hover,
            self.focus,
            self.bookmark,
            width,
        )
    }
}
struct BarFrame {
    state: String,
    style: BarStyle,
    width: i32,
    level: f32,
    image: Canvas,
}
#[derive(Default)]
pub struct PlayerBar(Option<BarFrame>);
impl PlayerBar {
    pub unsafe fn render(&mut self, state: &str, style: BarStyle, level: f32) -> &Canvas {
        self.render_width(state, style, level, WIDTH)
    }
    pub unsafe fn render_width(
        &mut self,
        state: &str,
        style: BarStyle,
        level: f32,
        width: i32,
    ) -> &Canvas {
        let layout = BarLayout::for_width(width);
        let level = if style.live { level.clamp(0., 1.) } else { 0. };
        if !self
            .0
            .as_ref()
            .is_some_and(|f| f.style == style && f.state == state && f.width == layout.width)
        {
            self.0 = Some(BarFrame {
                state: state.to_owned(),
                style,
                width: layout.width,
                level,
                image: style.draw_width(state, level, layout.width),
            });
        }
        let frame = self.0.as_mut().unwrap();
        if frame.level != level {
            // Erase the antialiased edges too. Painting over the old logo
            // directly would leave a ghost when the waveform shrinks.
            let (ex, ey, ew, eh) = layout.meter_erase;
            let (bx, by, bs) = layout.brand;
            let mut brush = null_mut();
            GdipCreateSolidFill(BAR_PAPER, &mut brush);
            GdipSetSmoothingMode(frame.image.g, SmoothingModeNone);
            GdipFillRectangleI(frame.image.g, brush.cast(), ex, ey, ew, eh);
            GdipSetSmoothingMode(frame.image.g, SmoothingModeAntiAlias);
            GdipDeleteBrush(brush.cast());
            frame.image.brand(bx, by, bs, level);
            frame.level = level;
        }
        &frame.image
    }
}
const BAR_PAPER: u32 = 0xfff8f8f5;

fn control_rect(button: Control) -> Option<(f32, f32, f32, f32, f32)> {
    match button {
        Control::Listen => Some((148., 9., 74., 36., 12.)),
        Control::Record => Some((229., 9., 102., 36., 12.)),
        Control::Visibility => Some((338., 11., 48., 32., 9.)),
        Control::Smaller => Some((389.5, 11., 31., 32., 9.)),
        Control::Bigger => Some((421.5, 11., 31., 32., 9.)),
        Control::Options => Some((458., 11., 34., 32., 9.)),
        Control::Bookmark => Some((497., 9., 36., 36., 12.)),
        Control::Home => Some((536., 9., 79., 36., 12.)),
        Control::Drag | Control::None => None,
    }
}

pub unsafe fn toolbar(state: &str, live: bool, hide: bool, level: f32) -> Canvas {
    player_bar(state, live, hide, level, None, Control::None, None)
}
pub unsafe fn player_bar(
    state: &str,
    live: bool,
    hide: bool,
    level: f32,
    recording: Option<usize>,
    hover: Control,
    bookmark: Option<bool>,
) -> Canvas {
    player_bar_with_focus(
        state,
        live,
        hide,
        level,
        recording,
        hover,
        Control::None,
        bookmark,
    )
}
#[allow(clippy::too_many_arguments)]
pub unsafe fn player_bar_with_focus(
    state: &str,
    live: bool,
    hide: bool,
    level: f32,
    recording: Option<usize>,
    hover: Control,
    focus: Control,
    bookmark: Option<bool>,
) -> Canvas {
    let c = Canvas::paper(WIDTH, BAR_HEIGHT);
    let loading = state.starts_with("Warming");
    let failed = state == "Load failed";
    let review = state == "Review";
    let border = if failed {
        0xc8cf3d32
    } else if live {
        0xa0126857
    } else if loading {
        0x685a6c73
    } else {
        0x68203940
    };
    c.rounded(0., 0., 624., 54., 19., border);
    c.rounded(1., 1., 622., 52., 18., BAR_PAPER);
    c.brand(12., 10., 34., if live { level } else { 0. });
    c.left("KotoBar", 56., 17.5, 15.5, INK, true);
    let (dot_color, status_color) = if failed || state == "Save failed" {
        (CORAL, CORAL)
    } else if loading {
        (0xffb56e08, 0xff824e05)
    } else if state == "Audio on" || state == "Audio ready" {
        (CORAL, CORAL)
    } else if live {
        (GREEN, GREEN)
    } else if review {
        (0xff1c5f72, 0xff1c5f72)
    } else {
        (0xff8a9a9e, 0xff516369)
    };
    if live && !failed && !loading {
        c.pill(54., 32., 10., 10., 0x34126857);
    }
    c.pill(56., 34., 6., 6., dot_color);
    c.fitted_left(state, 66., 37., 11., 76., status_color, true, false);
    c.rounded(
        148.,
        9.,
        74.,
        36.,
        12.,
        if loading {
            0xffe6ebe8
        } else if failed {
            if hover == Control::Listen {
                0xffb22d23
            } else {
                CORAL
            }
        } else if live {
            if hover == Control::Listen {
                0xff0e5446
            } else {
                GREEN
            }
        } else if hover == Control::Listen {
            0xff255364
        } else {
            INK
        },
    );
    if loading {
        c.rounded_stroke(148.5, 9.5, 73., 35., 11.5, 0xffcdd6d2, 1.);
    }
    if !loading && !failed {
        if live {
            c.rounded(159., 22., 10., 10., 2., 0xffffffff)
        } else {
            c.icon(Icon::Audio, 162., 27., 14., 0xffffffff)
        }
    }
    c.text(
        if loading {
            "Loading"
        } else if failed {
            "Retry"
        } else if live {
            "Stop"
        } else {
            "Listen"
        },
        if loading || failed { 185. } else { 194. },
        27.,
        14.,
        if loading { 0xff4f5f64 } else { 0xffffffff },
        true,
        false,
    );
    let saving = recording.is_some();
    let color = if saving {
        0xffffffff
    } else if loading || failed {
        0xff94a1a0
    } else {
        CORAL
    };
    c.rounded(
        229.,
        9.,
        102.,
        36.,
        12.,
        if saving {
            if hover == Control::Record {
                0xffaf2921
            } else {
                CORAL
            }
        } else if loading || failed {
            0xffecefec
        } else if hover == Control::Record {
            0xfffad6ce
        } else {
            0xfffcebe7
        },
    );
    if let Some(n) = recording {
        c.rounded(240., 22., 10., 10., 2., color);
        c.text(
            &format!("Save · {}", n),
            289.,
            27.,
            if n > 999 { 11.5 } else { 13. },
            color,
            true,
            false,
        );
    } else {
        c.pill(242., 21., 12., 12., color);
        c.text(
            "Record",
            290.,
            27.,
            14.,
            if loading || failed {
                0xff68777a
            } else {
                0xff9e2a22
            },
            true,
            false,
        );
    }
    // Subtle hairline dividers separate transport, caption display, and study actions.
    c.rounded(334., 16., 1., 22., 0.5, 0xffdce3df);
    c.rounded(494.5, 16., 1., 22., 0.5, 0xffdce3df);
    for (button, s, x, w, z) in [
        (
            Control::Visibility,
            if hide { "Show" } else { "Hide" },
            362.,
            48.,
            13.,
        ),
        (Control::Smaller, "−", 405., 31., 19.),
        (Control::Bigger, "+", 437., 31., 18.),
        (Control::Options, "•••", 475., 34., 13.),
    ] {
        let active_hide = button == Control::Visibility && hide;
        if hover == button {
            c.rounded(
                x - w / 2.,
                11.,
                w,
                32.,
                9.,
                if active_hide { 0xffcfe2db } else { 0xffe1eae7 },
            )
        } else if active_hide {
            c.rounded(x - w / 2., 11., w, 32., 9., 0xffe1ece8)
        }
        c.text(s, x, 27., z, if active_hide { GREEN } else { INK }, true, false);
    }
    if hover == Control::Bookmark || bookmark == Some(true) {
        c.rounded(497., 9., 36., 36., 12., 0xffffebc6)
    }
    c.star(
        515.,
        27.,
        match bookmark {
            None => 0xffadb9b8,
            Some(false) => INK,
            Some(true) => 0xffac5f0a,
        },
        bookmark == Some(true),
    );
    c.rounded(
        536.,
        9.,
        79.,
        36.,
        12.,
        if hover == Control::Home {
            0xffc6e5db
        } else {
            0xffe3efea
        },
    );
    c.icon(Icon::Home, 553., 27., 16., GREEN);
    c.text("Home", 587., 27., 13., GREEN, true, false);
    if let Some((x, y, w, h, r)) = control_rect(focus) {
        let dark_fill = (focus == Control::Listen && !loading) || (focus == Control::Record && saving);
        if dark_fill {
            c.rounded_stroke(x + 1., y + 1., w - 2., h - 2., (r - 1.).max(2.), 0xdcffffff, 1.5);
        }
        c.rounded_stroke(x - 1.5, y - 1.5, w + 3., h + 3., r + 1.5, 0xff0e6957, 2.);
    }
    c
}

#[allow(clippy::too_many_arguments)]
pub unsafe fn player_bar_for_width(
    state: &str,
    live: bool,
    hide: bool,
    level: f32,
    recording: Option<usize>,
    hover: Control,
    focus: Control,
    bookmark: Option<bool>,
    width: i32,
) -> Canvas {
    if width >= WIDTH {
        return player_bar_with_focus(
            state, live, hide, level, recording, hover, focus, bookmark,
        );
    }
    let layout = BarLayout::for_width(width);
    let c = Canvas::paper(layout.width, layout.height);
    let wf = layout.width as f32;
    let hf = layout.height as f32;
    let loading = state.starts_with("Warming");
    let failed = state == "Load failed";
    let review = state == "Review";
    let border = if failed {
        0xc8cf3d32
    } else if live {
        0xa0126857
    } else if loading {
        0x685a6c73
    } else {
        0x68203940
    };
    c.rounded(0., 0., wf, hf, 18., border);
    c.rounded(1., 1., wf - 2., hf - 2., 17., BAR_PAPER);
    let (bx, by, bs) = layout.brand;
    c.brand(bx, by, bs, if live { level } else { 0. });
    let text_x = bx + bs + 7.;
    c.left("KotoBar", text_x, 16.5, 14.5, INK, true);
    let (dot_color, status_color) = if failed || state == "Save failed" {
        (CORAL, CORAL)
    } else if loading {
        (0xffb56e08, 0xff824e05)
    } else if state == "Audio on" || state == "Audio ready" {
        (CORAL, CORAL)
    } else if live {
        (GREEN, GREEN)
    } else if review {
        (0xff1c5f72, 0xff1c5f72)
    } else {
        (0xff8a9a9e, 0xff516369)
    };
    if live && !failed && !loading {
        c.pill(text_x - 2., 30., 10., 10., 0x34126857);
    }
    c.pill(text_x, 32., 6., 6., dot_color);
    let status_max = (layout.listen.x - (text_x + 10.) - 6.).max(24.);
    c.fitted_left(state, text_x + 10., 35., 11., status_max, status_color, true, false);

    // Row 1: Primary transport controls (Listen/Stop + Record/Save).
    let lb = layout.listen;
    let lcy = lb.y + lb.h / 2.;
    c.rounded(
        lb.x,
        lb.y,
        lb.w,
        lb.h,
        lb.r,
        if loading {
            0xffe6ebe8
        } else if failed {
            if hover == Control::Listen {
                0xffb22d23
            } else {
                CORAL
            }
        } else if live {
            if hover == Control::Listen {
                0xff0e5446
            } else {
                GREEN
            }
        } else if hover == Control::Listen {
            0xff255364
        } else {
            INK
        },
    );
    if loading {
        c.rounded_stroke(lb.x + 0.5, lb.y + 0.5, lb.w - 1., lb.h - 1., lb.r - 0.5, 0xffcdd6d2, 1.);
    }
    if !loading && !failed {
        if live {
            c.rounded(lb.x + 11., lcy - 5., 10., 10., 2., 0xffffffff)
        } else {
            c.icon(Icon::Audio, lb.x + 14., lcy, 14., 0xffffffff)
        }
    }
    c.text(
        if loading {
            "Loading"
        } else if failed {
            "Retry"
        } else if live {
            "Stop"
        } else {
            "Listen"
        },
        if loading || failed {
            lb.x + lb.w / 2.
        } else {
            lb.x + lb.w / 2. + 9.
        },
        lcy,
        14.,
        if loading { 0xff4f5f64 } else { 0xffffffff },
        true,
        false,
    );

    let rb = layout.record;
    let rcy = rb.y + rb.h / 2.;
    let saving = recording.is_some();
    let color = if saving {
        0xffffffff
    } else if loading || failed {
        0xff94a1a0
    } else {
        CORAL
    };
    c.rounded(
        rb.x,
        rb.y,
        rb.w,
        rb.h,
        rb.r,
        if saving {
            if hover == Control::Record {
                0xffaf2921
            } else {
                CORAL
            }
        } else if loading || failed {
            0xffecefec
        } else if hover == Control::Record {
            0xfffad6ce
        } else {
            0xfffcebe7
        },
    );
    if let Some(n) = recording {
        c.rounded(rb.x + 10., rcy - 5., 10., 10., 2., color);
        c.text(
            &format!("Save · {}", n),
            rb.x + rb.w / 2. + 9.,
            rcy,
            if n > 999 { 11.5 } else { 13. },
            color,
            true,
            false,
        );
    } else {
        c.pill(rb.x + 12., rcy - 6., 12., 12., color);
        c.text(
            "Record",
            rb.x + rb.w / 2. + 10.,
            rcy,
            14.,
            if loading || failed {
                0xff68777a
            } else {
                0xff9e2a22
            },
            true,
            false,
        );
    }

    // Subtle hairline separating primary transport from display & study controls.
    c.rounded(12., 47.5, wf - 24., 1., 0.5, 0xffe0e6e2);

    // Row 2: Caption display controls on left, Bookmark & Home on right.
    for (button, s, b, z) in [
        (
            Control::Visibility,
            if hide { "Show" } else { "Hide" },
            layout.visibility,
            13.,
        ),
        (Control::Smaller, "−", layout.smaller, 19.),
        (Control::Bigger, "+", layout.bigger, 18.),
        (Control::Options, "•••", layout.options, 13.),
    ] {
        let active_hide = button == Control::Visibility && hide;
        if hover == button {
            c.rounded(
                b.x,
                b.y,
                b.w,
                b.h,
                b.r,
                if active_hide { 0xffcfe2db } else { 0xffe1eae7 },
            )
        } else if active_hide {
            c.rounded(b.x, b.y, b.w, b.h, b.r, 0xffe1ece8)
        }
        c.text(
            s,
            b.x + b.w / 2.,
            b.y + b.h / 2.,
            z,
            if active_hide { GREEN } else { INK },
            true,
            false,
        );
    }
    let opt_right = layout.options.x + layout.options.w;
    if layout.bookmark.x - opt_right >= 10. {
        let div_x = (layout.bookmark.x - 7.).max((opt_right + layout.bookmark.x) / 2.);
        c.rounded(div_x, 60., 1., 22., 0.5, 0xffdce3df);
    }
    let bm = layout.bookmark;
    if hover == Control::Bookmark || bookmark == Some(true) {
        c.rounded(bm.x, bm.y, bm.w, bm.h, bm.r, 0xffffebc6)
    }
    c.star(
        bm.x + bm.w / 2.,
        bm.y + bm.h / 2.,
        match bookmark {
            None => 0xffadb9b8,
            Some(false) => INK,
            Some(true) => 0xffac5f0a,
        },
        bookmark == Some(true),
    );
    let hb = layout.home;
    let hcy = hb.y + hb.h / 2.;
    c.rounded(
        hb.x,
        hb.y,
        hb.w,
        hb.h,
        hb.r,
        if hover == Control::Home {
            0xffc6e5db
        } else {
            0xffe3efea
        },
    );
    c.icon(Icon::Home, hb.x + 17., hcy, 16., GREEN);
    c.text("Home", hb.x + 51., hcy, 13., GREEN, true, false);
    if let Some(b) = layout.button_box(focus) {
        let dark_fill = (focus == Control::Listen && !loading) || (focus == Control::Record && saving);
        if dark_fill {
            c.rounded_stroke(b.x + 1., b.y + 1., b.w - 2., b.h - 2., (b.r - 1.).max(2.), 0xdcffffff, 1.5);
        }
        c.rounded_stroke(b.x - 1.5, b.y - 1.5, b.w + 3., b.h + 3., b.r + 1.5, 0xff0e6957, 2.);
    }
    c
}

pub unsafe fn captions(words: &[Word], en: &str, width: i32, requested: f32) -> (Canvas, i32) {
    themed_captions(words, en, width, requested, false)
}
pub unsafe fn themed_captions(
    words: &[Word],
    en: &str,
    width: i32,
    requested: f32,
    paper: bool,
) -> (Canvas, i32) {
    let (base, step, size) = readings(words, usize::MAX, width, requested, paper);
    if en.is_empty() {
        let h = base.h;
        return (base, h);
    }
    let image = with_english(&base, en, step, size);
    let h = image.h;
    (image, h)
}

#[derive(Default)]
pub struct LiveCaption {
    /// Predicted words after the caption, drawn dimmed.
    ghost: String,
    /// Cache key, words, and how many of them have been heard in full.
    words: Option<(String, Vec<Word>, usize)>,
    base: Option<((String, i32, f32), Canvas, f32, f32)>,
    translated: Option<(String, Canvas)>,
    #[cfg(test)]
    pub(crate) full_renders: usize,
}
impl LiveCaption {
    pub unsafe fn warm(reader: &crate::reading::Reader) {
        Self::default().render(reader, "日本語", "Japanese", WIDTH, 23.);
    }
    #[cfg(test)]
    pub fn english_reserve(&self) -> i32 {
        self.base
            .as_ref()
            .map(|(_, _, step, _)| step.ceil() as i32 + 4)
            .unwrap_or(0)
    }
    pub fn set_ghost(&mut self, ghost: &str) {
        if self.ghost != ghost {
            self.ghost = ghost.to_owned();
        }
    }
    // A predicted tail gets its own key, so history never archives a guess.
    fn key(&self, jp: &str) -> String {
        if self.ghost.is_empty() {
            jp.to_owned()
        } else {
            format!("{jp}\0{}", self.ghost)
        }
    }
    fn ensure_words(&mut self, reader: &crate::reading::Reader, jp: &str) {
        let key = self.key(jp);
        if self.words.as_ref().is_some_and(|(text, ..)| *text == key) {
            return;
        }
        // Read the whole line at once: a word split at the boundary would get
        // the wrong reading.
        let words = reader.words(&format!("{jp}{}", self.ghost));
        let solid = if self.ghost.is_empty() {
            words.len()
        } else {
            let count = |s: &str| s.chars().filter(|c| !c.is_whitespace()).count();
            let heard = count(jp);
            let mut seen = 0;
            words
                .iter()
                .take_while(|w| {
                    seen += count(&w[0]);
                    seen <= heard
                })
                .count()
        };
        self.words = Some((key, words, solid));
    }
    pub unsafe fn fit_size(
        &mut self,
        reader: &crate::reading::Reader,
        jp: &str,
        en: &str,
        translate: bool,
        width: i32,
        requested: f32,
        max_h: i32,
    ) -> (f32, i32, i32) {
        self.ensure_words(reader, jp);
        let words = &self.words.as_ref().unwrap().1;
        let mut candidate = requested;
        loop {
            let layout = layout_readings(words, width, candidate, false);
            let en_h = if !en.is_empty() {
                let (_, lines) = wrap_english_lines(en, width, layout.fonts[2]);
                (lines.len() as f32 * layout.step).ceil() as i32 + 4
            } else {
                0
            };
            let live_h = layout.height + en_h;
            let live_slot_h = if translate && en.is_empty() {
                live_h + layout.step.ceil() as i32 + 4
            } else {
                live_h
            };
            if live_slot_h <= max_h || layout.size <= 16. {
                return (candidate, live_h, live_slot_h);
            }
            candidate = (layout.size - 2.).max(16.);
        }
    }

    pub unsafe fn render(
        &mut self,
        reader: &crate::reading::Reader,
        jp: &str,
        en: &str,
        width: i32,
        size: f32,
    ) -> (&Canvas, i32) {
        let key = self.key(jp);
        if !self
            .base
            .as_ref()
            .is_some_and(|((text, w, s), ..)| *text == key && *w == width && *s == size)
        {
            self.ensure_words(reader, jp);
            let (_, words, solid) = self.words.as_ref().unwrap();
            let (image, step, font) = readings(words, *solid, width, size, false);
            #[cfg(test)]
            {
                self.full_renders += 1;
            }
            self.base = Some(((key, width, size), image, step, font));
            self.translated = None;
        }
        let (_, base, step, font) = self.base.as_ref().unwrap();
        if en.is_empty() {
            return (base, base.h);
        }
        if !self.translated.as_ref().is_some_and(|(text, _)| text == en) {
            self.translated = Some((en.to_owned(), with_english(base, en, *step, *font)));
            #[cfg(test)]
            {
                self.full_renders += 1;
            }
        }
        let (_, image) = self.translated.as_ref().unwrap();
        (image, image.h)
    }
}

const GHOST_ALPHA: u32 = 0x73000000;
struct ReadingsLayout {
    spans: Vec<f32>,
    rows: Vec<(usize, usize, f32)>,
    fonts: [f32; 4],
    max_span: f32,
    word_pad: f32,
    size: f32,
    step: f32,
    group: f32,
    height: i32,
}

unsafe fn layout_readings(
    words: &[Word],
    width: i32,
    requested: f32,
    paper: bool,
) -> ReadingsLayout {
    let mut size = requested;
    let (spans, rows, fonts, max_span, word_pad) = loop {
        let fonts = [size, size * 0.84, size * 0.78, size * 0.68];
        let inset = if paper { 8. } else { (size * 0.45).max(12.) };
        let max_span = (width as f32 - inset * 2.).max(1.);
        let word_pad = (size * 0.62).max(11.5);
        let spans: Vec<f32> = words
            .iter()
            .map(|w| {
                ((0..4)
                    .map(|j| measure_text(&w[j], fonts[j], j == 0, true))
                    .fold(0., f32::max)
                    + word_pad)
                    .min(max_span)
            })
            .collect();
        let mut rows = vec![];
        let mut used = 0.;
        let mut start = 0;
        for (i, span) in spans.iter().enumerate() {
            if used + span > max_span && i > start {
                rows.push((start, i, used));
                start = i;
                used = 0.;
            }
            used += span;
        }
        rows.push((start, words.len(), used));
        if rows.len() <= 2 || size <= 16. {
            break (spans, rows, fonts, max_span, word_pad);
        }
        size -= 2.;
    };
    let step = size * 1.39;
    let group = step * 4. + 10.;
    let height = (rows.len() as f32 * group + 4.).ceil() as i32;
    ReadingsLayout {
        spans,
        rows,
        fonts,
        max_span,
        word_pad,
        size,
        step,
        group,
        height,
    }
}

unsafe fn readings(
    words: &[Word],
    solid: usize,
    width: i32, requested: f32, paper: bool) -> (Canvas, f32, f32) {
    let layout = layout_readings(words, width, requested, paper);
    let mut c = Canvas::new(width, layout.height);
    c.paper = paper;
    let palette = if paper {
        [
            0xff087965, 0xffc54432, 0xff5e51bd, 0xff176caa, 0xffa63868, 0xff7d5e0b,
        ]
    } else {
        [
            0xff53f2d2, 0xffffc379, 0xffa7b9ff, 0xffff91b4, 0xff67d8ff, 0xffe1f66b,
        ]
    };
    let mut y = layout.step / 2. + 4.;
    for (start, end, used) in layout.rows {
        let mut x = (width as f32 - used) / 2.;
        for i in start..end {
            for j in 0..4 {
                let mut font = layout.fonts[j];
                if layout.spans[i] >= layout.max_span {
                    // Keep short fields at their original size. Only the field
                    // that exceeded a full row needs to be fitted.
                    let actual = c.text(&words[i][j], 0., 0., font, 0, j == 0, true);
                    font *= ((layout.spans[i] - layout.word_pad).max(1.) / actual.max(1.)).min(1.);
                }
                c.text(
                    &words[i][j],
                    x + layout.spans[i] / 2.,
                    y + layout.step * j as f32,
                    font,
                    if i < solid {
                        palette[i % 6]
                    } else {
                        palette[i % 6] & 0x00ffffff | GHOST_ALPHA
                    },
                    j == 0,
                    true,
                );
            }
            x += layout.spans[i];
        }
        y += layout.group;
    }
    (c, layout.step, layout.fonts[2])
}

// Keep shaping work local to a single line, even for unspaced names and
// long translations. All indexes used for slicing are UTF-8 boundaries.
fn wrap_lines<'a>(text: &'a str, guess: usize, mut fits: impl FnMut(&str) -> bool) -> Vec<&'a str> {
    let mut lines = Vec::new();
    for paragraph in text.lines().map(str::trim).filter(|s| !s.is_empty()) {
        let mut rest = paragraph;
        let step = guess.max(1);
        // Short sentences are by far the most common case.
        if rest.len() <= step * 2 && fits(rest) {
            lines.push(rest);
            continue;
        }
        let mut boundaries = vec![0];
        while !rest.is_empty() {
            boundaries.truncate(1);
            let mut chars = rest.char_indices();
            let mut low = 0;
            let mut high;
            let mut size = step;
            loop {
                for (i, c) in chars.by_ref().take(size) {
                    boundaries.push(i + c.len_utf8());
                }
                high = boundaries.len() - 1;
                let prefix = &rest[..boundaries[high]];
                if !fits(prefix) {
                    break;
                }
                low = high;
                if prefix.len() == rest.len() {
                    break;
                }
                size *= 2;
            }
            // Probe whole words first. Only split a token if it cannot fit by itself.
            let max = boundaries[high];
            let mut end = if low == high { max } else { 0 };
            if end == 0 {
                let stops = rest[..max]
                    .match_indices(char::is_whitespace)
                    .map(|(i, _)| i)
                    .collect::<Vec<_>>();
                let count = stops.partition_point(|&i| i <= boundaries[low] || fits(&rest[..i]));
                if count > 0 {
                    end = stops[count - 1];
                }
            }
            if end == 0 {
                while high > low + 1 {
                    let mid = low + (high - low) / 2;
                    if fits(&rest[..boundaries[mid]]) {
                        low = mid;
                    } else {
                        high = mid;
                    }
                }
                end = boundaries[low.max(1)];
            }
            lines.push(rest[..end].trim_end());
            rest = rest[end..].trim_start();
        }
    }
    lines
}

unsafe fn wrap_english_lines(en: &str, width: i32, font: f32) -> (f32, Vec<&str>) {
    let available = (width as f32 - (font * 0.9).max(20.)).max(1.);
    let lines = wrap_lines(en, (available / (font * 0.5)).ceil() as usize, |s| {
        measure_text(s, font, true, true) <= available
    });
    (available, lines)
}

unsafe fn with_english(base: &Canvas, en: &str, step: f32, font: f32) -> Canvas {
    let width = base.w;
    let (available, lines) = wrap_english_lines(en, width, font);
    let mut c = Canvas::new(width, base.h + (lines.len() as f32 * step).ceil() as i32 + 4);
    c.paper = base.paper;
    GdipFlush(base.g, 1);
    GdipDrawImageRectI(c.g, base.b.cast(), 0, 0, width, base.h);
    let mut y = base.h as f32 + step / 2.;
    for line in lines {
        // wrap_lines forces progress on an individually oversized character.
        let fitted = if line.chars().nth(1).is_none() {
            let actual = c.text(line, 0., 0., font, 0, true, true);
            font * (available / actual.max(1.)).min(1.)
        } else {
            font
        };
        c.text(
            line,
            width as f32 / 2.,
            y - 1.,
            fitted,
            if base.paper { 0xff172d38 } else { 0xfff7f9fc },
            true,
            true,
        );
        y += step;
    }
    c
}

// Stack completed groups below the current line, newest first.
// A group stays intact so Japanese and readings never separate.
#[derive(Default)]
pub struct Sidebar {
    cards: std::collections::VecDeque<((String, String), Canvas)>,
    layout: (i32, f32),
}
impl Sidebar {
    // Move the already displayed bitmap into history when a new phrase starts.
    pub fn archive(
        &mut self,
        current: &mut LiveCaption,
        last: Option<&(String, String)>,
        next: &str,
    ) {
        let Some(row) = last else { return };
        let Some(((jp, width, size), ..)) = current.base.as_ref() else {
            return;
        };
        if jp != &row.0 || jp == next {
            return;
        }
        let layout = (*width, *size);
        let image = if row.1.is_empty() {
            current.base.take().unwrap().1
        } else if current
            .translated
            .as_ref()
            .is_some_and(|(en, _)| en == &row.1)
        {
            current.translated.take().unwrap().1
        } else {
            return;
        };
        *current = LiveCaption::default();
        if self.layout != layout {
            self.layout = layout;
            self.cards.clear();
        }
        self.cards.retain(|(key, _)| key != row);
        self.cards.push_front((row.clone(), image));
        self.cards.truncate(12);
    }
    pub unsafe fn render(
        &mut self,
        reader: &crate::reading::Reader,
        rows: &[(String, String)],
        width: i32,
        height: i32,
        size: f32,
    ) -> Canvas {
        if self.layout != (width, size) {
            self.cards.clear();
            self.layout = (width, size)
        }
        let canvas = Canvas::new(width, height);
        GdipGraphicsClear(canvas.g, 0);
        let mut top = 0;
        for (order, row) in rows.iter().rev().enumerate() {
            if height - top < 90 {
                break;
            }
            if let Some(i) = self.cards.iter().position(|(key, _)| key == row) {
                let hit = self.cards.remove(i).unwrap();
                self.cards.push_front(hit);
            } else {
                let words = reader.words(&row.0);
                let (card, _) = captions(&words, &row.1, width, size);
                self.cards.push_front((row.clone(), card));
                self.cards.truncate(12);
            }
            let card = &self.cards[0].1;
            let card_height = card.h;
            if top + card_height > height {
                break;
            }
            // Gently recede archived history below the active live caption while keeping glyphs crisp.
            let alpha = if order == 0 { 222 } else { 208 };
            canvas.blit_alpha(card, top, alpha);
            top += card_height + 16;
        }
        canvas
    }
}

#[cfg(test)]
#[path = "../tests/unit/paint.rs"]
mod paint_tests;
