//! Optional local ranking with the llama.cpp 3f7c29d / LLamaSharp 0.27 Windows x64 ABI.
//! Verify the entire pack before calling native code. The backend stays loaded.
//! Dropping Model releases the weights, the context and the model mapping.
use sha2::{Digest, Sha256};
use std::{
    ffi::{CString, c_void},
    fs::{self, File},
    os::windows::{
        ffi::OsStrExt,
        fs::{MetadataExt, OpenOptionsExt},
    },
    path::{Path, PathBuf},
    ptr::null_mut,
    sync::OnceLock,
};
use windows_sys::Win32::System::LibraryLoader::*;

type Handle = *mut c_void;
#[repr(C)]
struct ModelParams {
    devices: Handle,
    overrides: Handle,
    layers: i32,
    split: i32,
    gpu: i32,
    fractions: Handle,
    progress: Handle,
    data: Handle,
    kv: Handle,
    flags: [u8; 8],
}
#[repr(C)]
struct ContextParams {
    size: u32,
    batch: u32,
    micro: u32,
    sequences: u32,
    threads: i32,
    batch_threads: i32,
    tuning: [u32; 12],
    eval: Handle,
    eval_data: Handle,
    kv: [i32; 2],
    abort: Handle,
    abort_data: Handle,
    flags: [u8; 6],
    samplers: Handle,
    count: usize,
}
#[repr(C)]
struct Batch {
    count: i32,
    tokens: *mut i32,
    embeddings: Handle,
    pos: Handle,
    n_seq: Handle,
    seq: Handle,
    logits: Handle,
}
const _: () = {
    assert!(size_of::<ModelParams>() == 72);
    assert!(size_of::<ContextParams>() == 136);
    assert!(size_of::<Batch>() == 56);
};

macro_rules! bindings {
    ($($name:ident: fn($($arg:ty),*) $(-> $ret:ty)?),+ $(,)?) => {
        struct Api { $($name: unsafe extern "C" fn($($arg),*) $(-> $ret)?),+ }
        impl Api {
            fn resolve(module: Handle) -> Option<Self> {
                unsafe {
                    Some(Self { $($name: std::mem::transmute::<unsafe extern "system" fn() -> isize,
                        unsafe extern "C" fn($($arg),*) $(-> $ret)?>(
                        GetProcAddress(module, concat!(stringify!($name), "\0").as_ptr())?
                    )),+ })
                }
            }
        }
    }
}
type LogFn = unsafe extern "C" fn(i32, *const i8, Handle);
unsafe extern "C" fn silent(_: i32, _: *const i8, _: Handle) {}
bindings! {
    llama_log_set:fn(LogFn,Handle),
    llama_backend_init:fn(),
    llama_model_default_params:fn()->ModelParams,
    llama_context_default_params:fn()->ContextParams,
    llama_model_load_from_file:fn(*const i8,ModelParams)->Handle,
    llama_model_get_vocab:fn(Handle)->Handle,
    llama_vocab_n_tokens:fn(Handle)->i32,
    llama_init_from_model:fn(Handle,ContextParams)->Handle,
    llama_model_free:fn(Handle), llama_free:fn(Handle),
    llama_get_memory:fn(Handle)->Handle,
    llama_memory_clear:fn(Handle,bool),
    llama_tokenize:fn(Handle,*const u8,i32,*mut i32,i32,bool,bool)->i32,
    llama_decode:fn(Handle,Batch)->i32,
    llama_get_logits_ith:fn(Handle,i32)->*const f32,
}

