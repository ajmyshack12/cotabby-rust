//! Static, non-activating layered window. The system retains its bitmap;
//! there is no redraw loop, embedded browser, or GUI framework.
use cotabby_native::{focus::Field, words::Offer};
use std::ptr::{null, null_mut};
use windows_sys::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::{LibraryLoader::GetModuleHandleW, Threading::GetCurrentThreadId},
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    core::w,
};

pub const MENU: u32 = WM_APP + 30;
const TRAY: u32 = MENU + 1;
const KEY: u32 = 0x00010101;
pub const CLASS: *const u16 = w!("Cotabby.Rust.WordCompletion");
#[cfg(test)]
#[test]
fn isolated_overlay() {
    use windows_sys::Win32::System::StationsAndDesktops::*;
    std::thread::spawn(|| unsafe {
        let name = wide(&format!("CotabbyRenderTest-{}", std::process::id()));
        let old = GetThreadDesktop(GetCurrentThreadId());
        let desktop = CreateDesktopW(
            name.as_ptr(),
            null(),
            null(),
            0,
            DESKTOP_CREATEWINDOW | DESKTOP_READOBJECTS | DESKTOP_WRITEOBJECTS | DESKTOP_HOOKCONTROL,
            null(),
        );
        assert!(!desktop.is_null());
        assert_ne!(SetThreadDesktop(desktop), 0);
        let initial = GetForegroundWindow();
        {
            let ui = Surface::new().unwrap();
            let mut hooks = crate::input::Hooks::new().unwrap();
            assert!(hooks.watch_clicks(true));
            let mut f = Field {
                hwnd: 1,
                identity: vec![12],
                before: "infor".into(),
                after: String::new(),
                x: 250,
                y: 250,
                height: 20,
            };
            let o = cotabby_native::words::suggest(&f.before, "", None).unwrap();
            for y in [80, 160, 240] {
                f.y = y;
                assert_eq!(ui.show(&f, &o), 3);
                assert_ne!(IsWindowVisible(ui.window), 0);
                assert_eq!(GetForegroundWindow(), initial);
                ui.hide();
                assert_eq!(IsWindowVisible(ui.window), 0);
            }
            assert!(ui.hint(&f, "Synthetic overlay"));
            assert!(hooks.watch_clicks(false));
        }
        assert_ne!(SetThreadDesktop(old), 0);
        CloseDesktop(desktop);
    })
    .join()
    .unwrap();
}
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        match msg {
            TRAY => {
                if matches!(lp as u32, WM_LBUTTONUP | WM_RBUTTONUP | WM_CONTEXTMENU) {
                    PostThreadMessageW(GetCurrentThreadId(), MENU, 0, 0);
                }
                0
            }
            WM_CLOSE => {
                PostQuitMessage(0);
                0
            }
            WM_NCHITTEST => HTTRANSPARENT as isize,
            WM_MOUSEACTIVATE => MA_NOACTIVATE as isize,
            _ => {
                if msg >= 0xc000 && msg == RegisterWindowMessageW(w!("TaskbarCreated")) {
                    PostThreadMessageW(GetCurrentThreadId(), MENU, 1, 0);
                }
                DefWindowProcW(hwnd, msg, wp, lp)
            }
        }
    }
}

