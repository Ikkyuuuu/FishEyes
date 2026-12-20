use super::{
    Action, Motion, RAISE, RESCALE, RESTORE, TOGGLE_RECT, UPDATE, View, Workers,
    draw::{self, Art, Bitmap},
};
use anyhow::{Result, ensure};
use std::{
    cell::{Cell, RefCell},
    ptr::{null, null_mut},
};
use windows_sys::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::{LibraryLoader::GetModuleHandleW, Threading::CreateMutexW},
        UI::{
            Accessibility::*,
            Controls::{self, WM_MOUSELEAVE},
            HiDpi::*,
            Input::KeyboardAndMouse::*,
            WindowsAndMessaging::*,
        },
    },
    core::w,
};

const KEEP_ABOVE: usize = 1;
const ANIMATE: usize = 2;
const TITLE: *const u16 = w!("FishEyes · live chess");
const CLASS: *const u16 = w!("FishEyesRustOverlay");
const FRAMED: u32 = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
const TOP_FLAGS: u32 = SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE;

// The window procedure can be reentered during layout. It only reads the
// current backing bitmaps. Application state lives in the outer message loop.
thread_local! {
    static PANEL:Cell<HWND>=const{Cell::new(null_mut())};
    static PAINT:RefCell<[Option<Bitmap>;2]>=const{RefCell::new([None,None])};
}

fn mouse(hwnd: HWND, l: LPARAM) -> (i32, i32) {
    let dpi = unsafe { GetDpiForWindow(hwnd) }.max(1) as i32;
    (
        (l as i16 as i32) * 96 / dpi,
        ((l >> 16) as i16 as i32) * 96 / dpi,
    )
}
unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let panel = PANEL.get() == hwnd;
    unsafe {
        match msg {
            WM_ERASEBKGND => return 1,
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(hwnd, &mut ps);
                PAINT.with_borrow(|slots| {
                    if let Some(buf) = &slots[(!panel) as usize] {
                        BitBlt(dc, 0, 0, buf.w, buf.h, buf.dc, 0, 0, SRCCOPY);
                    }
                });
                EndPaint(hwnd, &ps);
                return 0;
            }
            WM_DPICHANGED if panel => {
                let r = *(l as *const RECT);
                SetWindowPos(
                    hwnd,
                    null_mut(),
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
                PostMessageW(hwnd, RESCALE, 0, 0);
                return 0;
            }
            WM_NCHITTEST if panel => {
                let hit = DefWindowProcW(hwnd, msg, w, l);
                if hit == HTCLIENT as isize {
                    let mut p = POINT {
                        x: l as i16 as _,
                        y: (l >> 16) as i16 as _,
                    };
                    ScreenToClient(hwnd, &mut p);
                    let dpi = GetDpiForWindow(hwnd).max(1) as i32;
                    let (x, y) = (p.x * 96 / dpi, p.y * 96 / dpi);
                    if y < 52 && Action::hit(x, y).is_none() {
                        return HTCAPTION as isize;
                    }
                }
                return hit;
            }
            WM_SETCURSOR if panel && l as u16 == HTCLIENT as u16 => {
                let mut p = POINT::default();
                GetCursorPos(&mut p);
                ScreenToClient(hwnd, &mut p);
                let dpi = GetDpiForWindow(hwnd).max(1) as i32;
                let cursor = match Action::hit(p.x * 96 / dpi, p.y * 96 / dpi) {
                    Some(Action::Depth) => IDC_IBEAM,
                    Some(_) => IDC_HAND,
                    None => IDC_ARROW,
                };
                SetCursor(LoadCursorW(null_mut(), cursor));
                return 1;
            }
            WM_KILLFOCUS if panel => {
                PostMessageW(hwnd, WM_APP + 5, 0, 0);
            }
            WM_DESTROY if panel => {
                PostQuitMessage(0);
                return 0;
            }
            _ => {}
        }
        DefWindowProcW(hwnd, msg, w, l)
    }
}
unsafe extern "system" fn foreground(
    _: HWINEVENTHOOK,
    _: u32,
    _: HWND,
    _: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    let panel = PANEL.get();
    if !panel.is_null() {
        unsafe {
            PostMessageW(panel, RAISE, 0, 0);
        }
    }
}

struct Windows {
    panel: HWND,
    layer: HWND,
    tips: HWND,
    normal: bool,
    hook: HWINEVENTHOOK,
    dpi: u32,
    art: Art,
    extra: i32,
    work: RECT,
    animated: bool,
}

