//! Model loading and inference cannot stall UIA or the input hook.
use crate::{
    focus::Field,
    model::Model,
    words::{self, Offer},
};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, RecvTimeoutError, SyncSender},
    },
    thread,
    time::{Duration, Instant},
};

enum Job {
    Release,
    Rank(String, String, SyncSender<Option<Offer>>),
    Warm(SyncSender<bool>),
}
pub struct Engine {
    tx: SyncSender<Job>,
    ready: Arc<AtomicBool>,
}
impl Default for Engine {
    fn default() -> Self {
        let (tx, rx) = mpsc::sync_channel(1);
        let ready = Arc::new(AtomicBool::new(false));
        let state = ready.clone();
        thread::spawn(move || {
            let mut model = None;
            let mut last_failure = None::<Instant>;
            loop {
                let job = match rx.recv_timeout(Duration::from_secs(90)) {
                    Ok(j) => j,
                    Err(RecvTimeoutError::Timeout) => Job::Release,
                    Err(RecvTimeoutError::Disconnected) => return,
                };
                if matches!(job, Job::Release) {
                    state.store(false, Ordering::Release);
                    model = None;
                    continue;
                }
                if model.is_none() && last_failure.is_none_or(|t| t.elapsed().as_secs() > 90) {
                    model = Model::load().and_then(|mut m| {
                        // Exercise short and long GPU batches using only synthetic text.
                        // Dictionary offers remain available during shader compilation.
                        for n in [1, 8, 24, 96] {
                            if !m.predict(&" ready".repeat(n)) {
                                return None;
                            }
                        }
                        Some(m)
                    });
                    state.store(model.is_some(), Ordering::Release);
                    if model.is_none() {
                        last_failure = Some(Instant::now())
                    }
                }
                match job {
                    Job::Release => unreachable!(),
                    Job::Warm(reply) => {
                        let _ = reply.send(model.is_some());
                    }
                    Job::Rank(b, a, reply) => {
                        let _ = reply.send(words::suggest(&b, &a, model.as_mut()));
                    }
                }
            }
        });
        Self { tx, ready }
    }
}
impl Engine {
    pub fn release(&self) {
        let _ = self.tx.try_send(Job::Release);
    }
    pub fn warm(&self) -> bool {
        let (tx, rx) = mpsc::sync_channel(1);
        self.tx.send(Job::Warm(tx)).is_ok()
            && rx.recv_timeout(Duration::from_secs(45)).unwrap_or(false)
    }

    // Send a single immutable view. Ignore a late answer: do not change an
    // already published choice while its shortcut is available.
    fn suggest(&self, f: &Field, ai: bool, current: &impl Fn() -> bool) -> Option<Offer> {
        let (b, a) = (&f.before, &f.after);
        if let Some((prefix, words)) = crate::shortcuts::suggest(b, a)
            && prefix.len() <= 100
            && !words.is_empty()
        {
            return Some(Offer {
                prefix,
                words,
                replace: true,
            });
        }
        if ai && words::has_context(b, a) {
            if !self.ready.load(Ordering::Acquire) {
                let _ = self.tx.try_send(Job::Warm(mpsc::sync_channel(1).0));
                return words::suggest(b, a, None);
            }
            let (tx, rx) = mpsc::sync_channel(1);
            if self
                .tx
                .try_send(Job::Rank(b.clone(), a.clone(), tx))
                .is_ok()
            {
                let start = Instant::now();
                while start.elapsed() < Duration::from_millis(125) {
                    match rx.recv_timeout(Duration::from_millis(8)) {
                        Ok(result) => return result,
                        Err(RecvTimeoutError::Disconnected) => break,
                        Err(RecvTimeoutError::Timeout) if !current() => return None,
                        _ => {}
                    }
                }
            }
        }
        words::suggest(b, a, None)
    }

    pub fn predict(
        &self,
        start: Instant,
        expected: u8,
        ai: bool,
        current: impl Fn() -> bool,
        read: impl Fn() -> Option<Field>,
    ) -> Option<(Field, Offer)> {
        let quiet = Duration::from_millis(words::QUIET_MS);
        thread::sleep(quiet.saturating_sub(start.elapsed()));
        if !current() {
            return None;
        }
        let mut field = read()?;
        if expected != 0 {
            for _ in 0..3 {
                if field
                    .before
                    .as_bytes()
                    .last()
                    .is_some_and(|c| c.to_ascii_uppercase() == expected)
                {
                    break;
                }
                if !current() {
                    return None;
                }
                thread::sleep(Duration::from_millis(9));
                field = read()?;
            }
            if !field
                .before
                .as_bytes()
                .last()?
                .eq_ignore_ascii_case(&expected)
            {
                return None;
            }
        }
        if !current() {
            return None;
        }
        let offer = self.suggest(&field, ai, &current)?;
        if !current() || start.elapsed() > Duration::from_millis(350) || field != read()? {
            return None;
        }
        Some((field, offer))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    fn field() -> Field {
        Field {
            hwnd: 1,
            identity: vec![12, 3],
            before: "infor".into(),
            after: String::new(),
            x: 90,
            y: 100,
            height: 18,
        }
    }
    #[test]
    fn stale_or_moved() {
        let e = Engine::default();
        assert!(
            e.predict(
                Instant::now(),
                b'R',
                false,
                || false,
                || panic!("stale read")
            )
            .is_none()
        );
        for which in 0..4 {
            let called = Cell::new(false);
            let offer = e.predict(
                Instant::now(),
                b'R',
                false,
                || true,
                || {
                    let mut f = field();
                    if called.replace(true) {
                        match which {
                            0 => f.identity[1] += 1,
                            1 => f.before.push('x'),
                            2 => f.x += 10,
                            _ => return None,
                        }
                    }
                    Some(f)
                },
            );
            assert!(offer.is_none());
        }
    }
    #[test]
    fn snapshot_publication() {
        let e = Engine::default();
        let stale = Cell::new(true);
        let (_, o) = e
            .predict(
                Instant::now(),
                b'R',
                false,
                || true,
                || {
                    let mut f = field();
                    if stale.replace(false) {
                        f.before.pop();
                    }
                    Some(f)
                },
            )
            .unwrap();
        assert_eq!(o.insertion(0), Some((0, "mation")));
        let (_, o) = e
            .predict(
                Instant::now(),
                0,
                false,
                || true,
                || {
                    Some(Field {
                        before: "/2+2".into(),
                        ..field()
                    })
                },
            )
            .unwrap();
        assert_eq!(o.insertion(0), Some((4, "4")));
    }
}
