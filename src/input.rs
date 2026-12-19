use std::{
    ptr::null_mut,
    sync::atomic::{AtomicBool, AtomicIsize, AtomicUsize, Ordering::SeqCst},
};
use windows_sys::Win32::{
    Foundation::*,
    System::{LibraryLoader::GetModuleHandleW, Threading::GetCurrentThreadId},
    UI::{Accessibility::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

pub const KEY: u32 = WM_APP + 1;
pub const VOICE: u32 = KEY + 1;
pub const ACCEPT: u32 = KEY + 2;
pub const CLEAR: u32 = KEY + 3;
const MARKER: usize = 0x434F5441;
static SEQ: AtomicUsize = AtomicUsize::new(1);
static SLOTS: AtomicUsize = AtomicUsize::new(0);
static OWNER: AtomicIsize = AtomicIsize::new(0);
static TARGET: AtomicIsize = AtomicIsize::new(0);
pub fn target() -> isize {
    TARGET.load(SeqCst)
}
static ENABLED: AtomicBool = AtomicBool::new(false);
static MIC: AtomicBool = AtomicBool::new(false);
static ALT_CHOICE: AtomicBool = AtomicBool::new(false);
static SWALLOWED: [AtomicBool; 256] = [const { AtomicBool::new(false) }; 256];
pub fn sequence() -> usize {
    SEQ.load(SeqCst)
}
pub fn foreground() -> isize {
    unsafe { GetForegroundWindow() as isize }
}
pub fn current(seq: usize, hwnd: isize) -> bool {
    seq == sequence() && ENABLED.load(SeqCst) && hwnd != 0 && foreground() == hwnd
}
pub fn enable(value: bool, mic: bool) {
    ENABLED.store(value, SeqCst);
    MIC.store(mic, SeqCst);
}
pub fn shown(hwnd: isize, n: usize) {
    OWNER.store(hwnd, SeqCst);
    SLOTS.store(n, SeqCst);
}
pub fn cancel() -> usize {
    shown(0, 0);
    SEQ.fetch_add(1, SeqCst).wrapping_add(1)
}
fn signal(msg: u32, seq: usize, value: isize) -> bool {
    unsafe { PostThreadMessageW(GetCurrentThreadId(), msg, seq, value) != 0 }
}
fn dismiss() {
    signal(CLEAR, cancel(), 0);
}
fn held(k: u16) -> bool {
    unsafe { GetAsyncKeyState(k as i32) < 0 }
}
fn route(k: u16, alt: bool, shift: bool, other: bool, slots: usize) -> Option<usize> {
    if shift || other {
        return None;
    }
    let i = match (alt, k) {
        (false, VK_TAB | VK_OEM_3) => 0,
        (true, VK_1) => 1,
        (true, VK_2) => 2,
        _ => return None,
    };
    (i < slots).then_some(i)
}

unsafe extern "system" fn key(code: i32, wp: usize, lp: isize) -> isize {
    unsafe {
        if code == HC_ACTION as i32 {
            let e = &*(lp as *const KBDLLHOOKSTRUCT);
            if e.dwExtraInfo != MARKER && e.vkCode < 256 {
                let k = e.vkCode as u16;
                let up = e.flags & LLKHF_UP != 0;
                // The foreground app saw Alt down but never saw the swallowed digit.
                // A quick release can arrive before the UIA thread inserts anything.
                // Keep the menu neutral even when the entire chord arrived in one batch.
                if matches!(k, VK_LMENU | VK_RMENU | VK_MENU)
                    && ALT_CHOICE.swap(false, SeqCst)
                    && up
                {
                    let release = [
                        packet(0xe8, 0, 0),
                        packet(0xe8, 0, KEYEVENTF_KEYUP),
                        packet(
                            k,
                            e.scanCode as u16,
                            KEYEVENTF_KEYUP | (e.flags & LLKHF_EXTENDED),
                        ),
                    ];
                    if SendInput(3, release.as_ptr(), size_of::<INPUT>() as i32) == 3 {
                        return 1;
                    }
                }
                let eaten = &SWALLOWED[k as usize];
                if eaten.load(SeqCst) {
                    if up {
                        eaten.store(false, SeqCst)
                    }
                    return 1;
                }
                if !up
                    && ENABLED.load(SeqCst)
                    && !matches!(k, VK_SHIFT | VK_MENU | VK_CONTROL | VK_LSHIFT..=VK_RMENU)
                {
                    let other = held(VK_CONTROL) || held(VK_LWIN) || held(VK_RWIN);
                    let alt = held(VK_MENU);
                    let shift = held(VK_SHIFT);
                    let hwnd = foreground();
                    let slots = if OWNER.load(SeqCst) == hwnd {
                        SLOTS.load(SeqCst)
                    } else {
                        0
                    };
                    let consume = if k == VK_F13
                        && e.flags & LLKHF_INJECTED == 0
                        && !other
                        && !alt
                        && !shift
                        && MIC.load(SeqCst)
                    {
                        signal(VOICE, sequence(), hwnd)
                    } else if let Some(i) = route(k, alt, shift, other, slots) {
                        signal(ACCEPT, cancel(), i as isize)
                    } else {
                        let seq = cancel();
                        if !alt
                            && !other
                            && matches!(k,VK_A..=VK_Z|VK_0..=VK_9|VK_BACK|VK_DELETE|VK_OEM_1..=VK_OEM_3|VK_OEM_4..=VK_OEM_7|VK_NUMPAD0..=VK_DIVIDE)
                        {
                            // Retain only a short-lived publication check for plain letters.
                            let ch = if (VK_A..=VK_Z).contains(&k) {
                                k as isize
                            } else {
                                0
                            };
                            TARGET.store(hwnd, SeqCst);
                            signal(KEY, seq, ch);
                        } else {
                            signal(CLEAR, seq, 0);
                        }
                        false
                    };
                    if consume {
                        if alt {
                            ALT_CHOICE.store(true, SeqCst);
                        }
                        eaten.store(true, SeqCst);
                        return 1;
                    }
                }
            }
        }
        CallNextHookEx(null_mut(), code, wp, lp)
    }
}
unsafe extern "system" fn click(code: i32, wp: usize, lp: isize) -> isize {
    if code == HC_ACTION as i32
        && matches!(
            wp as u32,
            WM_LBUTTONDOWN
                | WM_RBUTTONDOWN
                | WM_MBUTTONDOWN
                | WM_MOUSEWHEEL
                | WM_MOUSEHWHEEL
                | WM_XBUTTONDOWN
        )
    {
        dismiss()
    }
    unsafe { CallNextHookEx(null_mut(), code, wp, lp) }
}
unsafe extern "system" fn changed(
    _: HWINEVENTHOOK,
    event: u32,
    w: HWND,
    _: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    if event == EVENT_SYSTEM_FOREGROUND
        || w.is_null()
        || unsafe { GetAncestor(w, GA_ROOT) == GetForegroundWindow() }
    {
        dismiss()
    }
}

pub struct Hooks {
    keys: HHOOK,
    mouse: HHOOK,
    focus: HWINEVENTHOOK,
    front: HWINEVENTHOOK,
}
impl Hooks {
    pub fn new() -> Option<Self> {
        unsafe {
            let module = GetModuleHandleW(std::ptr::null());
            let event = |kind| {
                SetWinEventHook(
                    kind,
                    kind,
                    null_mut(),
                    Some(changed),
                    0,
                    0,
                    WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
                )
            };
            let h = Self {
                keys: SetWindowsHookExW(WH_KEYBOARD_LL, Some(key), module, 0),
                mouse: null_mut(),
                focus: event(EVENT_OBJECT_FOCUS),
                front: event(EVENT_SYSTEM_FOREGROUND),
            };
            (!h.keys.is_null() && !h.front.is_null() && !h.focus.is_null()).then_some(h)
        }
    }
    pub fn watch_clicks(&mut self, yes: bool) -> bool {
        unsafe {
            if yes && self.mouse.is_null() {
                self.mouse = SetWindowsHookExW(
                    WH_MOUSE_LL,
                    Some(click),
                    GetModuleHandleW(std::ptr::null()),
                    0,
                );
            }
            if !yes && !self.mouse.is_null() {
                UnhookWindowsHookEx(self.mouse);
                self.mouse = null_mut();
            }
            !yes || !self.mouse.is_null()
        }
    }
}
impl Drop for Hooks {
    fn drop(&mut self) {
        unsafe {
            self.watch_clicks(false);
            if !self.keys.is_null() {
                UnhookWindowsHookEx(self.keys);
            }
            if !self.front.is_null() {
                UnhookWinEvent(self.front);
            }
            if !self.focus.is_null() {
                UnhookWinEvent(self.focus);
            }
        }
    }
}

fn packet(vk: u16, scan: u16, flags: u32) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: scan,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: MARKER,
            },
        },
    }
}
fn batch(delete: usize, text: &str, alt: Option<u16>) -> Vec<INPUT> {
    let mut input = Vec::with_capacity(2 * (text.len() + delete) + 6);
    let mask = [packet(0xe8, 0, 0), packet(0xe8, 0, KEYEVENTF_KEYUP)];
    if let Some(vk) = alt {
        input.extend(mask);
        input.push(packet(vk, 0, KEYEVENTF_KEYUP));
    }
    for _ in 0..delete {
        input.extend([packet(VK_BACK, 0, 0), packet(VK_BACK, 0, KEYEVENTF_KEYUP)])
    }
    for ch in text.encode_utf16() {
        input.extend([
            packet(0, ch, KEYEVENTF_UNICODE),
            packet(0, ch, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP),
        ]);
    }
    if let Some(vk) = alt {
        input.push(packet(vk, 0, 0));
        input.extend(mask)
    }
    input
}
// The UIA thread has just revalidated the complete focused snapshot.
// Check the foreground once more and submit all events as a single unit.
pub fn insert(seq: usize, hwnd: isize, delete: usize, text: &str, alternate: bool) -> bool {
    if text.is_empty()
        || delete > 100
        || text.chars().any(char::is_control)
        || [VK_CONTROL, VK_SHIFT, VK_LWIN, VK_RWIN]
            .into_iter()
            .any(held)
    {
        return false;
    }
    let alt = [VK_LMENU, VK_RMENU].into_iter().find(|k| held(*k));
    if alt.is_some() && !alternate {
        return false;
    }
    let data = batch(delete, text, alt);
    current(seq, hwnd)
        && unsafe {
            SendInput(data.len() as u32, data.as_ptr(), size_of::<INPUT>() as i32)
                == data.len() as u32
        }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn routing() {
        assert_eq!(route(VK_TAB, false, false, false, 1), Some(0));
        assert_eq!(route(VK_TAB, false, true, false, 1), None);
        assert_eq!(route(VK_TAB, false, false, false, 0), None);
        assert_eq!(route(VK_1, true, false, false, 2), Some(1));
        assert_eq!(route(VK_2, true, false, false, 2), None);
        assert_eq!(route(VK_2, true, false, false, 3), Some(2));
        assert_eq!(route(VK_2, true, false, true, 3), None);
        assert_eq!(route(VK_NUMPAD1, true, false, false, 3), None);
    }
    #[test]
    fn packets() {
        let events = batch(2, "🌍", None);
        assert_eq!(events.len(), 8);
        assert_eq!(unsafe { events[0].Anonymous.ki.wVk }, VK_BACK);
        let units: Vec<u16> = events[4..]
            .chunks_exact(2)
            .map(|k| unsafe { k[0].Anonymous.ki.wScan })
            .collect();
        assert_eq!(String::from_utf16(&units).unwrap(), "🌍");
    }
}
