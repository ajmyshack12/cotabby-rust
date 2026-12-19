//! F13 dictation. Nothing is open at rest. A take owns the microphone until
//! cancellation or finish. Only then can the local recognizer see its PCM.
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::{Read, Write},
    mem,
    os::windows::{
        fs::MetadataExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
        process::CommandExt,
    },
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    ptr, thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT},
    Media::Audio::*,
    System::{
        JobObjects::*,
        Threading::{CREATE_NO_WINDOW, WaitForSingleObject},
    },
};

pub const MAX_SECONDS: u64 = 120;
const HZ: u32 = 16_000;
const MAX_BYTES: usize = MAX_SECONDS as usize * HZ as usize * 2;
const MAX_TEXT: usize = 16_000;
const HEADER_BYTES: u32 = size_of::<WAVEHDR>() as u32;
// SHA-256 of the ordered, LF-terminated file list and hashes in Import-Voice.ps1.
const MANIFEST: &str = "BE2B99EF3619D554C1E8B1110A354A2D3DEB506A04A84C6665B169EBC618F5EF";
const SCRIPT: &str = include_str!("../voice/transcribe.mjs");
const MISSING: &str = "Check the optional local voice files.";
const MIC_ERROR: &str = "Microphone unavailable. Check Windows microphone access.";
const SPEECH_ERROR: &str = "Local speech recognition failed.";
const CANCELED: &str = "Dictation canceled or timed out.";

fn folder() -> Option<PathBuf> {
    Some(
        std::env::current_exe()
            .ok()?
            .parent()?
            .join("voice-runtime"),
    )
}

fn ordinary(path: &Path) -> Option<fs::Metadata> {
    const REPARSE_POINT: u32 = 0x400;
    let info = path.symlink_metadata().ok()?;
    (info.file_attributes() & REPARSE_POINT == 0).then_some(info)
}

/// Do not read hundreds of MB of model weights at startup. The complete tree
/// is checked before any child starts, including files that could shadow a
/// Node import. No machine-wide Node or voice install is used as a fallback.
fn check(base: &Path, full: bool) -> Option<()> {
    if !ordinary(base)?.is_dir() {
        return None;
    }
    let file = base.join("manifest.sha256");
    let script = base.join("transcribe.mjs");
    if ordinary(&file)?.len() > 32_768 || ordinary(&script)?.len() > 8192 {
        return None;
    }
    let manifest = fs::read_to_string(&file).ok()?;
    if format!("{:X}", Sha256::digest(manifest.as_bytes())) != MANIFEST
        || fs::read_to_string(&script).ok()? != SCRIPT.replace("\r\n", "\n")
    {
        return None;
    }
    let mut expected = BTreeMap::new();
    for row in manifest.lines() {
        let (hash, name) = row.split_once(' ')?;
        let path = base.join(name.replace('/', "\\"));
        if !ordinary(&path)?.is_file() {
            return None;
        }
        if full {
            expected.insert(path, hash);
        }
    }
    if !full {
        return Some(());
    }
    let mut directories = vec![base.to_owned()];
    while let Some(dir) = directories.pop() {
        for item in fs::read_dir(dir).ok()? {
            let path = item.ok()?.path();
            if path == file || path == script {
                continue;
            }
            let info = ordinary(&path)?;
            if info.is_dir() && expected.keys().any(|p| p.starts_with(&path)) {
                directories.push(path);
                continue;
            }
            let hash = expected.remove(&path)?;
            if !info.is_file() || info.len() > 100_000_000 {
                return None;
            }
            let mut digest = Sha256::new();
            std::io::copy(&mut fs::File::open(path).ok()?, &mut digest).ok()?;
            if format!("{:X}", digest.finalize()) != hash {
                return None;
            }
        }
    }
    expected.is_empty().then_some(())
}

/// The parent releases F13 for other apps when this returns false.
pub fn installed() -> bool {
    folder().and_then(|base| check(&base, false)).is_some()
}

/// Verify all pinned assets without touching the microphone or starting Node.
pub fn verify() -> bool {
    folder().and_then(|base| check(&base, true)).is_some()
}

/// A single bounded buffer avoids callbacks, polling and copies during capture.
/// The raw header and the Vec allocation stay put even when the recorder moves.
pub struct Recorder {
    device: HWAVEIN,
    header: *mut WAVEHDR,
    pcm: Vec<u8>,
    prepared: bool,
}