// These pins also fix the layout of the structs passed by value across the ABI.
// Keep the DLLs in dependency order, with the entry point library last.
type Asset = (&'static str, u64, &'static str);
const DLLS: [Asset; 5] = [
    (
        "ggml-base.dll",
        615936,
        "7E838BA129672C59AD728F56FC5685CADEFDA56AD50A8FCBCCBB9C851ED90B4A",
    ),
    (
        "ggml-cpu.dll",
        979456,
        "9BBD41BBDA9904F72194EDCCFFE91068F56E5B6D49D874A556DB08B320E222C7",
    ),
    (
        "ggml-vulkan.dll",
        61978112,
        "515171EFA8556572795EA37F78193EF56D3DD5079D3D221979BE89C107938038",
    ),
    (
        "ggml.dll",
        67584,
        "7465A5E0B304255A62FB2E5D01C106CC39FC0F4362BFD99FF99ACB1278CACCCC",
    ),
    (
        "llama.dll",
        2055680,
        "E9F3127597085CE9D9A0E49E4BD1F62EFE35624C76F0964E802DC7C60B5156BB",
    ),
];
const WEIGHTS: Asset = (
    "Qwen3.5-2B-Base.i1-Q4_K_M.gguf",
    1274397056,
    "E3DAA3F6E5ED8DE264FC6E4128713AE1EB0C2649AD69B83F97BFC6A6DDCA3DA8",
);
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
const FILE_SHARE_READ: u32 = 1;

#[cfg(target_arch = "x86_64")]
fn cpu_supported() -> bool {
    is_x86_feature_detected!("avx2")
        && is_x86_feature_detected!("fma")
        && is_x86_feature_detected!("f16c")
        && is_x86_feature_detected!("avx512f")
        && is_x86_feature_detected!("avx512bw")
        && is_x86_feature_detected!("avx512dq")
        && is_x86_feature_detected!("avx512vl")
}

#[cfg(not(target_arch = "x86_64"))]
fn cpu_supported() -> bool {
    false
}

fn pack_dir() -> Option<PathBuf> {
    if !cpu_supported() {
        return None;
    }
    let base = std::env::current_exe().ok()?.parent()?.join("qwen");
    let dir = fs::symlink_metadata(&base).ok()?;
    if !dir.is_dir() || dir.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return None;
    }
    for (name, size, _) in DLLS.into_iter().chain([WEIGHTS]) {
        let meta = fs::symlink_metadata(base.join(name)).ok()?;
        if !meta.is_file()
            || meta.len() != size
            || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
        {
            return None;
        }
    }
    Some(base)
}

/// Cheap tray check. Hashes and native initialization run on the model worker only.
pub fn available() -> bool {
    pack_dir().is_some()
}

struct Backend {
    api: Api,
    weights_path: CString,
    // Deny writes and deletion for this process lifetime. This allows idle
    // unloading and reloading without reading and hashing another 1.3 GB.
    _files: Vec<File>,
}

fn verify(base: &Path) -> Option<Vec<File>> {
    let mut files = Vec::with_capacity(DLLS.len() + 1);
    for (name, size, hash) in DLLS.into_iter().chain([WEIGHTS]) {
        let mut input = File::options()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(base.join(name))
            .ok()?;
        let mut digest = Sha256::new();
        if std::io::copy(&mut input, &mut digest).ok()? != size
            || format!("{:X}", digest.finalize()) != hash
        {
            return None;
        }
        files.push(input);
    }
    Some(files)
}