impl Windows {
    fn new(normal: bool) -> Result<Self> {
        unsafe {
            let instance = GetModuleHandleW(null());
            let class = WNDCLASSW {
                hInstance: instance,
                lpszClassName: CLASS,
                lpfnWndProc: Some(procedure),
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                hIcon: LoadIconW(instance, 1 as _),
                ..Default::default()
            };
            ensure!(
                RegisterClassW(&class) != 0 || GetLastError() == ERROR_CLASS_ALREADY_EXISTS,
                "Could not register window class"
            );
            let mut work = RECT::default();
            SystemParametersInfoW(SPI_GETWORKAREA, 0, (&mut work as *mut RECT).cast(), 0);
            let mut animated = 1i32;
            SystemParametersInfoW(
                SPI_GETCLIENTAREAANIMATION,
                0,
                (&mut animated as *mut i32).cast(),
                0,
            );
            let panel = CreateWindowExW(
                if normal { 0 } else { WS_EX_TOPMOST },
                CLASS,
                TITLE,
                if normal { FRAMED } else { WS_POPUP },
                work.right - 324,
                work.top + 24,
                300,
                300,
                null_mut(),
                null_mut(),
                instance,
                null(),
            );
            ensure!(!panel.is_null(), "Could not create the control panel");
            PANEL.set(panel);
            Controls::InitCommonControls();
            let tips = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_NOACTIVATE,
                Controls::TOOLTIPS_CLASSW,
                null(),
                WS_POPUP | Controls::TTS_ALWAYSTIP | Controls::TTS_NOPREFIX,
                0,
                0,
                0,
                0,
                panel,
                null_mut(),
                instance,
                null(),
            );
            let layer = CreateWindowExW(
                WS_EX_LAYERED
                    | WS_EX_TRANSPARENT
                    | WS_EX_NOACTIVATE
                    | WS_EX_TOOLWINDOW
                    | WS_EX_TOPMOST,
                CLASS,
                w!("FishEyes arrows"),
                WS_POPUP,
                0,
                0,
                1,
                1,
                null_mut(),
                null_mut(),
                instance,
                null(),
            );
            ensure!(
                !layer.is_null()
                    && SetLayeredWindowAttributes(layer, draw::KEY, 255, LWA_COLORKEY) != 0,
                "Could not create the arrow overlay"
            );
            let hook = if normal {
                null_mut()
            } else {
                SetTimer(panel, KEEP_ABOVE, 750, None);
                SetWinEventHook(
                    EVENT_SYSTEM_FOREGROUND,
                    EVENT_SYSTEM_FOREGROUND,
                    null_mut(),
                    Some(foreground),
                    0,
                    0,
                    WINEVENT_OUTOFCONTEXT,
                )
            };
            let dpi = GetDpiForWindow(panel).max(96);
            let art = Art::load(dpi as f32 / 96.)?;
            let mut windows = Self {
                panel,
                layer,
                tips,
                normal,
                hook,
                dpi,
                art,
                extra: 296,
                work,
                animated: animated != 0,
            };
            windows.tooltips(Controls::TTM_ADDTOOLW);
            windows.measure();
            let (width, _) = windows.size(0.);
            SetWindowPos(
                panel,
                null_mut(),
                work.right - width - 24,
                work.top + 24,
                0,
                0,
                SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOSIZE,
            );
            Ok(windows)
        }
    }
    fn scale(&self) -> f32 {
        self.dpi as f32 / 96.
    }
    fn tooltips(&self, message: u32) {
        if self.tips.is_null() {
            return;
        }
        let px = |n: i32| (n as f32 * self.scale()).round() as i32;
        let items = [
            ([256, 12, 28, 28], w!("Close FishEyes (Alt+F4)")),
            (TOGGLE_RECT, w!("Start or pause automatic analysis")),
            (
                [174, 108, 106, 32],
                w!("Target depth from 1 to 40. Stockfish has up to 500 ms per side."),
            ),
            (
                [20, 156, 124, 62],
                w!("The blue arrow assumes White is to move."),
            ),
            (
                [156, 156, 124, 62],
                w!("The orange arrow assumes Black is to move."),
            ),
            (
                [20, 230, 260, 18],
                w!("Depth reached is the last completed search depth for each side."),
            ),
            (
                [20, 260, 260, 28],
                w!("Show the detected pieces. Uncertain positions are for inspection only."),
            ),
        ];
        unsafe {
            SendMessageW(self.tips, Controls::TTM_SETMAXTIPWIDTH, 0, px(280) as _);
            for (i, ([x, y, w, h], text)) in items.into_iter().enumerate() {
                // All strings are static, including after a DPI transition.
                let tool = Controls::TTTOOLINFOW {
                    cbSize: size_of::<Controls::TTTOOLINFOW>() as _,
                    uFlags: Controls::TTF_SUBCLASS,
                    hwnd: self.panel,
                    uId: i + 1,
                    rect: RECT {
                        left: px(x),
                        top: px(y),
                        right: px(x + w),
                        bottom: px(y + h),
                    },
                    lpszText: text.cast_mut(),
                    ..Default::default()
                };
                SendMessageW(
                    self.tips,
                    message,
                    0,
                    (&tool as *const Controls::TTTOOLINFOW) as _,
                );
            }
        }
    }
    fn size(&self, progress: f32) -> (i32, i32) {
        let mut rect = RECT {
            right: (300. * self.scale()).round() as i32,
            bottom: ((300. + self.extra as f32 * progress) * self.scale()).round() as i32,
            ..Default::default()
        };
        if self.normal {
            unsafe {
                AdjustWindowRectExForDpi(&mut rect, FRAMED, 0, 0, self.dpi);
            }
        }
        (rect.right - rect.left, rect.bottom - rect.top)
    }
    fn measure(&mut self) {
        unsafe {
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as _,
                ..Default::default()
            };
            if GetMonitorInfoW(
                MonitorFromWindow(self.panel, MONITOR_DEFAULTTONEAREST),
                &mut info,
            ) != 0
            {
                self.work = info.rcWork;
            }
        }
        let space = self.work.bottom - self.work.top - self.size(0.).1;
        self.extra = ((space as f32 / self.scale()) as i32 - 16).clamp(80, 296);
    }
    fn layout(&self, view: &View) {
        let (w, h) = self.size(view.preview.value);
        let mut r = RECT::default();
        unsafe {
            GetWindowRect(self.panel, &mut r);
            let x = r.left.min(self.work.right - w).max(self.work.left);
            let y = r.top.min(self.work.bottom - h).max(self.work.top);
            SetWindowPos(
                self.panel,
                null_mut(),
                x,
                y,
                w,
                h,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            if !self.normal {
                let d = (32. * self.scale()) as i32;
                let region = CreateRoundRectRgn(0, 0, w + 1, h + 1, d, d);
                if SetWindowRgn(self.panel, region, 1) == 0 {
                    DeleteObject(region);
                }
            }
        }
    }
    fn raise(&self) {
        if self.normal {
            return;
        }
        unsafe {
            for hwnd in [self.layer, self.panel] {
                if IsWindowVisible(hwnd) != 0 && IsIconic(hwnd) == 0 {
                    SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, TOP_FLAGS);
                }
            }
        }
    }
    fn draw(&self, view: &View) -> Result<()> {
        let canvas = draw::panel(view, &self.art, self.scale(), self.extra)?;
        PAINT.with_borrow_mut(|slots| slots[0] = Some(canvas));
        unsafe {
            InvalidateRect(self.panel, null(), 0);
        }
        Ok(())
    }
    fn arrows(&self, view: &View) -> Result<()> {
        if self.normal {
            return Ok(());
        }
        let buffer = draw::arrows(view)?;
        let visible = buffer.is_some();
        PAINT.with_borrow_mut(|slots| slots[1] = buffer);
        unsafe {
            if visible && let Some(f) = view.frame {
                SetWindowPos(
                    self.layer,
                    HWND_TOPMOST,
                    f.left,
                    f.top,
                    f.bounds.w as _,
                    f.bounds.h as _,
                    SWP_SHOWWINDOW | SWP_NOACTIVATE,
                );
                InvalidateRect(self.layer, null(), 0);
                self.raise();
            } else {
                ShowWindow(self.layer, SW_HIDE);
            }
        }
        Ok(())
    }
    fn activate(&mut self, view: &mut View, workers: &Workers, action: Action) {
        match action {
            Action::Close => unsafe {
                PostMessageW(self.panel, WM_CLOSE, 0, 0);
            },
            Action::Toggle => {
                view.running = !view.running;
                view.switch.toggle(self.animated, Motion::Switch);
                view.restart(workers);
            }
            Action::Minus => view.set_depth(view.depth - 1, workers),
            Action::Plus => view.set_depth(view.depth + 1, workers),
            Action::Depth => view.edit = None,
            Action::Preview => {
                self.measure();
                view.preview.toggle(self.animated, Motion::Preview);
                self.layout(view);
            }
        }
        if view.preview.transition.is_some() || view.switch.transition.is_some() {
            unsafe {
                SetTimer(self.panel, ANIMATE, 10, None);
            }
        }
    }
    fn key(&mut self, key: u16, view: &mut View, workers: &Workers) {
        if view.focus == Some(Action::Depth) {
            match key {
                VK_BACK => {
                    view.edit
                        .get_or_insert_with(|| view.depth.to_string())
                        .pop();
                    return;
                }
                VK_UP | VK_DOWN => {
                    view.commit(workers);
                    view.set_depth(
                        if key == VK_UP {
                            view.depth + 1
                        } else {
                            view.depth - 1
                        },
                        workers,
                    );
                    return;
                }
                VK_0..=VK_9 | VK_NUMPAD0..=VK_NUMPAD9 => {
                    let digit = if key >= VK_NUMPAD0 {
                        key - VK_NUMPAD0
                    } else {
                        key - VK_0
                    };
                    let s = view.edit.get_or_insert_with(String::new);
                    if s.len() < 2 {
                        s.push((b'0' + digit as u8) as char);
                    }
                    return;
                }
                VK_ESCAPE => {
                    view.edit = None;
                    return;
                }
                _ => {}
            }
        }
        view.commit(workers);
        match key {
            VK_TAB => {
                let items = [
                    Action::Toggle,
                    Action::Depth,
                    Action::Minus,
                    Action::Plus,
                    Action::Close,
                    Action::Preview,
                ];
                let step = if unsafe { GetKeyState(VK_SHIFT as _) < 0 } {
                    items.len() - 1
                } else {
                    1
                };
                let i = items
                    .iter()
                    .position(|&a| Some(a) == view.focus)
                    .map_or(0, |n| (n + step) % items.len());
                view.focus = Some(items[i]);
            }
            VK_SPACE | VK_RETURN => {
                let action = *view.focus.get_or_insert(Action::Toggle);
                self.activate(view, workers, action)
            }
            _ => {}
        }
    }

    fn messages(
        &mut self,
        workers: &Workers,
        mut observe: impl FnMut(&Self, &View) -> Result<()>,
    ) -> Result<()> {
        let mut view = View {
            depth: 12,
            ..View::default()
        };
        self.layout(&view);
        self.draw(&view)?;
        unsafe {
            ShowWindow(
                self.panel,
                if self.normal {
                    SW_SHOW
                } else {
                    SW_SHOWNOACTIVATE
                },
            );
        }
        self.raise();
        let mut msg = MSG::default();
        loop {
            let result = unsafe { GetMessageW(&mut msg, null_mut(), 0, 0) };
            ensure!(result >= 0, "Windows message loop failed");
            if result == 0 {
                break;
            }
            let mut redraw = false;
            let mut refresh_arrows = false;
            if msg.hwnd == self.panel {
                match msg.message {
                    UPDATE => {
                        while let Ok(event) = workers.events.try_recv() {
                            redraw |= view.receive(workers, event);
                        }
                        refresh_arrows = redraw;
                    }
                    RESTORE => refresh_arrows = true,
                    RESCALE => {
                        self.dpi = unsafe { GetDpiForWindow(self.panel) }.max(96);
                        self.tooltips(Controls::TTM_NEWTOOLRECTW);
                        self.art = Art::load(self.scale())?;
                        self.measure();
                        self.layout(&view);
                        redraw = true;
                    }
                    RAISE => self.raise(),
                    WM_TIMER if msg.wParam == KEEP_ABOVE => self.raise(),
                    WM_TIMER if msg.wParam == ANIMATE => {
                        let resize = view.preview.transition.is_some();
                        view.switch.tick();
                        view.preview.tick();
                        if resize {
                            self.layout(&view);
                            redraw = true;
                        } else {
                            // A switch-only frame can reuse the panel and chess preview.
                            PAINT.with_borrow_mut(|slots| {
                                if let Some(canvas) = &mut slots[0] {
                                    let rect = self.art.draw_toggle(canvas, &view);
                                    unsafe {
                                        InvalidateRect(self.panel, &rect, 0);
                                    }
                                }
                            });
                        }
                        if view.preview.transition.is_none() && view.switch.transition.is_none() {
                            unsafe {
                                KillTimer(self.panel, ANIMATE);
                            }
                        }
                    }
                    WM_LBUTTONDOWN => {
                        let (x, y) = mouse(self.panel, msg.lParam);
                        let action = Action::hit(x, y);
                        view.commit(workers);
                        view.focus = action;
                        view.keyboard_focus = false;
                        if let Some(action) = action {
                            self.activate(&mut view, workers, action);
                        }
                        redraw = true;
                        refresh_arrows = true;
                    }
                    WM_KEYDOWN => {
                        view.keyboard_focus = true;
                        self.key(msg.wParam as u16, &mut view, workers);
                        redraw = true;
                        refresh_arrows = true;
                    }
                    WM_MOUSEMOVE => {
                        let (x, y) = mouse(self.panel, msg.lParam);
                        let hover = Action::hit(x, y);
                        if view.hover != hover {
                            view.hover = hover;
                            redraw = true;
                            let mut track = TRACKMOUSEEVENT {
                                cbSize: size_of::<TRACKMOUSEEVENT>() as _,
                                dwFlags: TME_LEAVE,
                                hwndTrack: self.panel,
                                dwHoverTime: 0,
                            };
                            unsafe {
                                TrackMouseEvent(&mut track);
                            }
                        }
                    }
                    WM_MOUSELEAVE => {
                        view.hover = None;
                        redraw = true;
                    }
                    m if m == WM_APP + 5 => {
                        view.commit(workers);
                        view.focus = None;
                        redraw = true;
                        refresh_arrows = true;
                    }
                    _ => {}
                }
            }
            if redraw {
                self.draw(&view)?;
            }
            if refresh_arrows {
                self.arrows(&view)?;
            }
            unsafe {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            observe(self, &view)?;
        }
        Ok(())
    }
}
impl Drop for Windows {
    fn drop(&mut self) {
        unsafe {
            if !self.hook.is_null() {
                UnhookWinEvent(self.hook);
            }
            DestroyWindow(self.layer);
            if IsWindow(self.panel) != 0 {
                DestroyWindow(self.panel);
            }
            PANEL.set(null_mut());
            PAINT.replace([None, None]);
        }
    }
}

