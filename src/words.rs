use crate::model::Model;

const INDEX: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/words.bin"));
pub const QUIET_MS: u64 = 14;

#[derive(Clone, Debug)]
pub struct Offer {
    pub prefix: String,
    pub words: Vec<String>,
    pub replace: bool,
}
impl Offer {
    pub fn insertion(&self, index: usize) -> Option<(usize, &str)> {
        let word = self.words.get(index)?;
        if self.replace {
            if !self.prefix.is_ascii() || self.prefix.is_empty() || self.prefix.len() > 100 {
                return None;
            }
            Some((self.prefix.len(), word))
        } else {
            Some((0, word.strip_prefix(&self.prefix)?))
        }
    }
}

fn at(i: usize) -> u32 {
    u32::from_le_bytes(INDEX[i..i + 4].try_into().unwrap())
}
fn entry(i: usize) -> (&'static str, f32) {
    let start = 8 + 8 * at(0) as usize;
    let a = 4 + 8 * i;
    (
        std::str::from_utf8(&INDEX[start + at(a) as usize..start + at(a + 8) as usize]).unwrap(),
        f32::from_bits(at(a + 4)),
    )
}
fn candidates(key: &str) -> Vec<(&'static str, f32)> {
    let mut low = 0;
    let mut high = at(0) as usize;
    while low < high {
        let mid = (high + low) / 2;
        if entry(mid).0 < key {
            low = mid + 1
        } else {
            high = mid
        }
    }
    let mut hits = Vec::with_capacity(24);
    for i in low..at(0) as usize {
        let item = entry(i);
        if !item.0.starts_with(key) {
            break;
        }
        hits.push(item);
    }
    for w in [
        "can't",
        "don't",
        "won't",
        "doesn't",
        "didn't",
        "hasn't",
        "couldn't",
        "wouldn't",
        "shouldn't",
        "aren't",
        "wasn't",
        "isn't",
        "haven't",
        "weren't",
        "they're",
        "they've",
        "we're",
        "we'll",
        "you'll",
        "you're",
        "you've",
        "that's",
        "there's",
        "it's",
        "what's",
        "let's",
    ] {
        if w.starts_with(key) && w != key {
            hits.push((w, 14.0))
        }
    }
    hits.sort_unstable_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(b.0)));
    hits.truncate(96);
    hits
}

fn connector(c: char) -> bool {
    matches!(c, '-' | '\'' | '’')
}
fn valid(s: &str) -> bool {
    let mut prev = false;
    for c in s.chars() {
        if c.is_alphabetic() {
            prev = true
        } else if prev && connector(c) {
            prev = false
        } else {
            return false;
        }
    }
    prev
}

fn prefix_of<'a>(before: &'a str, after: &str) -> Option<&'a str> {
    let p = before
        .rsplit(|c: char| c.is_whitespace() || matches!(c, '—' | '…'))
        .next()?
        .trim_start_matches(['(', '"', '\'', '“', '‘', '«', '‹']);
    if p.len() > 48 || p.chars().count() < 3 || !valid(p.strip_suffix(connector).unwrap_or(p)) {
        return None;
    }
    let mut tail = after.chars();
    if let Some(c) = tail.next()
        && !c.is_whitespace()
        && (!",.;:!?)]}”»…—".contains(c)
            || (".:".contains(c) && tail.next().is_some_and(|d| d.is_alphanumeric() || d == '/')))
    {
        return None;
    }
    Some(p)
}

