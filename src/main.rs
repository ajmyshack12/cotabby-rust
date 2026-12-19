#![windows_subsystem = "windows"]
mod input;
mod ui;
use cotabby_native::{
    engine::Engine,
    focus::{Field, Reader},
    voice,
    words::Offer,
};
use input::{current, sequence};
use std::{
    ptr::{null, null_mut},
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::{Duration, Instant},
};
use windows_sys::{
    Win32::{
        Foundation::*,
        System::{Power::*, Threading::*},
        UI::{HiDpi::*, WindowsAndMessaging::*},
    },
    core::w,
};

const UPDATE: u32 = WM_APP + 20;

enum Request {
    Predict(usize, isize, u8, bool, Instant),
    Insert(usize, Field, usize, String, bool, Instant),
    Listen(usize, isize),
    Release,
}
enum ResultMsg {
    Offer(usize, Field, Offer),
    MicReady(usize, Field),
    MicDone(usize, Field, Result<String, String>),
    Status(usize, Field, String),
}
#[derive(Clone)]
struct Results {
    tx: Sender<ResultMsg>,
    thread: u32,
}
impl Results {
    fn push(&self, msg: ResultMsg) {
        if self.tx.send(msg).is_ok() {
            unsafe {
                PostThreadMessageW(self.thread, UPDATE, 0, 0);
            }
        }
    }
}
fn saving() -> bool {
    let mut state = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut state) != 0 && state.SystemStatusFlag != 0 }
}

fn worker(rx: Receiver<Request>, out: Results, ready: Sender<bool>) {
    let Some(reader) = Reader::new() else {
        let _ = ready.send(false);
        return;
    };
    let engine = Engine::default();
    let _ = ready.send(true);
    for cmd in rx {
        match cmd {
            Request::Release => engine.release(),
            Request::Predict(s, h, ch, ai, started) => {
                if !current(s, h) || saving() || started.elapsed() > Duration::from_millis(200) {
                    continue;
                }
                if let Some((f, o)) =
                    engine.predict(started, ch, ai, || current(s, h), || reader.read(h))
                {
                    out.push(ResultMsg::Offer(s, f, o));
                }
            }
            Request::Insert(s, f, n, text, alt, t) => {
                if t.elapsed() < Duration::from_millis(300)
                    && current(s, f.hwnd)
                    && reader.read(f.hwnd).as_ref() == Some(&f)
                    && t.elapsed() < Duration::from_millis(300)
                {
                    input::insert(s, f.hwnd, n, &text, alt);
                }
            }
            Request::Listen(s, h) => {
                if current(s, h)
                    && let Some(field) = reader.read(h)
                    && current(s, h)
                {
                    out.push(ResultMsg::MicReady(s, field))
                }
            }
        }
    }
}

fn record(seq: usize, field: Field, stop: Receiver<()>, out: Results) {
    let active = || current(seq, field.hwnd);
    if !active() {
        return;
    }
    let result = voice::start().and_then(|recorder| {
        let start = Instant::now();
        while active() {
            match stop.recv_timeout(Duration::from_millis(30)) {
                Ok(()) => break,
                Err(mpsc::RecvTimeoutError::Disconnected) => return Err("Canceled".into()),
                Err(_) if start.elapsed().as_secs() >= voice::MAX_SECONDS => break,
                Err(_) => {}
            }
        }
        if !active() {
            return Err("Canceled".into());
        }
        out.push(ResultMsg::Status(
            seq,
            field.clone(),
            "Transcribing locally…".into(),
        ));
        recorder.finish_while(active)
    });
    if active() {
        out.push(ResultMsg::MicDone(seq, field, result))
    }
}

