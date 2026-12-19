// Read the caret on the prediction worker. No focus polling, clipboard,
// screenshots, key history or fallback to a guessed insertion point.
use TextPatternRangeEndpoint_End as END;
use TextPatternRangeEndpoint_Start as START;
use std::{cell::Cell, mem::size_of, ptr};
use windows::{
    Win32::{
        Foundation::{CloseHandle, HWND, LPARAM, POINT, RECT, WPARAM},
        Graphics::Gdi::ClientToScreen,
        System::{Com::*, Ole::*, Threading::*, Variant::*},
        UI::{
            Accessibility::*,
            Input::{Ime::ImmGetDefaultIMEWnd, KeyboardAndMouse::GetKeyboardLayout},
            WindowsAndMessaging::*,
        },
    },
    core::PWSTR,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    pub hwnd: isize,
    pub identity: Vec<i32>,
    pub before: String,
    pub after: String,
    pub x: i32,
    pub y: i32,
    pub height: i32,
}

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}

pub struct Reader {
    ui: IUIAutomation2,
    request: IUIAutomationCacheRequest,
    primed: Cell<HWND>,
    // Release COM pointers before tearing down the worker's apartment.
    _com: Apartment,
}

impl Reader {
    pub fn new() -> Option<Self> {
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok().ok()?;
            let com = Apartment;
            let ui: IUIAutomation2 =
                CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).ok()?;
            ui.SetConnectionTimeout(300).ok()?;
            ui.SetTransactionTimeout(200).ok()?;
            // Batch properties into one provider request. In particular, don't
            // cache Value.Value, even for a field that looks safe.
            let request = ui.CreateCacheRequest().ok()?;
            for id in [
                UIA_ProcessIdPropertyId,
                UIA_ControlTypePropertyId,
                UIA_IsEnabledPropertyId,
                UIA_IsPasswordPropertyId,
                UIA_IsOffscreenPropertyId,
                UIA_NamePropertyId,
                UIA_HelpTextPropertyId,
                UIA_LocalizedControlTypePropertyId,
                UIA_AutomationIdPropertyId,
                UIA_ClassNamePropertyId,
                UIA_BoundingRectanglePropertyId,
                UIA_NativeWindowHandlePropertyId,
                UIA_IsValuePatternAvailablePropertyId,
                UIA_ValueIsReadOnlyPropertyId,
            ] {
                request.AddProperty(id).ok()?;
            }
            request.AddPattern(UIA_TextPatternId).ok()?;
            Some(Self {
                ui,
                request,
                primed: Cell::default(),
                _com: com,
            })
        }
    }

    /// The caller supplies the foreground HWND seen at the original input.
    /// Never reuse a previous read when a provider stops responding.
    pub fn read(&self, hwnd: isize) -> Option<Field> {
        unsafe {
            let root = HWND(hwnd as _);
            if root.is_invalid() || GetForegroundWindow() != root {
                return None;
            }
            let target = Target::new(root)?;
            let element = self.ui.GetFocusedElementBuildCache(&self.request).ok()?;
            let field = self.snapshot(&target, &element)?;
            // The top-level window can stay put while focus moves to a
            // different editor, another tab, or a password box.
            let current = self.ui.GetFocusedElement().ok()?;
            (self.ui.CompareElements(&element, &current).ok()?.as_bool()
                && GetForegroundWindow() == root)
                .then_some(field)
        }
    }

    fn snapshot(&self, target: &Target, e: &IUIAutomationElement) -> Option<Field> {
        unsafe {
            let pid = e.CachedProcessId().ok()?;
            let native = e.CachedNativeWindowHandle().ok()?;
            if pid <= 0
                || !target.owns(pid as u32, native)
                || !e.CachedIsEnabled().ok()?.as_bool()
                || e.CachedIsPassword().ok()?.as_bool()
                || e.CachedIsOffscreen().ok()?.as_bool()
            {
                return None;
            }
            let kind = e.CachedControlType().ok()?;
            if ![
                UIA_EditControlTypeId,
                UIA_DocumentControlTypeId,
                UIA_ComboBoxControlTypeId,
                UIA_PaneControlTypeId,
            ]
            .contains(&kind)
            {
                return None;
            }
            let class = e.CachedClassName().ok()?.to_string();
            if class.split_whitespace().any(|s| s.starts_with("xterm")) {
                return None;
            }
            if class == "Chrome_RenderWidgetHostHWND"
                && !native.is_invalid()
                && self.primed.get() != native
            {
                // Chromium/Electron can defer building the accessibility tree.
                self.primed.set(native);
                SendMessageTimeoutW(
                    native,
                    WM_GETOBJECT,
                    WPARAM(0),
                    LPARAM(UiaRootObjectId as isize),
                    SMTO_ABORTIFHUNG,
                    80,
                    None,
                );
            }
            let labels = [
                e.CachedName().ok()?,
                e.CachedHelpText().ok()?,
                e.CachedLocalizedControlType().ok()?,
                e.CachedAutomationId().ok()?,
            ];
            if labels
                .iter()
                .any(|s| !s.is_empty() && private_label(&s.to_string()))
            {
                return None;
            }
            let has_value = bool::try_from(
                &e.GetCachedPropertyValue(UIA_IsValuePatternAvailablePropertyId)
                    .ok()?,
            )
            .ok()?;
            if has_value {
                let ro = e
                    .GetCachedPropertyValueEx(UIA_ValueIsReadOnlyPropertyId, true)
                    .ok()?;
                if ro.vt() != VT_BOOL || bool::try_from(&ro).ok()? {
                    return None;
                }
            }
            let text: IUIAutomationTextPattern = e.GetCachedPatternAs(UIA_TextPatternId).ok()?;
            let selection = text.GetSelection().ok()?;
            if selection.Length().ok()? != 1 {
                return None;
            }
            let caret = selection.GetElement(0).ok()?;
            if caret.CompareEndpoints(START, &caret, END).ok()? != 0 {
                return None;
            }
            // RichEdit and WPF rich documents may expose TextPattern only.
            if !has_value {
                let ro = caret.GetAttributeValue(UIA_IsReadOnlyAttributeId).ok()?;
                if ro.vt() != VT_BOOL || bool::try_from(&ro).ok()? {
                    return None;
                }
            }
            let ids = Array::new(e.GetRuntimeId().ok()?, VT_I4, 128)?;
            let mut identity = Vec::with_capacity(ids.len as usize + 1);
            identity.push(pid);
            for i in 0..ids.len {
                identity.push(ids.int_at(i)?);
            }
            let bounds = e.CachedBoundingRectangle().ok()?;
            let (before, after) = around(&text, &caret)?;
            if address_or_hint(&before, &after) {
                return None;
            }
            let (x, y, height) = position(&caret, &bounds, target, &before)?;
            Some(Field {
                hwnd: target.root.0 as isize,
                identity,
                before,
                after,
                x,
                y,
                height,
            })
        }
    }
}