fn init() -> Option<Backend> {
    let base = pack_dir()?;
    let weights_path = CString::new(base.join(WEIGHTS.0).to_str()?).ok()?;
    let files = verify(&base)?;
    let mut module = null_mut();
    for (name, _, _) in DLLS {
        let wide: Vec<u16> = base
            .join(name)
            .as_os_str()
            .encode_wide()
            .chain([0])
            .collect();
        // The pinned dependencies are already loaded by absolute path.
        // Resolve runtime and driver imports only from the Windows system directory.
        module = unsafe { LoadLibraryExW(wide.as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
        if module.is_null() {
            return None;
        }
    }
    let api = Api::resolve(module)?;
    unsafe {
        (api.llama_log_set)(silent, null_mut());
        (api.llama_backend_init)();
    }
    Some(Backend {
        api,
        weights_path,
        _files: files,
    })
}

pub struct Model {
    api: &'static Api,
    model: Handle,
    vocab: Handle,
    ctx: Handle,
    size: usize,
    last: Vec<i32>,
    cached: std::time::Instant,
}
impl Drop for Model {
    fn drop(&mut self) {
        unsafe {
            if !self.ctx.is_null() {
                (self.api.llama_free)(self.ctx)
            }
            (self.api.llama_model_free)(self.model);
        }
    }
}
impl Model {
    pub fn load() -> Option<Self> {
        static BACKEND: OnceLock<Option<Backend>> = OnceLock::new();
        let backend = BACKEND.get_or_init(init).as_ref()?;
        let api = &backend.api;
        unsafe {
            let mut mp = (api.llama_model_default_params)();
            mp.layers = 999;
            let model = (api.llama_model_load_from_file)(backend.weights_path.as_ptr(), mp);
            if model.is_null() {
                return None;
            }
            let mut this = Self {
                api,
                model,
                ctx: null_mut(),
                vocab: (api.llama_model_get_vocab)(model),
                size: 0,
                last: Vec::new(),
                cached: std::time::Instant::now(),
            };
            if this.vocab.is_null() {
                return None;
            }
            this.size = (api.llama_vocab_n_tokens)(this.vocab) as usize;
            if !(10_000..=500_000).contains(&this.size) {
                return None;
            }
            let mut cp = (api.llama_context_default_params)();
            cp.size = 256;
            cp.batch = 128;
            cp.micro = 128;
            cp.threads = 4;
            cp.batch_threads = 6;
            this.ctx = (api.llama_init_from_model)(model, cp);
            if this.ctx.is_null() {
                return None;
            }
            Some(this)
        }
    }

    fn tokenize(&self, s: &str, buf: &mut [i32]) -> Option<usize> {
        let n = unsafe {
            (self.api.llama_tokenize)(
                self.vocab,
                s.as_ptr(),
                s.len().try_into().ok()?,
                buf.as_mut_ptr(),
                buf.len() as i32,
                false,
                false,
            )
        };
        (n > 0 && n as usize <= buf.len()).then_some(n as usize)
    }

    // One forward pass ranks all word candidates. Typing another letter in
    // the same word can reuse the distribution, with no further GPU work.
    pub fn predict(&mut self, context: &str) -> bool {
        let mut buf = [0; 512];
        let context = &context[context.ceil_char_boundary(context.len().saturating_sub(384))..];
        let Some(n) = self.tokenize(context, &mut buf) else {
            return false;
        };
        let tokens = &mut buf[n.saturating_sub(96)..n];
        if self.cached.elapsed().as_secs() < 4 && self.last == tokens {
            return true;
        }
        self.last.clear();
        let batch = Batch {
            count: tokens.len() as i32,
            tokens: tokens.as_mut_ptr(),
            embeddings: null_mut(),
            pos: null_mut(),
            n_seq: null_mut(),
            seq: null_mut(),
            logits: null_mut(),
        };
        unsafe {
            let mem = (self.api.llama_get_memory)(self.ctx);
            if mem.is_null() {
                return false;
            }
            (self.api.llama_memory_clear)(mem, true);
            if (self.api.llama_decode)(self.ctx, batch) != 0 {
                return false;
            }
        }
        self.last.extend_from_slice(tokens);
        self.cached = std::time::Instant::now();
        true
    }

    pub fn score(&self, word: &str) -> Option<(f32, usize, i32)> {
        if self.last.is_empty() {
            return None;
        }
        let mut buf = [0; 64];
        let n = self.tokenize(word, &mut buf)?;
        let first = buf[0] as usize;
        if first >= self.size {
            return None;
        }
        let scores = unsafe { (self.api.llama_get_logits_ith)(self.ctx, -1) };
        if scores.is_null() {
            return None;
        }
        Some((unsafe { *scores.add(first) }, n, buf[0]))
    }
}