pub fn run(normal: bool) -> Result<()> {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let mutex = CreateMutexW(null(), 0, w!("Local\\FishEyesCSharpOverlayV2"));
        ensure!(!mutex.is_null(), "Failed to create FishEyes instance lock");
        if GetLastError() == ERROR_ALREADY_EXISTS {
            CloseHandle(mutex);
            MessageBoxW(
                null_mut(),
                w!("FishEyes is already running. Close its existing window first."),
                TITLE,
                MB_OK,
            );
            return Ok(());
        }
        let mut windows = Windows::new(normal)?;
        let mask = normal || SetWindowDisplayAffinity(windows.panel, WDA_EXCLUDEFROMCAPTURE) == 0;
        let hide = !normal && SetWindowDisplayAffinity(windows.layer, WDA_EXCLUDEFROMCAPTURE) == 0;
        let workers = Workers::new(windows.panel, windows.layer, mask, hide);
        let result = windows.messages(&workers, |_, _| Ok(()));
        workers.shutdown();
        CloseHandle(mutex);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chess::{Position, START};
    use std::time::{Duration, Instant};

    #[test]
    #[ignore = "requires an interactive Windows desktop and a complete, unobstructed sample board"]
    fn desktop() {
        unsafe {
            SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let size = (GetSystemMetrics(SM_CYSCREEN) - 140).clamp(360, 640);
            let source = Bitmap::new(size, size).unwrap();
            let img = image::load_from_memory(include_bytes!(
                "../../tests/FishEyes.Tests/Fixtures/sample-board.png"
            ))
            .unwrap();
            let mut pixels = img
                .resize_exact(size as _, size as _, image::imageops::FilterType::Triangle)
                .into_rgba8();
            for p in pixels.pixels_mut() {
                p.0.swap(0, 2);
            }
            let sample = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
                w!("STATIC"),
                w!("FishEyes sample"),
                WS_POPUP | 0x000e,
                32,
                32,
                size,
                size,
                null_mut(),
                null_mut(),
                GetModuleHandleW(null()),
                null(),
            );
            assert!(!sample.is_null());
            let mut source = source;
            source
                .pixels()
                .as_flattened_mut()
                .copy_from_slice(pixels.as_raw());
            // A bitmap can be selected into only one DC at a time. Give the
            // static control its own copy instead of the source DC's bitmap.
            let picture = CopyImage(source.bitmap, IMAGE_BITMAP, 0, 0, LR_CREATEDIBSECTION);
            assert!(!picture.is_null());
            SendMessageW(sample, STM_SETIMAGE, IMAGE_BITMAP as _, picture as _);
            ShowWindow(sample, SW_SHOWNOACTIVATE);
            UpdateWindow(sample);
            windows_sys::Win32::Graphics::Dwm::DwmFlush();
            let mut seen = Bitmap::new(size, size).unwrap();
            let dc = GetDC(null_mut());
            assert_ne!(
                BitBlt(seen.dc, 0, 0, size, size, dc, 32, 32, SRCCOPY | CAPTUREBLT),
                0
            );
            ReleaseDC(null_mut(), dc);
            GdiFlush();
            let total = size * size;
            let equal = seen
                .pixels()
                .iter()
                .zip(source.pixels())
                .filter(|(p, q)| p[..3] == q[..3])
                .count();
            let mut rect = RECT::default();
            GetWindowRect(sample, &mut rect);
            println!(
                "Sample window {}x{}, screen {}x{}, exact fixture pixels {equal}/{total}",
                rect.right - rect.left,
                rect.bottom - rect.top,
                GetSystemMetrics(SM_CXSCREEN),
                GetSystemMetrics(SM_CYSCREEN)
            );
            let direct = super::super::capture::Desktop::default().scan(
                null_mut(),
                null_mut(),
                false,
                false,
            );
            println!(
                "Direct scan detected a board: {:?}",
                direct.map(|frame| frame.is_some())
            );
            for normal in [false, true] {
                let mut win = Windows::new(normal).unwrap();
                let mask =
                    normal || SetWindowDisplayAffinity(win.panel, WDA_EXCLUDEFROMCAPTURE) == 0;
                let hide =
                    !normal && SetWindowDisplayAffinity(win.layer, WDA_EXCLUDEFROMCAPTURE) == 0;
                let workers = Workers::new(win.panel, win.layer, mask, hide);
                let start = Instant::now();
                let mut stage = 0;
                let click = |x: i32, y: i32| {
                    let px = |v| (v as f32 * win.scale()) as isize;
                    PostMessageW(win.panel, WM_LBUTTONDOWN, 1, px(x) | (px(y) << 16));
                };
                click(190, 123);
                click(250, 80);
                click(120, 274);
                SetTimer(win.panel, 3, 100, None);
                let result = win.messages(&workers, |win, view| {
                    ensure!(
                        start.elapsed() < Duration::from_secs(24),
                        "GUI timeout in stage {stage} for normal={normal}, {:?}, {:?}",
                        view.labels(),
                        view.frame
                    );
                    if stage == 0
                        && view.results.iter().all(Option::is_some)
                        && view.preview.value == 1.
                        && view.switch.value == 1.
                    {
                        let f = view.frame.unwrap();
                        ensure!(
                            view.depth == 11
                                && f.position == Position::parse(START).unwrap()
                                && f.reliable,
                            "Incorrect sample or depth"
                        );
                        ensure!(
                            view.results.iter().flatten().all(|a| a.uci.is_some()),
                            "Expected both arrows"
                        );
                        ensure!(
                            (IsWindowVisible(win.layer) != 0) != normal,
                            "Wrong arrow layer visibility"
                        );
                        ensure!(
                            GetWindowLongPtrW(win.layer, GWL_EXSTYLE) as u32 & WS_EX_TRANSPARENT
                                != 0,
                            "Arrow layer intercepted clicks"
                        );
                        let p = |v| (v as f32 * win.scale()) as isize;
                        PostMessageW(win.panel, WM_LBUTTONDOWN, 1, p(250) | (p(80) << 16));
                        stage = 1;
                    } else if stage == 1 && !view.running && view.switch.value == 0. {
                        ensure!(
                            view.frame.is_none() && IsWindowVisible(win.layer) == 0,
                            "Pause did not clear arrows"
                        );
                        PostMessageW(win.panel, WM_CLOSE, 0, 0);
                        stage = 2;
                    }
                    Ok(())
                });
                workers.shutdown();
                result.unwrap();
                assert_eq!(stage, 2);
            }
            DestroyWindow(sample);
            DeleteObject(picture);
        }
    }
}
