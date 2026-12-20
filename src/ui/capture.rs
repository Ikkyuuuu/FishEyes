use super::draw::Bitmap;
use crate::vision::{Frame, Scanner, Screen};
use anyhow::{Result, ensure};
use std::{
    ptr::{null, null_mut},
    thread,
    time::Duration,
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, RECT},
    Graphics::{Dwm::DwmFlush, Gdi::*},
    UI::WindowsAndMessaging::*,
};

#[derive(Default)]
pub(super) struct Desktop {
    monitors: Vec<Monitor>,
}

struct Monitor {
    area: RECT,
    buffer: Bitmap,
    scanner: Scanner,
}

unsafe extern "system" fn collect(_: HMONITOR, _: HDC, r: *mut RECT, data: LPARAM) -> i32 {
    // EnumDisplayMonitors calls synchronously on the enumerating thread.
    unsafe {
        (*(data as *mut Vec<RECT>)).push(*r);
    }
    1
}

impl Desktop {
    pub(super) fn scan(
        &mut self,
        panel: HWND,
        arrows: HWND,
        mask_panel: bool,
        hide_arrows: bool,
    ) -> Result<Option<Frame>> {
        let mut areas = Vec::<RECT>::new();
        let mut ignore = RECT::default();
        unsafe {
            EnumDisplayMonitors(
                null_mut(),
                null(),
                Some(collect),
                (&mut areas as *mut Vec<RECT>) as isize,
            );
            if mask_panel && IsIconic(panel) == 0 && IsWindowVisible(panel) != 0 {
                GetWindowRect(panel, &mut ignore);
            }
        }
        ensure!(!areas.is_empty(), "No display found");
        self.monitors.truncate(areas.len());
        for (i, area) in areas.into_iter().enumerate() {
            if let Some(old) = self.monitors.get(i) {
                let r = old.area;
                if (area.left, area.top, area.right, area.bottom)
                    == (r.left, r.top, r.right, r.bottom)
                {
                    continue;
                }
                self.monitors.truncate(i);
            }
            self.monitors.push(Monitor {
                buffer: Bitmap::new(area.right - area.left, area.bottom - area.top)?,
                area,
                scanner: Scanner::default(),
            });
        }
        // The normal path uses display affinity. Older systems may require
        // briefly hiding the arrows. The panel can always be masked in memory.
        let hidden = hide_arrows && unsafe { IsWindowVisible(arrows) != 0 };
        if hidden {
            unsafe {
                ShowWindowAsync(arrows, SW_HIDE);
                thread::sleep(Duration::from_millis(80));
                DwmFlush();
            }
        }
        let copied = unsafe {
            let src = GetDC(null_mut());
            let ok = !src.is_null()
                && self.monitors.iter().all(|m| {
                    let b = &m.buffer;
                    BitBlt(
                        b.dc,
                        0,
                        0,
                        b.w,
                        b.h,
                        src,
                        m.area.left,
                        m.area.top,
                        SRCCOPY | CAPTUREBLT,
                    ) != 0
                });
            GdiFlush();
            if !src.is_null() {
                ReleaseDC(null_mut(), src);
            }
            if hidden {
                PostMessageW(panel, super::RESTORE, 0, 0);
            }
            ok
        };
        ensure!(copied, "Desktop capture unavailable");
        let mut best: Option<Frame> = None;
        for monitor in &mut self.monitors {
            let r = monitor.area;
            let buf = &mut monitor.buffer;
            let (w, h) = (buf.w as usize, buf.h as usize);
            let data = buf.pixels();
            if ignore.right > r.left && ignore.left < r.right {
                let x = (ignore.left.max(r.left) - r.left) as usize;
                let end = (ignore.right.min(r.right) - r.left) as usize;
                for y in ignore.top.max(r.top)..ignore.bottom.min(r.bottom) {
                    let start = (y - r.top) as usize * w;
                    data[start + x..start + end].fill([32, 32, 32, 255]);
                }
            }
            if let Some(mut frame) = monitor.scanner.scan(Screen { data, w, h })? {
                frame.left += r.left;
                frame.top += r.top;
                let rank = |f: Frame| (f.reliable, f.bounds.w as f32 * f.score);
                if best.is_none_or(|prev| rank(frame) > rank(prev)) {
                    best = Some(frame);
                }
            }
        }
        Ok(best)
    }
}