struct Controller {
    ui: ui::Surface,
    hooks: input::Hooks,
    request: Sender<Request>,
    out: Results,
    offer: Option<(Field, Offer)>,
    mic_stop: Option<Sender<()>>,
    dictating: bool,
    enabled: bool,
    ai: bool,
    mic: bool,
    has_ai: bool,
    has_voice: bool,
    timer: usize,
    retry: usize,
}
impl Controller {
    fn reset(&mut self) {
        input::shown(0, 0);
        self.ui.hide();
        self.offer = None;
        self.hooks.watch_clicks(false);
        self.mic_stop = None;
        self.dictating = false;
        if self.timer != 0 {
            unsafe {
                KillTimer(null_mut(), self.timer);
            }
            self.timer = 0
        }
    }
    fn expire(&mut self, ms: u32) {
        self.timer = unsafe { SetTimer(null_mut(), self.timer, ms, None) };
    }
    fn tray(&mut self) -> bool {
        let tip = if !self.enabled {
            "Cotabby Rust · Paused"
        } else if self.mic && !self.ai {
            "Cotabby Rust · Dictionary · F13 dictation"
        } else if !self.ai {
            "Cotabby Rust · Dictionary only"
        } else if self.mic {
            "Cotabby Rust · Qwen enabled · F13 dictation"
        } else {
            "Cotabby Rust · Qwen enabled"
        };
        let ok = self.ui.set_tray(tip);
        input::enable(ok && self.enabled, self.mic);
        if !ok {
            input::cancel();
            self.reset();
            if self.retry == 0 {
                self.retry = unsafe { SetTimer(null_mut(), 0, 1500, None) }
            }
        } else if self.retry != 0 {
            unsafe {
                KillTimer(null_mut(), self.retry);
            }
            self.retry = 0;
        }
        ok
    }
    fn key(&mut self, msg: u32, s: usize, value: isize) {
        if s != sequence() || !self.enabled {
            return;
        }
        let now = Instant::now();
        if msg == input::VOICE && self.dictating {
            if let Some(stop) = self.mic_stop.take() {
                let _ = stop.send(());
            }
            return;
        }
        let offer = self.offer.take();
        self.reset();
        let request = match msg {
            input::KEY => Request::Predict(s, input::target(), value as u8, self.ai, now),
            input::ACCEPT => {
                let Some((f, o)) = offer else { return };
                if !current(s, f.hwnd) || !f.before.ends_with(&o.prefix) {
                    return;
                }
                let Some((n, text)) = o.insertion(value as usize) else {
                    return;
                };
                Request::Insert(s, f, n, text.to_owned(), value > 0, now)
            }
            input::VOICE if self.mic && current(s, value) => {
                let s = input::cancel();
                Request::Listen(s, value)
            }
            _ => return,
        };
        let _ = self.request.send(request);
    }
    fn update(&mut self, result: ResultMsg) {
        match result {
            ResultMsg::Offer(s, f, o) if current(s, f.hwnd) => {
                self.reset();
                if !self.hooks.watch_clicks(true) {
                    return;
                }
                let count = self.ui.show(&f, &o);
                if count == 0 || !current(s, f.hwnd) {
                    self.reset();
                    return;
                }
                input::shown(f.hwnd, count);
                self.offer = Some((f, o));
                self.expire(8000);
            }
            ResultMsg::MicReady(s, f) if current(s, f.hwnd) => {
                if !self.hooks.watch_clicks(true)
                    || !self
                        .ui
                        .hint(&f, "Listening   ·   F13 to finish   ·   Esc to cancel")
                {
                    self.reset();
                    return;
                }
                self.dictating = true;
                let (tx, rx) = mpsc::channel();
                self.mic_stop = Some(tx);
                let out = self.out.clone();
                thread::spawn(move || record(s, f, rx, out));
            }
            ResultMsg::Status(s, f, text) if current(s, f.hwnd) => {
                self.ui.hint(&f, &text);
            }
            ResultMsg::MicDone(s, f, result) if current(s, f.hwnd) => {
                self.reset();
                match result {
                    Ok(words) if !words.is_empty() => {
                        let text = voice::prepare_text(&f.before, &words, &f.after);
                        let _ = self.request.send(Request::Insert(
                            s,
                            f,
                            0,
                            text,
                            false,
                            Instant::now(),
                        ));
                    }
                    other => {
                        self.ui.hint(
                            &f,
                            &other.err().unwrap_or_else(|| "No speech detected".into()),
                        );
                        self.expire(2500);
                    }
                }
            }
            _ => {}
        }
    }
    fn pump(&mut self, rx: Receiver<ResultMsg>) {
        let mut msg = MSG::default();
        while unsafe { GetMessageW(&mut msg, null_mut(), 0, 0) } > 0 {
            if msg.hwnd.is_null() {
                match msg.message {
                    input::KEY..=input::CLEAR => self.key(msg.message, msg.wParam, msg.lParam),
                    UPDATE => {
                        while let Ok(v) = rx.try_recv() {
                            self.update(v)
                        }
                    }
                    WM_TIMER if msg.wParam == self.timer => {
                        input::cancel();
                        self.reset();
                    }
                    WM_TIMER if msg.wParam == self.retry => {
                        self.tray();
                    }
                    ui::MENU => {
                        if msg.wParam == 0 {
                            input::cancel();
                            self.reset();
                            input::enable(false, false);
                            match self.ui.menu(
                                self.enabled,
                                self.ai,
                                self.mic,
                                self.has_ai,
                                self.has_voice,
                            ) {
                                1 => self.enabled = !self.enabled,
                                2 if self.has_ai => self.ai = !self.ai,
                                3 => break,
                                4 if self.has_voice => self.mic = !self.mic,
                                5 => self.ui.about(),
                                _ => {}
                            }
                            if !self.enabled || !self.ai {
                                let _ = self.request.send(Request::Release);
                            }
                        }
                        self.tray();
                    }
                    _ => {}
                }
            } else {
                unsafe {
                    DispatchMessageW(&msg);
                }
            }
        }
        input::enable(false, false);
        input::cancel();
        self.reset();
    }
}
fn run() -> bool {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let lock = CreateMutexW(
            null(),
            0,
            w!("Local\\Cotabby.SingleInstance.{6f3b1d44-2c1b-4d0f-8c3d-2a1f1f7b1b2a}"),
        );
        if lock.is_null() || GetLastError() == ERROR_ALREADY_EXISTS {
            return false;
        }
    }
    let Some(mut ui) = ui::Surface::new() else {
        return false;
    };
    let (send, rx) = mpsc::channel();
    let (tx, updates) = mpsc::channel();
    let out = Results {
        tx,
        thread: unsafe { GetCurrentThreadId() },
    };
    let reply = out.clone();
    let (ready, r) = mpsc::channel();
    thread::spawn(move || worker(rx, reply, ready));
    if r.recv_timeout(Duration::from_secs(8)) != Ok(true) {
        return false;
    }
    let has_voice = voice::installed();
    let has_ai = cotabby_native::model::available();
    for attempt in 0..30 {
        if ui.set_tray("Starting Cotabby…") {
            break;
        }
        if attempt == 29 {
            return false;
        }
        thread::sleep(Duration::from_millis(500));
    }
    let Some(hooks) = input::Hooks::new() else {
        return false;
    };
    let mut app = Controller {
        ui,
        hooks,
        request: send,
        out,
        offer: None,
        mic_stop: None,
        dictating: false,
        enabled: true,
        ai: has_ai,
        mic: false,
        has_ai,
        has_voice,
        timer: 0,
        retry: 0,
    };
    if !app.tray() {
        return false;
    }
    unsafe {
        let ready = CreateEventW(null(), 1, 1, w!("Local\\Cotabby.Native.Ready"));
        if ready.is_null() {
            return false;
        }
    }
    app.pump(updates);
    true
}
fn main() {
    // Offline distribution checks run before creating the single-instance
    // mutex. They never read a live field, add hooks or open the microphone.
    if let Some(arg) = std::env::args_os().nth(1) {
        let ok = match arg.to_str() {
            Some("--self-test") => self_test(),
            Some("--check-qwen") => {
                cotabby_native::model::Model::load().is_some_and(|mut model| {
                    model.predict("A glass of")
                        && model.score(" water").is_some_and(|(v, _, _)| v.is_finite())
                })
            }
            Some("--check-voice") => voice::verify(),
            _ => false,
        };
        std::process::exit(if ok { 0 } else { 2 });
    }
    if !run() {
        unsafe {
            MessageBoxW(
                null_mut(),
                w!(
                    "Cotabby Rust could not start. Check whether another copy of Cotabby is running and close it before trying again."
                ),
                w!("Cotabby Rust"),
                MB_OK | MB_ICONWARNING,
            );
        }
        std::process::exit(1)
    }
}
fn self_test() -> bool {
    cotabby_native::words::suggest("infor", "", None)
        .is_some_and(|o| o.insertion(0) == Some((0, "mation")))
        && cotabby_native::shortcuts::suggest("/2+2", "").is_some_and(|(_, v)| v[0] == "4")
        && cotabby_native::shortcuts::suggest(":wave", "").is_some_and(|(_, v)| v[0].contains('👋'))
        && thread::spawn(|| Reader::new().is_some())
            .join()
            .unwrap_or(false)
}