pub fn has_context(before: &str, after: &str) -> bool {
    prefix_of(before, after).is_some_and(|p| !before[..before.len() - p.len()].trim().is_empty())
}
pub fn suggest(before: &str, after: &str, model: Option<&mut Model>) -> Option<Offer> {
    let prefix = prefix_of(before, after)?;
    let head = &before[..before.len() - prefix.len()];
    let key = prefix.to_ascii_lowercase().replace('’', "'");
    let upper = prefix.chars().all(|c| c.is_uppercase());
    let complete = |word: &str| {
        let tail = &word[key.len()..];
        let mut full = prefix.to_owned();
        if upper {
            full.push_str(&tail.to_uppercase())
        } else {
            full.push_str(tail)
        }
        full
    };
    // Prefer the spelling already in the field. No persistent vocabulary.
    let mut refs = Vec::new();
    for part in head
        .split_whitespace()
        .rev()
        .chain(after.split_whitespace())
    {
        let w = part.trim_matches(|c: char| !c.is_alphabetic());
        if w.len() <= key.len() || w.len() > 48 || !valid(w) {
            continue;
        }
        let w = w.replace('’', "'");
        if !w.to_ascii_lowercase().starts_with(&key) || w.len() <= key.len() {
            continue;
        }
        let value = complete(&w);
        if !refs.contains(&value) {
            refs.push(value);
        }
        if refs.len() == 3 {
            break;
        }
    }
    let mut hits = candidates(&key);
    let mut exact = None;
    hits.retain(|&(w, f)| {
        if w == key {
            exact = Some(f);
            false
        } else {
            true
        }
    });
    let mut ranked: Vec<(String, f32)> = hits.into_iter().map(|(w, f)| (complete(w), f)).collect();
    let mut stop = exact.is_some_and(|e| ranked.first().is_none_or(|r| e > r.1 + 0.7));
    let context = head.strip_suffix(' ').unwrap_or(head);
    if !ranked.is_empty()
        && !context.trim().is_empty()
        && (ranked.len() > 1 || exact.is_some())
        && let Some(m) = model
        && m.predict(context)
    {
        // Scores share a normalization constant. For words represented by
        // multiple tokens, frequency breaks ties between identical starts.
        let score = |w: &str, f: f32| {
            let text = if context.len() < head.len() {
                format!(" {w}")
            } else {
                w.to_owned()
            };
            let (logit, n, _) = m.score(&text)?;
            Some(logit - 1.25 * (n - 1) as f32 + 0.18 * f)
        };
        for (w, f) in &mut ranked {
            *f = score(w, *f).unwrap_or(f32::NEG_INFINITY)
        }
        ranked.sort_by(|a, b| b.1.total_cmp(&a.1));
        if let Some(e) = exact.and_then(|f| score(prefix, f)) {
            stop = e > ranked[0].1 + 0.25
        }
    }
    if stop && refs.is_empty() {
        return None;
    }
    for (w, _) in ranked {
        if refs.len() == 3 {
            break;
        }
        if !refs.iter().any(|r| r.eq_ignore_ascii_case(&w)) {
            refs.push(w)
        }
    }
    (!refs.is_empty()).then(|| Offer {
        prefix: prefix.into(),
        words: refs,
        replace: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn guard() {
        for (b, a) in [
            ("inside", "rs"),
            ("can", "'t"),
            ("https://a.infor", ""),
            ("call(infor", ""),
            ("foo_bar", ""),
            ("It is time ", ""),
            ("123sche", ""),
            ("infor", ".exe"),
            ("hel", "lo"),
        ] {
            assert!(suggest(b, a, None).is_none(), "{b} / {a}")
        }
    }
    #[test]
    fn only_suffix() {
        for (b, a, s) in [
            ("I will go tomor", "", "row"),
            ("We agreed—schedu", ".", "le"),
            ("Look at INFOR", "", "MATION"),
            ("A follow-up. A follow-", "", "up"),
            ("Ask O’Malley. O’M", "", "alley"),
            ("We shouldn't wait. We shouldn'", "", "t"),
        ] {
            let o = suggest(b, a, None).unwrap();
            assert_eq!(o.insertion(0), Some((0, s)), "{b}");
            assert_eq!(o.insertion(3), None);
        }
    }
    #[test]
    fn order() {
        assert!((1..at(0) as usize).all(|i| entry(i - 1).0 < entry(i).0));
        let o = suggest("Please send infor", "", None).unwrap();
        assert_eq!(o.words.len(), 3);
        assert!(
            o.words
                .iter()
                .all(|w| w.starts_with("infor") && w.len() > 5)
        );
    }
}