fn around(
    text: &IUIAutomationTextPattern,
    caret: &IUIAutomationTextRange,
) -> Option<(String, String)> {
    unsafe {
        let doc = text.DocumentRange().ok()?;
        let left = doc.Clone().ok()?;
        left.MoveEndpointByRange(END, caret, START).ok()?;
        // Character moves can take seconds in WPF. Read short prefixes
        // directly. For long documents, use words rather than visual lines
        // since browsers can change line wrapping while scrolling the caret.
        const LIMIT: i32 = 2048;
        let mut before = left.GetText(LIMIT + 1).ok()?;
        if before.len() > LIMIT as usize {
            let local = caret.Clone().ok()?;
            local.MoveEndpointByUnit(START, TextUnit_Word, -16).ok()?;
            before = local.GetText(LIMIT + 1).ok()?;
            if before.len() > LIMIT as usize {
                return None;
            }
        }
        doc.MoveEndpointByRange(START, caret, END).ok()?;
        let after = doc.GetText(168).ok()?;
        Some((before.to_string(), after.to_string()))
    }
}

fn position(
    caret: &IUIAutomationTextRange,
    bounds: &RECT,
    target: &Target,
    before: &str,
) -> Option<(i32, i32, i32)> {
    let valid = |&(x, y, h): &(i32, i32, i32)| {
        (2..=512).contains(&h)
            && x >= bounds.left.saturating_sub(8)
            && x <= bounds.right.saturating_add(8)
            && y.saturating_add(h) >= bounds.top
            && y <= bounds.bottom
    };
    unsafe {
        if let Some(pos) = rectangle(caret, false).filter(valid) {
            return Some(pos);
        }
        let gui = &target.gui;
        if !gui.hwndCaret.is_invalid() && gui.hwndCaret == gui.hwndFocus {
            let mut point = POINT {
                x: gui.rcCaret.left,
                y: gui.rcCaret.top,
            };
            let h = gui.rcCaret.bottom.saturating_sub(gui.rcCaret.top);
            if ClientToScreen(gui.hwndCaret, &mut point).as_bool() && valid(&(point.x, point.y, h))
            {
                return Some((point.x, point.y, h));
            }
        }
        if !before.is_empty() && !before.ends_with(['\n', '\r']) {
            // Firefox can return no box for a collapsed selection.
            let left = caret.Clone().ok()?;
            left.MoveEndpointByUnit(START, TextUnit_Line, -1).ok()?;
            if let Some(pos) = rectangle(&left, true).filter(valid) {
                return Some(pos);
            }
        }
        if before.is_empty() && bounds.right > bounds.left && bounds.bottom > bounds.top {
            // An empty field still needs to be available for F13 dictation.
            return Some((
                bounds.left,
                bounds.top,
                bounds.bottom.saturating_sub(bounds.top).min(24),
            ));
        }
        None
    }
}