pub fn start() -> Result<Recorder, String> {
    if !installed() {
        return Err(MISSING.into());
    }
    let format = WAVEFORMATEX {
        wFormatTag: WAVE_FORMAT_PCM as u16,
        nChannels: 1,
        nSamplesPerSec: HZ,
        nAvgBytesPerSec: HZ * 2,
        nBlockAlign: 2,
        wBitsPerSample: 16,
        cbSize: 0,
    };
    let mut pcm = vec![0; MAX_BYTES];
    let mut device = ptr::null_mut();
    // SAFETY: Windows reads the format during open. No application callback runs.
    if unsafe { waveInOpen(&mut device, WAVE_MAPPER, &format, 0, 0, CALLBACK_NULL) } != 0 {
        return Err(MIC_ERROR.into());
    }
    let header = Box::into_raw(Box::new(WAVEHDR {
        lpData: pcm.as_mut_ptr(),
        dwBufferLength: MAX_BYTES as u32,
        ..Default::default()
    }));
    let mut recorder = Recorder {
        device,
        header,
        pcm,
        prepared: false,
    };
    // SAFETY: neither allocation is touched until reset returns the buffer.
    // Drop handles each partial-start error as well as a canceled take.
    unsafe {
        if waveInPrepareHeader(device, header, HEADER_BYTES) != 0 {
            return Err(MIC_ERROR.into());
        }
        recorder.prepared = true;
        if waveInAddBuffer(device, header, HEADER_BYTES) != 0 || waveInStart(device) != 0 {
            return Err(MIC_ERROR.into());
        }
    }
    Ok(recorder)
}

impl Recorder {
    fn release(&mut self) -> Result<usize, String> {
        let header = mem::replace(&mut self.header, ptr::null_mut());
        if header.is_null() {
            return Ok(0);
        }
        // SAFETY: each device and raw Box is released exactly once. Reset
        // returns even the partially filled buffer before we read its length.
        unsafe {
            let reset = waveInReset(self.device) == 0;
            let returned =
                !self.prepared || waveInUnprepareHeader(self.device, header, HEADER_BYTES) == 0;
            let closed = waveInClose(self.device) == 0;
            if !returned && !closed {
                // A broken driver may still own both allocations. Never free
                // memory that could still be written by a device.
                mem::forget(mem::take(&mut self.pcm));
                return Err(MIC_ERROR.into());
            }
            let header = Box::from_raw(header);
            let len = header.dwBytesRecorded as usize;
            if !reset || !returned || !closed || len > MAX_BYTES || !len.is_multiple_of(2) {
                return Err(MIC_ERROR.into());
            }
            Ok(len)
        }
    }

    pub fn finish(self) -> Result<String, String> {
        self.finish_while(|| true)
    }

    /// Run off the UI thread. A changed target can also stop an in-flight decode.
    pub fn finish_while(mut self, active: impl Fn() -> bool) -> Result<String, String> {
        let len = self.release()?;
        transcribe(&self.pcm[..len], active)
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        let _ = self.release();
        for b in &mut self.pcm {
            // Prevent the compiler from eliding the wipe before deallocation.
            unsafe { ptr::write_volatile(b, 0) };
        }
    }
}

/// Keep the worker tied to this process even on abrupt shutdown. It cannot
/// start recognition until the job is attached and stdin receives PCM.
fn child_job(child: &Child) -> Option<OwnedHandle> {
    // SAFETY: the job has one owner and lives until the child exits or is
    // canceled. Neither the job nor the process handle is inherited.
    unsafe {
        let handle = CreateJobObjectW(ptr::null(), ptr::null());
        if handle.is_null() {
            return None;
        }
        let job = OwnedHandle::from_raw_handle(handle);
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        (SetInformationJobObject(
            handle,
            JobObjectExtendedLimitInformation,
            ptr::from_ref(&limits).cast(),
            size_of_val(&limits) as u32,
        ) != 0
            && AssignProcessToJobObject(handle, child.as_raw_handle()) != 0)
            .then_some(job)
    }
}

fn transcribe(pcm: &[u8], active: impl Fn() -> bool) -> Result<String, String> {
    if !active() {
        return Err(CANCELED.into());
    }
    if pcm.len() > MAX_BYTES || !pcm.len().is_multiple_of(2) {
        return Err(MIC_ERROR.into());
    }
    if pcm.iter().all(|&b| b == 0) {
        return Ok(String::new());
    }
    let base = folder().ok_or(MISSING)?;
    check(&base, true).ok_or(MISSING)?;
    let mut child = Command::new(base.join("node.exe"))
        .arg(base.join("transcribe.mjs"))
        .current_dir(&base)
        .env_remove("NODE_OPTIONS")
        .env_remove("NODE_PATH")
        .env_remove("NODE_V8_COVERAGE")
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| SPEECH_ERROR)?;
    let Some(job) = child_job(&child) else {
        let _ = child.kill();
        let _ = child.wait();
        return Err(SPEECH_ERROR.into());
    };
    let mut input = child.stdin.take().ok_or(SPEECH_ERROR)?;
    let output = child.stdout.take().ok_or(SPEECH_ERROR)?;
    let started = Instant::now();
    thread::scope(|scope| {
        // The installed script reads to EOF before writing a single result.
        // The worker thread keeps cancellation responsive even on blocked I/O.
        let io = scope.spawn(move || -> std::io::Result<String> {
            input.write_all(pcm)?;
            drop(input);
            let mut text = String::new();
            output
                .take((MAX_TEXT * 4 + 1) as u64)
                .read_to_string(&mut text)?;
            Ok(text)
        });
        let result = loop {
            if !active() || started.elapsed() >= Duration::from_secs(180) {
                break Err(CANCELED);
            }
            // SAFETY: child owns the handle throughout the wait.
            match unsafe { WaitForSingleObject(child.as_raw_handle(), 25) } {
                WAIT_TIMEOUT => continue,
                WAIT_OBJECT_0 => break Ok(()),
                _ => break Err(SPEECH_ERROR),
            }
        };
        drop(job); // Also closes worker pipe ends on cancel before joining.
        let status = child.wait().map_err(|_| SPEECH_ERROR)?;
        result?;
        if !active() {
            return Err(CANCELED.into());
        }
        if !status.success() {
            return Err(SPEECH_ERROR.into());
        }
        let raw = io.join().ok().and_then(Result::ok).ok_or(SPEECH_ERROR)?;
        normalize(&raw)
    })
}

