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
type Paths = std::collections::HashMap<(String, u32, bool, bool), Glyphs>;
thread_local! {
    static PATHS: std::cell::RefCell<Paths> = std::cell::RefCell::new(Paths::new());
    #[cfg(test)]
    static UNCACHED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
pub struct Canvas {
    paper: bool,
    pixels: *const u8,
    g: *mut GpGraphics,
    b: *mut GpBitmap,
    font: *mut GpFontFamily,
    ui: *mut GpFontFamily,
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
        let w = self.text(s, 0., 0., z, 0, bold, false);
        self.text(s, x + w / 2., y, z, color, bold, false);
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
        let mut font = null_mut();
        let mut ui = null_mut();
        GdipCreateFontFamilyFromName(wide("Yu Gothic UI").as_ptr(), null_mut(), &mut font);
        GdipCreateFontFamilyFromName(wide("Segoe UI").as_ptr(), null_mut(), &mut ui);
        if font.is_null() {
            GdipCreateFontFamilyFromName(wide("Meiryo").as_ptr(), null_mut(), &mut font);
        }
        Self {
            paper: false,
            pixels: pixels.cast(),
            g,
            b,
            font,
            ui,
            dc,
            old,
            bitmap,
            w,
            h,
        }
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
            #[cfg(test)]
            if UNCACHED.get() {
                paths.clear();
            }
            if paths.len() >= 512 {
                paths.clear();
            }
            let caption = outline && !self.font.is_null();
            let glyphs = paths
                .entry((s.to_owned(), size.to_bits(), bold, caption))
                .or_insert_with(|| {
                    let mut path = null_mut();
                    GdipCreatePath(FillModeWinding, &mut path);
                    let font = if outline && !self.font.is_null() {
                        self.font
                    } else {
                        self.ui
                    };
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
                    Glyphs { path, bounds }
                });
            let path = glyphs.path;
            let bounds = &glyphs.bounds;
            if col != 0 {
                GdipTranslateWorldTransform(
                    self.g,
                    x - bounds.X - bounds.Width / 2.,
                    y - bounds.Y - bounds.Height / 2.,
                    0,
                );
                if outline && !self.paper {
                    let mut pen = null_mut();
                    GdipCreatePen1(0xff10121a, (size * 0.14).max(2.5), UnitPixel, &mut pen);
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
        GdipFlush(self.g, 1);
        let blend = BLENDFUNCTION {
            BlendOp: 0,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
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
}
impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            GdipDeleteGraphics(self.g);
            GdipDisposeImage(self.b.cast());
            GdipDeleteFontFamily(self.font);
            GdipDeleteFontFamily(self.ui);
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
const INK: u32 = 0xff172d38;
const GREEN: u32 = 0xff126857;
const CORAL: u32 = 0xffcf3d32;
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
#[derive(PartialEq, Eq, Clone, Copy)]
pub struct BarStyle {
    pub live: bool,
    pub hide: bool,
    pub recording: Option<usize>,
    pub hover: Control,
    pub bookmark: Option<bool>,
}
impl BarStyle {
    unsafe fn draw(self, state: &str, level: f32) -> Canvas {
        player_bar(
            state,
            self.live,
            self.hide,
            level,
            self.recording,
            self.hover,
            self.bookmark,
        )
    }
}
struct BarFrame {
    state: String,
    style: BarStyle,
    level: f32,
    image: Canvas,
}
#[derive(Default)]
pub struct PlayerBar(Option<BarFrame>);
impl PlayerBar {
    pub unsafe fn render(&mut self, state: &str, style: BarStyle, level: f32) -> &Canvas {
        let level = if style.live { level.clamp(0., 1.) } else { 0. };
        if !self
            .0
            .as_ref()
            .is_some_and(|f| f.style == style && f.state == state)
        {
            self.0 = Some(BarFrame {
                state: state.to_owned(),
                style,
                level,
                image: style.draw(state, level),
            });
        }
        let frame = self.0.as_mut().unwrap();
        if frame.level != level {
            // Erase the antialiased edges too. Painting over the old logo
            // directly would leave a ghost when the waveform shrinks.
            let mut brush = null_mut();
            GdipCreateSolidFill(BAR_PAPER, &mut brush);
            GdipSetSmoothingMode(frame.image.g, SmoothingModeNone);
            GdipFillRectangleI(frame.image.g, brush.cast(), 10, 8, 38, 38);
            GdipSetSmoothingMode(frame.image.g, SmoothingModeAntiAlias);
            GdipDeleteBrush(brush.cast());
            frame.image.brand(12., 10., 34., level);
            frame.level = level;
        }
        &frame.image
    }
}
const BAR_PAPER: u32 = 0xfff8f8f5;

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
    let c = Canvas::paper(WIDTH, BAR_HEIGHT);
    c.rounded(0., 0., 624., 54., 19., 0x70203940);
    c.rounded(1., 1., 622., 52., 18., BAR_PAPER);
    c.brand(12., 10., 34., if live { level } else { 0. });
    c.left("Kiku", 56., 18., 16., INK, true);
    let loading = state.starts_with("Warming");
    let failed = state == "Load failed";
    let status_color = if failed || state == "Audio on" || state == "Audio ready" {
        CORAL
    } else if live {
        GREEN
    } else {
        0xff516369
    };
    c.left(state, 56., 37., 11.5, status_color, true);
    c.rounded(
        148.,
        9.,
        74.,
        36.,
        12.,
        if loading {
            0xffe7eae7
        } else if hover == Control::Listen {
            0xff255364
        } else {
            INK
        },
    );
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
        if loading { 0xff57666b } else { 0xffffffff },
        true,
        false,
    );
    let saving = recording.is_some();
    let color = if saving {
        0xffffffff
    } else if loading || failed {
        0xff829391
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
            0xffe7eae7
        } else if hover == Control::Record {
            0xffffd3cd
        } else {
            0xffffe7e1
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
                0xff98635d
            } else {
                0xffa62d25
            },
            true,
            false,
        );
    }
    for (button, s, x, w, z) in [
        (
            Control::Visibility,
            if hide { "Show" } else { "Hide" },
            362.,
            52.,
            13.,
        ),
        (Control::Smaller, "−", 405., 31., 19.),
        (Control::Bigger, "+", 437., 31., 18.),
        (Control::Options, "•••", 475., 38., 13.),
    ] {
        if hover == button {
            c.rounded(x - w / 2., 11., w, 32., 9., 0xffe1eae7)
        }
        c.text(s, x, 27., z, INK, true, false);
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
    c
}
#[cfg(test)]
fn active_style() -> BarStyle {
    BarStyle {
        live: true,
        hide: false,
        recording: Some(3),
        hover: Control::None,
        bookmark: Some(false),
    }
}
#[test]
fn player_meter_matches_fresh_frames() {
    unsafe fn pixels(image: &Canvas) -> &[u8] {
        GdipFlush(image.g, 1);
        std::slice::from_raw_parts(image.pixels, (image.w * image.h * 4) as usize)
    }
    unsafe {
        init();
        let mut cached = PlayerBar::default();
        let mut style = active_style();
        for i in 0..48 {
            let state = match i {
                0..=22 => "Listening",
                23..=35 => "Bookmarked",
                36..=39 => "Audio on",
                40..=43 => "Load failed",
                _ => "Ready",
            };
            match i {
                10 => style.hover = Control::Record,
                15 => style.bookmark = Some(true),
                18 => style.hide = true,
                20 => style.recording = Some(1050),
                28 => style.recording = None,
                31 => style.hover = Control::Bookmark,
                34 => style.bookmark = None,
                40 => style.live = false,
                _ => {}
            }
            let level = [0., 1., 0., 0.87, 0.52, 0.15][i % 6];
            let fresh = style.draw(state, level);
            let frame = cached.render(state, style, level);
            if let Some(n) = pixels(frame)
                .iter()
                .zip(pixels(&fresh))
                .position(|(a, b)| a != b)
            {
                panic!(
                    "Mismatch frame {i}, x={} y={}",
                    n / 4 % WIDTH as usize,
                    n / 4 / WIDTH as usize
                );
            }
        }
    }
}
#[test]
#[ignore = "Compares live meter painting costs"]
fn player_meter_throughput() {
    unsafe {
        init();
        let style = active_style();
        let mut cached = PlayerBar::default();
        let mut timings = [Vec::new(), Vec::new()];
        for i in 0..510 {
            let level = (i * 37 % 101) as f32 / 100.;
            for mode in [i % 2, 1 - i % 2] {
                let start = std::time::Instant::now();
                if mode == 0 {
                    let frame = style.draw("Listening", level);
                    GdipFlush(frame.g, 1);
                } else {
                    let frame = cached.render("Listening", style, level);
                    GdipFlush(frame.g, 1);
                }
                if i >= 10 {
                    timings[mode].push(start.elapsed().as_nanos());
                }
            }
        }
        for (name, values) in ["fresh", "cached"].into_iter().zip(&mut timings) {
            values.sort_unstable();
            println!(
                "METER {name} median {} ns p95 {} ns",
                values[250], values[474]
            );
        }
    }
}
#[test]
fn toolbar_controls() {
    use Control::{Listen, Options, Record};
    assert_eq!(control(185), Listen);
    assert_eq!(control(279), Record);
    assert_eq!(control(475), Options);
    assert_eq!(control(513), Control::Bookmark);
    assert_eq!(control(560), Control::Home);
    if let std::result::Result::Ok(path) = std::env::var("KIKU_STUDY_PREVIEW") {
        unsafe {
            init();
            for (name, live, count) in [
                ("idle", false, None),
                ("live", true, Some(13)),
                ("failed", false, None),
                ("loading", false, None),
            ] {
                player_bar(
                    if name == "failed" {
                        "Load failed"
                    } else if name == "loading" {
                        "Warming up…"
                    } else if live {
                        "Listening"
                    } else {
                        "Ready"
                    },
                    live,
                    false,
                    0.5,
                    count,
                    Control::None,
                    live.then_some(true),
                )
                .export(std::path::Path::new(&path).join(format!("bar-{name}.raw")))
                .unwrap();
            }
        }
    }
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
    let (base, step, size) = readings(words, width, requested, paper);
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
    base: Option<((String, i32, f32), Canvas, f32, f32)>,
    translated: Option<(String, Canvas)>,
}
impl LiveCaption {
    pub unsafe fn warm(reader: &crate::reading::Reader) {
        Self::default().render(reader, "日本語", "Japanese", WIDTH, 23.);
    }

    pub unsafe fn render(
        &mut self,
        reader: &crate::reading::Reader,
        jp: &str,
        en: &str,
        width: i32,
        size: f32,
    ) -> (&Canvas, i32) {
        if !self
            .base
            .as_ref()
            .is_some_and(|((text, w, s), ..)| text == jp && *w == width && *s == size)
        {
            let (image, step, font) = readings(&reader.words(jp), width, size, false);
            self.base = Some(((jp.to_owned(), width, size), image, step, font));
            self.translated = None;
        }
        let (_, base, step, font) = self.base.as_ref().unwrap();
        if en.is_empty() {
            return (base, base.h);
        }
        if !self.translated.as_ref().is_some_and(|(text, _)| text == en) {
            self.translated = Some((en.to_owned(), with_english(base, en, *step, *font)));
        }
        let (_, image) = self.translated.as_ref().unwrap();
        (image, image.h)
    }
}

unsafe fn readings(words: &[Word], width: i32, requested: f32, paper: bool) -> (Canvas, f32, f32) {
    let probe = Canvas::new(1, 1);
    let mut size = requested;
    let (spans, rows, fonts) = loop {
        let fonts = [size, size * 0.84, size * 0.78, size * 0.68];
        let max_span = (width as f32 - 8.).max(1.);
        let spans: Vec<f32> = words
            .iter()
            .map(|w| {
                ((0..4)
                    .map(|j| probe.text(&w[j], 0., 0., fonts[j], 0, j == 0, true))
                    .fold(0., f32::max)
                    + size * 0.57)
                    .min(max_span)
            })
            .collect();
        let mut rows = vec![];
        let mut used = 0.;
        let mut start = 0;
        for (i, span) in spans.iter().enumerate() {
            if used + span > width as f32 - 8. && i > start {
                rows.push((start, i, used));
                start = i;
                used = 0.;
            }
            used += span;
        }
        rows.push((start, words.len(), used));
        if rows.len() <= 2 || size <= 16. {
            break (spans, rows, fonts);
        }
        size -= 2.;
    };
    let step = size * 1.39;
    let group = step * 4. + 10.;
    let height = (rows.len() as f32 * group + 4.).ceil() as i32;
    let mut c = Canvas::new(width, height);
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
    let mut y = step / 2. + 4.;
    for (start, end, used) in rows {
        let mut x = (width as f32 - used) / 2.;
        for i in start..end {
            for j in 0..4 {
                let mut font = fonts[j];
                if spans[i] >= (width as f32 - 8.) {
                    // Keep short fields at their original size. Only the field
                    // that exceeded a full row needs to be fitted.
                    let actual = c.text(&words[i][j], 0., 0., font, 0, j == 0, true);
                    font *= ((spans[i] - size * 0.57).max(1.) / actual.max(1.)).min(1.);
                }
                c.text(
                    &words[i][j],
                    x + spans[i] / 2.,
                    y + step * j as f32,
                    font,
                    palette[i % 6],
                    j == 0,
                    true,
                );
            }
            x += spans[i];
        }
        y += group;
    }
    (c, step, fonts[2])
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

unsafe fn with_english(base: &Canvas, en: &str, step: f32, font: f32) -> Canvas {
    let width = base.w;
    let available = (width as f32 - 20.).max(1.);
    let lines = wrap_lines(en, (available / (font * 0.5)).ceil() as usize, |s| {
        base.text(s, 0., 0., font, 0, true, true) <= available
    });
    let mut c = Canvas::new(width, base.h + (lines.len() as f32 * step).ceil() as i32);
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
            y - 6.,
            fitted,
            if base.paper { 0xff172d38 } else { 0xffffffff },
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
        for row in rows.iter().rev() {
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
            // Only the outlined glyphs cover the underlying video.
            GdipFlush(card.g, 1);
            GdipDrawImageRectI(canvas.g, card.b.cast(), 0, top, width, card_height);
            top += card_height + 16;
        }
        canvas
    }
}

#[cfg(test)]
#[test]
fn sidebar_has_transparent_space_between_words() {
    unsafe {
        init();
        let reader = crate::reading::Reader::open(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("app"),
        )
        .unwrap();
        let mut sidebar = Sidebar::default();
        let rows = vec![("猫".into(), String::new())];
        let c = sidebar.render(&reader, &rows, 480, 400, 23.);
        GdipFlush(c.g, 1);
        let mut pixel = 0;
        let mut ink = false;
        for y in 0..135 {
            assert_eq!(GdipBitmapGetPixel(c.b, 110, y, &mut pixel), 0);
            assert_eq!(pixel >> 24, 0);
            for x in 215..265 {
                assert_eq!(GdipBitmapGetPixel(c.b, x, y, &mut pixel), 0);
                ink |= pixel >> 24 > 200;
            }
        }
        assert!(ink);
        let pair = vec![
            ("犬".to_owned(), String::new()),
            ("猫".to_owned(), String::new()),
        ];
        for (height, expected) in [(200, false), (350, true)] {
            let stacked = sidebar.render(&reader, &pair, 480, height, 23.);
            GdipFlush(stacked.g, 1);
            let mut older = false;
            for y in 150..height {
                for x in 210..270 {
                    assert_eq!(GdipBitmapGetPixel(stacked.b, x, y, &mut pixel), 0);
                    older |= pixel >> 24 > 200;
                }
            }
            assert_eq!(older, expected);
        }
        let mut live = LiveCaption::default();
        let phrases = [
            "今日はとてもいい天気ですね",
            "明日は学校へ行きます",
            "あんたたち何してるの？",
            "本当に毒殺騒ぎの黒幕は誰なんだろう",
            "日本語の勉強が好きです",
        ];
        let mut drafts = Vec::new();
        for line in phrases {
            for end in (2..line.chars().count()).step_by(2) {
                drafts.push(line.chars().take(end).collect::<String>());
            }
            drafts.push(line.to_owned());
        }
        let mut times = Vec::new();
        for line in drafts.iter().cycle().take(drafts.len() * 4) {
            let start = std::time::Instant::now();
            let (frame, _) = live.render(&reader, line, "", WIDTH, 23.);
            GdipFlush(frame.g, 1);
            times.push(start.elapsed().as_micros());
        }
        times.sort_unstable();
        println!(
            "growing drafts n={} mean={} median={} p95={} us",
            times.len(),
            times.iter().sum::<u128>() / times.len() as u128,
            times[times.len() / 2],
            times[times.len() * 95 / 100]
        );
        let jp = "あんたたち何してるの？";
        let (base, h) = live.render(&reader, jp, "", 760, 23.);
        let snapshot = |image: &Canvas| {
            GdipFlush(image.g, 1);
            let mut data = Vec::new();
            for y in 0..image.h {
                for x in 0..image.w {
                    let mut pixel = 0;
                    assert_eq!(GdipBitmapGetPixel(image.b, x, y, &mut pixel), 0);
                    data.push(pixel);
                }
            }
            data
        };
        let pixels = snapshot(base);
        for (width, size) in [(476, 23.), (476, 29.), (380, 17.)] {
            let words = reader.words("あんたたち何してるの？");
            UNCACHED.set(true);
            let expected = snapshot(&captions(&words, "What are you doing?", width, size).0);
            UNCACHED.set(false);
            let mut frame = LiveCaption::default();
            let row = (jp.to_owned(), "What are you doing?".to_owned());
            let (view, _) = frame.render(&reader, jp, &row.1, width, size);
            assert!(expected == snapshot(view));
            sidebar.archive(&mut frame, Some(&row), "次");
            assert!(frame.base.is_none());
            assert!(expected == snapshot(&sidebar.cards[0].1));
        }
        let (translated, th) = live.render(&reader, jp, "What are you doing?", 760, 23.);
        let after = snapshot(translated);
        assert!(th > h && after[pixels.len()..].iter().any(|p| *p != 0));
        assert!(
            pixels.iter().zip(&after).all(|(a, b)| a == b),
            "Japanese pixels shifted"
        );
        let (changed, _) = live.render(&reader, "猫", "", 760, 23.);
        assert_ne!(snapshot(changed), pixels);
        for rebuild in [true, false] {
            let mut elapsed = std::time::Duration::ZERO;
            for i in 0..30 {
                live.render(&reader, jp, "", 760, 23.);
                let en = format!("What are you doing? {i}");
                let start = std::time::Instant::now();
                if rebuild {
                    live = LiveCaption::default();
                }
                let (image, _) = live.render(&reader, jp, &en, 760, 23.);
                GdipFlush(image.g, 1);
                elapsed += start.elapsed();
            }
            println!("live English rebuild={rebuild} mean {:?}", elapsed / 30);
        }
        let sample = reader.words("本当に毒殺騒ぎの黒幕は");
        println!("{sample:?}");
        assert!(sample.iter().any(|w| w[0] == "毒殺" && w[3] == "poisoning"));
        assert!(sample.iter().any(|w| w[3] == "mastermind"));
        let mut rows = vec![];
        for s in [
            "あんたたち何してるの？",
            "今日はいい天気ですね",
            "本当に毒殺騒ぎの黒幕は",
            "もう一度言ってください",
            "こんにちは",
        ] {
            rows.push((s.to_owned(), String::new()));
        }
        for reset in [true, false] {
            let start = std::time::Instant::now();
            for i in 0..20 {
                if reset {
                    sidebar.cards.clear()
                }
                rows.last_mut().unwrap().0 = format!("今は{}時です", i);
                let c = sidebar.render(&reader, &rows, 480, 1000, 23.);
                GdipFlush(c.g, 1);
            }
            println!("reset={reset} mean {:?}", start.elapsed() / 20);
        }
    }
}
#[test]
#[ignore = "Measures GDI+ translation rendering with fresh glyphs"]
fn wrap_throughput() {
    unsafe {
        init();
        let base = Canvas::new(480, 140);
        let short = "What are you doing?";
        let long="I didn't realize how late it was until I saw the last train disappear down the track. If we walk back through the park, we'll reach the old station before the next bus arrives, and we can still meet the others for dinner.";
        for text in [short, long] {
            let mut samples = vec![];
            for _ in 0..12 {
                PATHS.with_borrow_mut(|cache| cache.clear());
                let t = std::time::Instant::now();
                let image = with_english(&base, text, 32., 18.);
                GdipFlush(image.g, 1);
                samples.push(t.elapsed().as_micros());
            }
            samples.sort_unstable();
            println!(
                "WRAP chars={} median={}us p95={}us",
                text.chars().count(),
                samples[6],
                samples[11]
            );
        }
    }
}
#[test]
fn wrapping_respects_words_and_utf8_boundaries() {
    let split = |s: &str| {
        wrap_lines(s, 3, |part| part.chars().count() <= 5)
            .into_iter()
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    assert_eq!(split("  now   and then "), ["now", "and", "then"]);
    assert_eq!(split("a\nline"), ["a", "line"]);
    assert_eq!(split("明日東京へ行こう"), ["明日東京へ", "行こう"]);
    assert_eq!(split("ééééé👏👏👏"), ["ééééé", "👏👏👏"]);
    assert!(split(" \t ").is_empty());
    assert_eq!(wrap_lines("日本語", 0, |_| false), ["日", "本", "語"]);
    let long = "A typical sentence about a train. ".repeat(100);
    let mut work = 0;
    let rows = wrap_lines(&long, 15, |part| {
        work += part.len();
        part.len() <= 26
    });
    assert!(rows.iter().all(|line| !line.is_empty() && line.len() <= 26));
    assert_eq!(rows.join(" "), long.trim());
    assert!(work < long.len() * 20, "unbounded shaping: {work}");
}
#[test]
fn long_fields_stay_inside_paper_and_overlay() {
    unsafe {
        init();
        let word = [
            "駅".to_string(),
            "えき".to_string(),
            "eki".to_string(),
            "W".repeat(65),
        ];
        for paper in [true, false] {
            for width in [198, 480] {
                let (base, step, font) = readings(std::slice::from_ref(&word), width, 23., paper);
                let text = format!("{}  —  {}  now.", "W".repeat(63), "長い文章です".repeat(5));
                let lines = wrap_lines(&text, 20, |part| {
                    base.text(part, 0., 0., font, 0, true, true) <= width as f32 - 20.
                });
                assert_eq!(lines.concat().replace(' ', ""), text.replace(' ', ""));
                assert!(lines.len() > 1);
                for line in &lines {
                    assert!(base.text(line, 0., 0., font, 0, true, true) <= width as f32 - 20.)
                }
                let rendered = with_english(&base, &text, step, font);
                GdipFlush(rendered.g, 1);
                let pixels =
                    std::slice::from_raw_parts(rendered.pixels, (width * rendered.h * 4) as usize);
                let stride = width as usize * 4;
                for row in pixels.chunks_exact(stride) {
                    assert_eq!(row[3], 0);
                    assert_eq!(row[stride - 1], 0);
                }
                for (top, n) in [(0, 4), (base.h, lines.len())] {
                    for i in 0..n {
                        let a = top as usize + (i as f32 * step) as usize;
                        let b = a + step.floor() as usize;
                        assert!(
                            pixels[a * stride..b * stride]
                                .chunks_exact(4)
                                .any(|p| p[3] > 0),
                            "missing ink in row {i}"
                        );
                    }
                }
            }
        }
    }
}