fn rectangle(range: &IUIAutomationTextRange, right_edge: bool) -> Option<(i32, i32, i32)> {
    let rects = Array::new(unsafe { range.GetBoundingRectangles().ok()? }, VT_R8, 4096)?;
    if rects.len % 4 != 0 {
        return None;
    }
    let i = rects.len - 4;
    let mut x = rects.double_at(i)?;
    if right_edge {
        x += rects.double_at(i + 2)?;
    }
    Some((
        x.round() as i32,
        rects.double_at(i + 1)?.round() as i32,
        rects.double_at(i + 3)?.round() as i32,
    ))
}

// UI Automation transfers ownership of these arrays to the caller.
struct Array {
    ptr: *mut SAFEARRAY,
    len: i32,
    kind: VARENUM,
}
impl Drop for Array {
    fn drop(&mut self) {
        unsafe {
            let _ = SafeArrayDestroy(self.ptr);
        }
    }
}
impl Array {
    fn new(ptr: *mut SAFEARRAY, kind: VARENUM, max: i32) -> Option<Self> {
        if ptr.is_null() {
            return None;
        }
        let mut result = Self { ptr, len: 0, kind };
        unsafe {
            if SafeArrayGetDim(ptr) != 1
                || SafeArrayGetLBound(ptr, 1).ok()? != 0
                || SafeArrayGetVartype(ptr).ok()? != kind
                || SafeArrayGetElemsize(ptr) != if kind == VT_I4 { 4 } else { 8 }
            {
                return None;
            }
            result.len = SafeArrayGetUBound(ptr, 1).ok()?.checked_add(1)?;
            (1..=max).contains(&result.len).then_some(result)
        }
    }
    fn int_at(&self, i: i32) -> Option<i32> {
        if self.kind != VT_I4 {
            return None;
        }
        let mut v = 0i32;
        unsafe {
            SafeArrayGetElement(self.ptr, &i, ptr::from_mut(&mut v).cast()).ok()?;
        }
        Some(v)
    }
    fn double_at(&self, i: i32) -> Option<f64> {
        if self.kind != VT_R8 {
            return None;
        }
        let mut v = 0f64;
        unsafe {
            SafeArrayGetElement(self.ptr, &i, ptr::from_mut(&mut v).cast()).ok()?;
        }
        v.is_finite().then_some(v)
    }
}