pub struct Surface {
    window: HWND,
    icon: HICON,
    tray: bool,
}
impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            if self.tray {
                Shell_NotifyIconW(NIM_DELETE, &self.data(""));
            }
            DestroyWindow(self.window);
            if !self.icon.is_null() {
                DestroyIcon(self.icon);
            }
        }
    }
}
impl Surface {
    pub fn new() -> Option<Self> {
        unsafe {
            let module = GetModuleHandleW(null());
            let class = WNDCLASSW {
                hInstance: module,
                lpszClassName: CLASS,
                lpfnWndProc: Some(procedure),
                ..Default::default()
            };
            if RegisterClassW(&class) == 0 {
                return None;
            }
            let window = CreateWindowExW(
                WS_EX_LAYERED
                    | WS_EX_TRANSPARENT
                    | WS_EX_TOPMOST
                    | WS_EX_TOOLWINDOW
                    | WS_EX_NOACTIVATE,
                CLASS,
                w!("Cotabby Rust"),
                WS_POPUP,
                0,
                0,
                1,
                1,
                null_mut(),
                null_mut(),
                module,
                null(),
            );
            if window.is_null() {
                return None;
            }
            let mut icon = LoadImageW(
                module,
                std::ptr::without_provenance(1),
                IMAGE_ICON,
                GetSystemMetrics(SM_CXSMICON),
                GetSystemMetrics(SM_CYSMICON),
                LR_DEFAULTCOLOR,
            );
            if icon.is_null() {
                icon = CopyIcon(LoadIconW(null_mut(), IDI_APPLICATION))
            }
            Some(Self {
                window,
                icon,
                tray: false,
            })
        }
    }
    fn data(&self, tip: &str) -> NOTIFYICONDATAW {
        let mut n = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.window,
            uID: 1,
            uFlags: NIF_ICON | NIF_TIP | NIF_MESSAGE,
            uCallbackMessage: TRAY,
            hIcon: self.icon,
            ..Default::default()
        };
        for (i, ch) in tip.encode_utf16().take(127).enumerate() {
            n.szTip[i] = ch
        }
        n
    }
    pub fn set_tray(&mut self, tip: &str) -> bool {
        let data = self.data(tip);
        unsafe {
            self.tray = (self.tray && Shell_NotifyIconW(NIM_MODIFY, &data) != 0)
                || Shell_NotifyIconW(NIM_ADD, &data) != 0;
        }
        self.tray
    }
    pub fn menu(&self, enabled: bool, ai: bool, mic: bool, has_ai: bool, has_voice: bool) -> i32 {
        unsafe {
            let menu = CreatePopupMenu();
            if menu.is_null() {
                return 0;
            }
            let item = |id, checked, title: &str| {
                AppendMenuW(
                    menu,
                    MF_STRING | if checked { MF_CHECKED } else { 0 },
                    id,
                    wide(title).as_ptr(),
                );
            };
            AppendMenuW(
                menu,
                MF_DISABLED | MF_GRAYED,
                0,
                w!("Cotabby Rust   ·   Local word completion"),
            );
            AppendMenuW(menu, MF_SEPARATOR, 0, null());
            item(1, enabled, "Enable completion");
            if has_ai {
                item(2, ai, "Use local Qwen when available");
            } else {
                AppendMenuW(
                    menu,
                    MF_DISABLED | MF_GRAYED,
                    0,
                    w!("Dictionary only   ·   Qwen unavailable"),
                );
            }
            if has_voice {
                item(4, mic, "Enable F13 dictation for this session");
            }
            AppendMenuW(
                menu,
                MF_DISABLED | MF_GRAYED,
                0,
                w!("Tab   Accept     Alt+1 / 2   Alternatives"),
            );
            AppendMenuW(menu, MF_SEPARATOR, 0, null());
            item(5, false, "About, privacy and license");
            item(3, false, "Exit Cotabby Rust");
            let mut pt = POINT::default();
            GetCursorPos(&mut pt);
            SetForegroundWindow(self.window);
            let id = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
                pt.x,
                pt.y,
                0,
                self.window,
                null(),
            );
            PostMessageW(self.window, WM_NULL, 0, 0);
            DestroyMenu(menu);
            id
        }
    }
    pub fn about(&self) {
        let body = concat!(
            "Cotabby Rust ",
            env!("CARGO_PKG_VERSION"),
            "  •  Unofficial Windows fork\n\n",
            "Based on Msde-7/cotabby-windows by the Cotabby contributors. Modified on 2026-12-19.\n\n",
            "This app uses a global key hook and reads text around the caret in supported fields. ",
            "Processing is local. Pause it before entering sensitive text. Optional dictation starts only after you enable it and press F13.\n\n",
            "GNU AGPL v3. You may modify and redistribute this software under that license. No warranty. ",
            "See LICENSE and THIRD_PARTY_LICENSES.md in the package. Matching source is in source.zip."
        );
        unsafe {
            MessageBoxW(
                null_mut(),
                wide(body).as_ptr(),
                w!("About Cotabby Rust"),
                MB_OK | MB_ICONINFORMATION,
            );
        }
    }
    pub fn hide(&self) {
        unsafe {
            ShowWindow(self.window, SW_HIDE);
        }
    }
    pub fn hint(&self, f: &Field, text: &str) -> bool {
        self.render(f, "", &[text.to_owned()]).is_some()
    }
    pub fn show(&self, f: &Field, o: &Offer) -> usize {
        let mut rows = Vec::new();
        let Some((_, suffix)) = o.insertion(0) else {
            return 0;
        };
        if o.replace {
            rows.push(format!("Tab     {suffix}"))
        }
        for (i, w) in o.words.iter().enumerate().skip(1).take(2) {
            rows.push(format!("Alt+{i}    {w}"))
        }
        let ghost = if o.replace { "" } else { suffix };
        self.render(f, ghost, &rows)
            .map_or(0, |n| n + usize::from(!ghost.is_empty()))
    }

    fn render(&self, f: &Field, ghost: &str, rows: &[String]) -> Option<usize> {
        unsafe {
            let mut monitor = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            let p = POINT { x: f.x, y: f.y };
            if GetMonitorInfoW(MonitorFromPoint(p, MONITOR_DEFAULTTONULL), &mut monitor) == 0 {
                return None;
            }
            let r = monitor.rcWork;
            if f.x < r.left || f.x >= r.right || f.y < r.top || f.y >= r.bottom {
                return None;
            }
            let h = f.height.clamp(14, 48);
            let size = (h * 4 / 5).clamp(13, 36);
            let row = size + 9;
            let room = (r.bottom - f.y - h - 4).max(0);
            let above = f.y - r.top - 4;
            let up = room < row * rows.len() as i32 && above > room;
            let n = rows
                .len()
                .min(((if up { above } else { room }) / row).max(0) as usize);
            if ghost.is_empty() && n == 0 {
                return None;
            }
            let extra = if n > 0 { n as i32 * row + 4 } else { 0 };
            let y = if up { f.y - extra } else { f.y };
            if y < r.top || y + h + extra > r.bottom {
                return None;
            }
            let screen = GetDC(null_mut());
            if screen.is_null() {
                return None;
            }
            let dc = CreateCompatibleDC(screen);
            let font = CreateFontW(
                -size,
                0,
                0,
                0,
                400,
                0,
                0,
                0,
                DEFAULT_CHARSET as u32,
                0,
                0,
                NONANTIALIASED_QUALITY as u32,
                0,
                w!("Segoe UI"),
            );
            let old = SelectObject(dc, font);
            let measure = |s: &str| {
                let w = wide(s);
                let mut dims = SIZE::default();
                GetTextExtentPoint32W(dc, w.as_ptr(), (w.len() - 1) as i32, &mut dims);
                dims.cx
            };
            let gw = measure(ghost) + 4;
            let rw = rows
                .iter()
                .take(n)
                .map(|s| measure(s) + 22)
                .max()
                .unwrap_or(0);
            let x = f.x.min(r.right - rw);
            let width = (f.x - x + gw).max(rw);
            let height = h + extra;
            let bmp = CreateCompatibleBitmap(screen, width, height);
            let old_bmp = SelectObject(dc, bmp);
            let mut ok = false;
            if !dc.is_null()
                && !bmp.is_null()
                && !font.is_null()
                && x >= r.left
                && x + width <= r.right
                && width <= 2048
            {
                let fill = |left, top, right, bottom, color| {
                    let b = CreateSolidBrush(color);
                    FillRect(
                        dc,
                        &RECT {
                            left,
                            top,
                            right,
                            bottom,
                        },
                        b,
                    );
                    DeleteObject(b);
                };
                let text = |s: &str, left, top, right, bottom, color| {
                    let w = wide(s);
                    SetTextColor(dc, color);
                    DrawTextW(
                        dc,
                        w.as_ptr(),
                        -1,
                        &mut RECT {
                            left,
                            top,
                            right,
                            bottom,
                        },
                        DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                    );
                };
                fill(0, 0, width, height, KEY);
                SetBkMode(dc, TRANSPARENT as i32);
                if !ghost.is_empty() {
                    text(ghost, f.x - x + 2, f.y - y, width, f.y - y + h, 0x00928780)
                }
                if n > 0 {
                    let top = if up { 0 } else { h + 4 };
                    fill(0, top, rw, top + extra - 4, 0x003D3028);
                    for (i, s) in rows.iter().take(n).enumerate() {
                        let at = top + i as i32 * row;
                        text(s, 10, at, rw - 6, at + row, 0x00FAF6EF)
                    }
                }
                if UpdateLayeredWindow(
                    self.window,
                    screen,
                    &POINT { x, y },
                    &SIZE {
                        cx: width,
                        cy: height,
                    },
                    dc,
                    &POINT::default(),
                    KEY,
                    null(),
                    ULW_COLORKEY,
                ) != 0
                {
                    ok = SetWindowPos(
                        self.window,
                        HWND_TOPMOST,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                    ) != 0;
                }
            }
            SelectObject(dc, old_bmp);
            SelectObject(dc, old);
            DeleteObject(font);
            DeleteObject(bmp);
            DeleteDC(dc);
            ReleaseDC(null_mut(), screen);
            ok.then_some(n)
        }
    }
}
