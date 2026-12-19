use cotabby_native::{engine::Engine, focus::Field};
use serde_json::json;
use std::{
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
fn main() {
    let ai = std::env::args().any(|a| a == "--qwen");
    let (tx, rx) = mpsc::channel::<(Instant, Field, u8)>();
    let (out, answers) = mpsc::sync_channel(1);
    let (ready, loaded) = mpsc::channel();
    let start = Instant::now();
    let worker = thread::spawn(move || {
        let engine = Engine::default();
        if ai {
            assert!(engine.warm(), "Could not load installed model")
        }
        ready.send(()).unwrap();
        for (start, f, ch) in rx {
            let result = engine.predict(start, ch, ai, || true, || Some(f.clone()));
            out.send(result.map(|(_, o)| o.words).unwrap_or_default())
                .unwrap();
        }
    });
    loaded.recv().unwrap();
    let ready = start.elapsed().as_secs_f64() * 1000.;
    let holdout = std::env::args().any(|a| a == "--holdout");
    let folder = if holdout { "bench/holdout" } else { "bench" };
    let prompts = std::fs::read_to_string(format!("{folder}/prompts.txt")).unwrap();
    let targets = std::fs::read_to_string(format!("{folder}/targets.txt")).unwrap();
    let p = prompts.lines();
    let t = targets.lines();
    let prompts: Vec<_> = p.zip(t).collect();
    assert_eq!(prompts.len(), 40);
    let mut rows = Vec::new();
    let mut top1 = 0;
    let mut top3 = 0;
    let mut times = Vec::new();
    for pass in 0..=3 {
        for (i, &(b, target)) in
            prompts
                .iter()
                .enumerate()
                .take(if pass == 0 { 5 } else { prompts.len() })
        {
            let f = Field {
                hwnd: 1,
                identity: vec![1000 + pass * 40 + i as i32],
                before: b.into(),
                after: String::new(),
                x: 100,
                y: 100,
                height: 18,
            };
            thread::sleep(Duration::from_millis(100));
            let start = Instant::now();
            tx.send((start, f, b.as_bytes().last().unwrap().to_ascii_uppercase()))
                .unwrap();
            let words = answers.recv().unwrap();
            let ms = start.elapsed().as_secs_f64() * 1000.;
            if pass > 0 {
                if !words.is_empty() {
                    times.push(ms)
                }
                if words.first().is_some_and(|w| w == target) {
                    top1 += 1
                }
                if words.iter().any(|w| w == target) {
                    top3 += 1
                }
            }
            if pass == 1 && words.first().is_none_or(|w| w != target) {
                println!("expected {target}, got {words:?} in {ms:.2}ms")
            }
            rows.push(json!({"Pass":pass,"Id":i,"Prompt":b,"Target":target,"Choices":words,"LatencyMs":ms}));
        }
    }
    use windows_sys::Win32::System::{ProcessStatus::*, Threading::GetCurrentProcess};
    let mut counters = PROCESS_MEMORY_COUNTERS_EX::default();
    let size = size_of_val(&counters) as u32;
    unsafe {
        assert_ne!(
            GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut counters).cast(), size),
            0
        );
    }
    drop(tx);
    worker.join().unwrap();
    times.sort_by(f64::total_cmp);
    let n = times.len();
    let summary = json!({"ai":ai,"readyMs":ready,"measured":120,"shown":n,"top1":top1,"top3":top3,
        "workingSetBytes":counters.WorkingSetSize,"peakWorkingSetBytes":counters.PeakWorkingSetSize,"privateBytes":counters.PrivateUsage,
        "p50Ms":(times[(n-1)/2]+times[n/2])/2.,"p95Ms":times[(n*95).div_ceil(100)-1]});
    println!("{summary}");
    let path = if ai {
        "bench/native.json"
    } else {
        "bench/dictionary.json"
    };
    let file = if holdout {
        path.replace("bench/", "bench/holdout/")
    } else {
        path.into()
    };
    std::fs::write(
        file,
        serde_json::to_vec_pretty(&json!({"summary":summary,"rows":rows})).unwrap(),
    )
    .unwrap();
}