struct Target {
    root: HWND,
    pid: u32,
    gui: GUITHREADINFO,
}
impl Target {
    fn new(root: HWND) -> Option<Self> {
        unsafe {
            let mut pid = 0;
            let tid = GetWindowThreadProcessId(root, Some(&mut pid));
            if tid == 0 || !allowed_process(pid) {
                return None;
            }
            let mut gui = GUITHREADINFO {
                cbSize: size_of::<GUITHREADINFO>() as u32,
                ..Default::default()
            };
            GetGUIThreadInfo(tid, &mut gui).ok()?;
            if matches!(GetKeyboardLayout(tid).0 as usize & 0x3ff, 4 | 17 | 18) {
                let ime = ImmGetDefaultIMEWnd(gui.hwndFocus);
                if !ime.is_invalid() {
                    let query = |cmd| {
                        let mut result = 0;
                        (SendMessageTimeoutW(
                            ime,
                            WM_IME_CONTROL,
                            WPARAM(cmd),
                            LPARAM(0),
                            SMTO_ABORTIFHUNG,
                            20,
                            Some(&mut result),
                        )
                        .0 != 0)
                            .then_some(result)
                    };
                    if query(5)? != 0 && query(1)? & 1 != 0 {
                        return None;
                    }
                }
            }
            Some(Self { root, pid, gui })
        }
    }
    fn owns(&self, pid: u32, native: HWND) -> bool {
        unsafe {
            if !native.is_invalid() && native != self.root && !IsChild(self.root, native).as_bool()
            {
                return false;
            }
            if pid == self.pid {
                return true;
            }
            let mut child_pid = 0;
            !self.gui.hwndFocus.is_invalid()
                && IsChild(self.root, self.gui.hwndFocus).as_bool()
                && GetWindowThreadProcessId(self.gui.hwndFocus, Some(&mut child_pid)) != 0
                && pid == child_pid
                && allowed_process(pid)
        }
    }
}

fn allowed_process(pid: u32) -> bool {
    if pid == 0 || pid == std::process::id() {
        return false;
    }
    unsafe {
        let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return false;
        };
        let mut buf = [0u16; 1024];
        let mut count = buf.len() as u32;
        let result = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut count,
        );
        let _ = CloseHandle(handle);
        if result.is_err() {
            return false;
        }
        let name = buf[..count as usize]
            .rsplit(|&x| x == b'\\' as u16)
            .next()
            .unwrap_or_default();
        !matches!(
            String::from_utf16_lossy(name)
                .to_ascii_lowercase()
                .trim_end_matches(".exe"),
            "" | "windowsterminal"
                | "openconsole"
                | "conhost"
                | "cmd"
                | "powershell"
                | "pwsh"
                | "wezterm-gui"
                | "alacritty"
                | "kitty"
                | "mintty"
                | "conemu"
                | "conemu64"
                | "hyper"
                | "tabby"
                | "warp"
                | "rio"
                | "putty"
                | "wsl"
                | "bash"
                | "credentialuibroker"
                | "logonui"
                | "keepass"
                | "keepassxc"
                | "1password"
                | "bitwarden"
                | "cotabby"
        )
    }
}

