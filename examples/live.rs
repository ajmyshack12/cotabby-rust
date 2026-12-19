//! Optional attended-desktop test. Never runs as part of cargo test or the installed app.
//! Stops on focus loss. All reads and WM_SETTEXT calls belong to our disposable Edit control.
use std::{
    ptr::{null, null_mut},
    sync::atomic::{AtomicIsize, Ordering::SeqCst},
    time::{Duration, Instant},
};
use windows_sys::{
    Win32::{
        System::{LibraryLoader::GetModuleHandleW, SystemInformation::GetTickCount},
        UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::w,
};
static ROOT: AtomicIsize = AtomicIsize::new(0);
static EDIT: AtomicIsize = AtomicIsize::new(0);
const MARKER: usize = 0x43545253;
unsafe extern "system" fn guard(code: i32, wp: usize, lp: isize) -> isize {
    unsafe {
        if code == 0 {
            let e = &*(lp as *const KBDLLHOOKSTRUCT);
            if e.dwExtraInfo == MARKER && !focused() {
                return 1;
            }
        }
        CallNextHookEx(null_mut(), code, wp, lp)
    }
}
fn focused() -> bool {
    unsafe {
        GetForegroundWindow() as isize == ROOT.load(SeqCst)
            && GetFocus() as isize == EDIT.load(SeqCst)
    }
}
fn poll(ms: u64, done: impl Fn() -> bool) -> bool {
    let start = Instant::now();
    let mut msg = MSG::default();
    unsafe {
        while start.elapsed() < Duration::from_millis(ms) {
            while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            assert!(
                focused(),
                "Fixture lost focus. Still foreground = {}, own edit focused = {}. Stopping.",
                GetForegroundWindow() as isize == ROOT.load(SeqCst),
                GetFocus() as isize == EDIT.load(SeqCst)
            );
            if done() {
                return true;
            }
            MsgWaitForMultipleObjectsEx(0, null(), 2, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
        }
    }
    done()
}
fn send(keys: &[u16]) {
    assert!(focused());
    for modifier in [VK_LWIN, VK_RWIN, VK_SHIFT, VK_CONTROL, VK_MENU] {
        assert!(unsafe { GetAsyncKeyState(modifier as i32) } >= 0);
    }
    let mut items = Vec::new();
    for (key, flags) in keys
        .iter()
        .map(|k| (k, 0))
        .chain(keys.iter().rev().map(|k| (k, KEYEVENTF_KEYUP)))
    {
        items.push(INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: *key,
                    dwFlags: flags,
                    dwExtraInfo: MARKER,
                    ..Default::default()
                },
            },
        });
    }
    unsafe {
        assert_eq!(
            SendInput(
                items.len() as u32,
                items.as_ptr(),
                size_of::<INPUT>() as i32
            ),
            items.len() as u32
        )
    }
}
// Observe visibility only. No titles, text or pixels from other windows.
unsafe extern "system" fn visible(w: windows_sys::Win32::Foundation::HWND, ctx: isize) -> i32 {
    unsafe {
        let probe = &mut *(ctx as *mut (u32, bool));
        let mut pid = 0;
        GetWindowThreadProcessId(w, &mut pid);
        if pid == probe.0
            && IsWindowVisible(w) != 0
            && GetWindowLongW(w, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST != 0
        {
            probe.1 = true;
            return 0;
        }
        1
    }
}
fn main() {
    if !std::env::args().any(|a| a == "--fixture") {
        return;
    }
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(23));
        eprintln!("Test window timeout");
        std::process::exit(2);
    });
    unsafe {
        let mut last = LASTINPUTINFO {
            cbSize: size_of::<LASTINPUTINFO>() as u32,
            dwTime: 0,
        };
        if GetLastInputInfo(&mut last) == 0 || GetTickCount().wrapping_sub(last.dwTime) < 20_000 {
            println!("Skipped: input within the last 20 seconds.");
            return;
        }
        if std::env::args().any(|a| a == "--idle-only") {
            println!("Idle");
            return;
        }
        let pid = std::env::args().nth(2).map(|s| s.parse::<u32>().unwrap());
        let overlay = FindWindowW(w!("Cotabby.Rust.WordCompletion"), null());
        assert!(pid.is_some() || !overlay.is_null());
        let shown = || {
            if let Some(pid) = pid {
                let mut pair = (pid, false);
                EnumWindows(Some(visible), (&raw mut pair) as isize);
                pair.1
            } else {
                IsWindowVisible(overlay) != 0
            }
        };
        assert!(!shown());
        let module = GetModuleHandleW(null());
        let prev = GetForegroundWindow();
        let root = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            w!("STATIC"),
            w!("Cotabby test"),
            WS_OVERLAPPEDWINDOW,
            200,
            150,
            620,
            145,
            null_mut(),
            null_mut(),
            module,
            null(),
        );
        assert!(!root.is_null());
        let edit = CreateWindowExW(
            WS_EX_CLIENTEDGE,
            w!("EDIT"),
            w!(""),
            WS_CHILD | WS_VISIBLE | ES_AUTOHSCROLL as u32,
            16,
            22,
            500,
            32,
            root,
            null_mut(),
            module,
            null(),
        );
        assert!(!edit.is_null());
        ROOT.store(root as isize, SeqCst);
        EDIT.store(edit as isize, SeqCst);
        let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(guard), module, 0);
        assert!(!hook.is_null());
        ShowWindow(root, SW_SHOWNORMAL);
        SetForegroundWindow(root);
        SetFocus(edit);
        if !focused() {
            DestroyWindow(root);
            println!("Skipped: desktop did not grant focus.");
            return;
        }
        let test = |base: &str, key: u16, accept: &[u16], expected: &str| {
            println!("Starting fixture {expected}");
            let value: Vec<u16> = base.encode_utf16().chain([0]).collect();
            SetWindowTextW(edit, value.as_ptr());
            SendMessageW(edit, 177, base.len(), base.len() as isize);
            poll(130, || false);
            assert!(!shown());
            let start = Instant::now();
            send(&[key]);
            assert!(poll(3500, shown), "No offer for fixture {base}");
            let offer = start.elapsed().as_secs_f64() * 1000.;
            poll(45, || false);
            assert!(shown());
            println!("Offer visible, testing shortcut {accept:?}");
            send(accept);
            let matches = || {
                let mut text = [0; 200];
                let n = GetWindowTextW(edit, text.as_mut_ptr(), text.len() as i32) as usize;
                String::from_utf16_lossy(&text[..n]) == expected
            };
            assert!(
                poll(850, matches),
                "Fixture did not receive intended choice {expected}"
            );
            assert!(poll(500, || !shown()));
            println!("PASS {expected} visible in {offer:.1} ms");
            offer
        };
        if pid.is_some() {
            test(
                "Please send the info",
                VK_R,
                &[VK_TAB],
                "Please send the information",
            );
            poll(2800, || false);
            let mut times = Vec::new();
            for (base, k, expected) in [
                ("Can we schedule a mee", VK_T, "Can we schedule a meeting"),
                (
                    "Thank you for your assi",
                    VK_S,
                    "Thank you for your assistance",
                ),
                ("I will be there tomo", VK_R, "I will be there tomorrow"),
                (
                    "Please confirm your addr",
                    VK_E,
                    "Please confirm your address",
                ),
                ("Please check the sch", VK_E, "Please check the schedule"),
                (
                    "The new version is now avai",
                    VK_L,
                    "The new version is now available",
                ),
                (
                    "Please restart your comp",
                    VK_U,
                    "Please restart your computer",
                ),
            ] {
                times.push(test(base, k, &[VK_TAB], expected))
            }
            times.sort_by(f64::total_cmp);
            println!("Median of seven verified choices: {:.1} ms", times[3]);
        } else {
            test("info", VK_R, &[VK_TAB], "information");
            test("info", VK_R, &[VK_LMENU, VK_1], "informed");
            test("info", VK_R, &[VK_LMENU, VK_2], "inform");
            test(
                "Please send the info",
                VK_R,
                &[VK_TAB],
                "Please send the information",
            );
            test("/2+", VK_2, &[VK_TAB], "4");
        }
        UnhookWindowsHookEx(hook);
        if focused() && !prev.is_null() {
            SetForegroundWindow(prev);
        }
        DestroyWindow(root);
    }
}