fn normalize(raw: &str) -> Result<String, String> {
    if raw.encode_utf16().count() > MAX_TEXT {
        return Err(SPEECH_ERROR.into());
    }
    // Never emit activating keys such as Enter or Tab.
    let words = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if words.chars().any(char::is_control) {
        return Err(SPEECH_ERROR.into());
    }
    Ok(words)
}

pub fn prepare_text(before: &str, words: &str, after: &str) -> String {
    let mut text = String::with_capacity(words.len() + 2);
    if before.ends_with(char::is_alphanumeric) && words.starts_with(char::is_alphanumeric) {
        text.push(' ');
    }
    text.push_str(words);
    if after.starts_with(char::is_alphanumeric) && words.ends_with(char::is_alphanumeric) {
        text.push(' ');
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn absent_and_unapproved_installations_are_optional() {
        let here = std::env::current_exe().unwrap();
        assert_eq!(
            folder().unwrap(),
            here.parent().unwrap().join("voice-runtime")
        );
        assert!(check(&here.join("missing"), false).is_none());
        assert!(check(here.parent().unwrap(), true).is_none());
    }

    #[test]
    fn never_send_controls_or_overlong_transcripts() {
        assert_eq!(normalize("\tHi\r\n  there! ").unwrap(), "Hi there!");
        assert!(normalize("bad\u{1b}text").is_err());
        assert!(normalize(&"🎧".repeat(MAX_TEXT / 2 + 1)).is_err());
    }

    #[test]
    fn insert_spaces_only_between_words() {
        assert_eq!(prepare_text("4", "more", "items"), " more ");
        assert_eq!(prepare_text("Hello", ", world!", "Next"), ", world!");
        assert_eq!(prepare_text("x", "", "z"), "");
    }

    #[test]
    fn reject_bad_pcm_and_skip_silence_or_canceled_work() {
        assert!(transcribe(&[1], || true).is_err());
        assert!(transcribe(&vec![1; MAX_BYTES + 2], || true).is_err());
        assert_eq!(transcribe(&[0; 64], || true).unwrap(), "");
        assert_eq!(transcribe(&[1, 2], || false).unwrap_err(), CANCELED);
    }

    #[test]
    #[ignore = "starts and cancels the installed offline worker, no microphone"]
    fn cancel_during_transfer() {
        let remaining = std::cell::Cell::new(2u32);
        let active = || {
            let n = remaining.get();
            remaining.set(n.saturating_sub(1));
            n > 0
        };
        let elapsed = Instant::now();
        assert_eq!(
            transcribe(&vec![1; MAX_BYTES], active).unwrap_err(),
            CANCELED
        );
        assert!(elapsed.elapsed() < Duration::from_secs(10));
    }

    #[test]
    #[ignore = "uses installed offline voice files and Windows speech synthesis, no microphone"]
    fn synthetic_speech() {
        let root = PathBuf::from(std::env::var_os("SystemRoot").unwrap());
        let result = Command::new(root.join(r"System32\WindowsPowerShell\v1.0\powershell.exe"))
            .args([
                "-NoLogo",
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                r#"
                $ErrorActionPreference = 'Stop'
                Add-Type -AssemblyName System.Speech
                $format = [System.Speech.AudioFormat.SpeechAudioFormatInfo]::new(16000,
                    [System.Speech.AudioFormat.AudioBitsPerSample]::Sixteen,
                    [System.Speech.AudioFormat.AudioChannel]::Mono)
                $pcm = [System.IO.MemoryStream]::new()
                $s = [System.Speech.Synthesis.SpeechSynthesizer]::new()
                $s.SetOutputToAudioStream($pcm, $format)
                $s.Speak('The blue bicycle is parked beside the garden.')
                $s.SetOutputToNull()
                $pcm.WriteTo([Console]::OpenStandardOutput())
                $s.Dispose()
                $pcm.Dispose()
            "#,
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .unwrap();
        assert!(result.status.success() && !result.stdout.is_empty());
        let words = transcribe(&result.stdout, || true).unwrap().to_lowercase();
        assert!(words.contains("blue bicycle") && words.contains("garden"));
    }
}