fn private_label(s: &str) -> bool {
    if s.len() > 1024 {
        return true;
    }
    let lower = s.to_lowercase();
    // Preserve combining characters in Hindi and Thai labels.
    let normalized: String = lower
        .chars()
        .filter(|c| !c.is_whitespace() && !c.is_ascii_punctuation())
        .collect();
    const MARKERS: &[&str] = &[
        "secure",
        "password",
        "passcode",
        "passphrase",
        "cvv",
        "cvc",
        "securitycode",
        "verificationcode",
        "onetime",
        "socialsecurity",
        "cardnumber",
        "creditcard",
        "cardexpiry",
        "cardexpiration",
        "cardholder",
        "passwort",
        "kennwort",
        "sicherheitscode",
        "kartennummer",
        "kartenprüfnummer",
        "motdepasse",
        "codedesécurité",
        "numérodecarte",
        "cryptogramme",
        "contraseña",
        "contrasena",
        "clavedeacceso",
        "códigodeseguridad",
        "númerodetarjeta",
        "senha",
        "códigodesegurança",
        "númerodocartão",
        "codicedisicurezza",
        "numerodellacarta",
        "wachtwoord",
        "beveiligingscode",
        "kaartnummer",
        "lösenord",
        "säkerhetskod",
        "adgangskode",
        "kodeord",
        "passord",
        "salasana",
        "hasło",
        "heslo",
        "şifre",
        "пароль",
        "κωδικόςπρόσβασης",
        "パスワード",
        "暗証番号",
        "セキュリティコード",
        "密码",
        "密碼",
        "验证码",
        "驗證碼",
        "비밀번호",
        "암호",
        "인증번호",
        "كلمةالمرور",
        "كلمةالسر",
        "סיסמה",
        "पासवर्ड",
        "mậtkhẩu",
        "katasandi",
        "รหัสผ่าน",
        "username",
        "userid",
        "login",
        "signin",
        "authcode",
        "authenticationcode",
        "2fa",
        "twofactor",
        "passwd",
        "apikey",
        "secretkey",
        "accesstoken",
        "totp",
        "otpcode",
        "identifierid",
        "pincode",
        "enterpin",
        "pininput",
        "ssn",
        "msisdn",
        "mobilenumber",
        "phonenumber",
        "otpin",
        "otpfield",
        "enterotp",
        "pwdinput",
        "pwdfield",
        "mfacode",
        "pinfield",
        "verificationpin",
        "currentpin",
        "newpin",
        "confirmpin",
    ];
    if MARKERS.iter().any(|m| normalized.contains(m)) {
        return true;
    }
    let words = lower.split(|c: char| !c.is_alphanumeric());
    if words.clone().any(|w| {
        matches!(
            w,
            "pwd" | "pin" | "otp" | "mfa" | "logon" | "expiry" | "expiration" | "tel"
        )
    }) {
        return true;
    }
    !words.clone().any(|w| {
        matches!(
            w,
            "subject"
                | "message"
                | "body"
                | "preview"
                | "title"
                | "signature"
                | "template"
                | "comment"
                | "notes"
                | "reply"
                | "search"
        )
    }) && (normalized.contains("email")
        || normalized.contains("phone")
        || words.clone().any(|w| matches!(w, "mail" | "mobile")))
}

fn address_or_hint(before: &str, after: &str) -> bool {
    let token = before.split_whitespace().next_back().unwrap_or("");
    token.contains('@')
        || after
            .split_whitespace()
            .next()
            .is_some_and(|s| s.contains('@'))
        || after
            .split('\n')
            .nth(1)
            .is_some_and(|hint| hint.trim_end_matches('\r') == "tab")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn labels() {
        for s in [
            "PIN",
            "user_name",
            "Card-Number",
            "OTP",
            "Your password",
            "Contraseña",
            "密码",
            "verificationCode",
            "e-mail",
            "mật khẩu",
            "पासवर्ड",
            "รหัสผ่าน",
            "OTP_input",
            "pwdField",
        ] {
            assert!(private_label(s), "{s}");
        }
        for s in [
            "Email subject",
            "Codex editor",
            "ProseMirror",
            "Writing area",
            "Shopping list",
            "chat-input",
        ] {
            assert!(!private_label(s), "{s}");
        }
    }
    #[test]
    fn address_and_host_hint() {
        assert!(address_or_hint("a@b", ""));
        assert!(address_or_hint("prefix", "@domain"));
        assert!(address_or_hint("word", " remainder\r\ntab\n"));
        assert!(!address_or_hint("word", " more\ntext"));
    }
}
