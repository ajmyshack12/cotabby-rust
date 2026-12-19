//! Local, explicit replacements for ASCII /macros and :emoji names. The caller
//! must recheck the original field and literal at commit, and insert the cached
//! choice, especially for dice, UUIDs and wall-clock values.
use windows::Win32::System::Com::CoCreateGuid;
use windows_sys::Win32::{
    Foundation::{FILETIME, SYSTEMTIME},
    Security::Cryptography::{BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom},
    System::{
        SystemInformation::GetLocalTime,
        Time::{FileTimeToSystemTime, SystemTimeToFileTime},
    },
};

pub fn suggest(before: &str, after: &str) -> Option<(String, Vec<String>)> {
    if !after.is_empty() && !after.starts_with(char::is_whitespace) {
        return None;
    }
    // Only a leading trigger or a trigger immediately after whitespace counts.
    // The inner slash in /12/4 is division. Do not match paths, URLs or times.
    let start = before
        .as_bytes()
        .iter()
        .enumerate()
        .rev()
        .take(257)
        .find(|&(i, b)| {
            matches!(b, b':' | b'/') && (i == 0 || before[..i].ends_with(char::is_whitespace))
        })?
        .0;
    let literal = &before[start..];
    if !literal.is_ascii()
        || literal.bytes().any(|b| b.is_ascii_control())
        || literal.ends_with(' ')
    {
        return None;
    }
    let query = literal[1..].to_ascii_lowercase();
    let choices = if literal.starts_with(':') {
        let name = query.strip_suffix(':').unwrap_or(&query);
        if (name.is_empty() && !query.is_empty())
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_+-".contains(&b))
        {
            return None;
        }
        emoji(name)
    } else {
        if query.is_empty() || query.starts_with(' ') {
            return None;
        }
        let mut now = SYSTEMTIME::default();
        unsafe { GetLocalTime(&mut now) };
        vec![
            date(&query, now)
                .or_else(|| generate(&query))
                .or_else(|| convert(&query))
                .or_else(|| arithmetic(&query))?,
        ]
    };
    (!choices.is_empty()).then(|| (literal.to_owned(), choices))
}

// Sorted by the bundled popularity prior. An exact alias comes before an
// intent synonym, alias prefix, keyword/name prefix and substring matches.
fn emoji(query: &str) -> Vec<String> {
    const CATALOG: &str = include_str!(concat!(env!("OUT_DIR"), "/emoji.tsv"));
    let mut best = [(u8::MAX, usize::MAX, ""); 3];
    for line in CATALOG.lines() {
        let mut row = line.split('\t');
        let glyph = row.next().unwrap();
        let aliases = row.next().unwrap();
        let intents = row.next().unwrap();
        let keywords = row.next().unwrap();
        let mut score = (u8::MAX, usize::MAX);
        if query.is_empty() {
            score = (0, 0);
        } else {
            for a in aliases.split_ascii_whitespace() {
                if a == query {
                    score = (0, 0);
                    break;
                }
                if a.starts_with(query) {
                    score = score.min((1, a.len()));
                } else if a.contains(query) {
                    score = score.min((3, a.len()));
                }
            }
            for s in intents.split_ascii_whitespace() {
                if s == query {
                    score = score.min((1, 0));
                } else if query.len() >= 2 && s.starts_with(query) {
                    score = score.min((2, 0));
                }
            }
            if score.0 >= 2 {
                for k in keywords.split_ascii_whitespace() {
                    if k.starts_with(query) {
                        score = score.min((2, k.len()));
                    } else if k.contains(query) {
                        score = score.min((4, k.len()));
                    }
                }
            }
        }
        if let Some(i) = best.iter().position(|&(tier, len, _)| score < (tier, len)) {
            best[i..].rotate_right(1);
            best[i] = (score.0, score.1, glyph);
            if query.is_empty() && i == 2 {
                break;
            }
        }
    }
    // Fill only unused slots with approximate matches. Keep typo work off
    // the ordinary prefix path and cap both the query and edit count.
    if best[2].2.is_empty() && (3..=48).contains(&query.len()) {
        for line in CATALOG.lines() {
            let mut row = line.split('\t');
            let glyph = row.next().unwrap();
            if best.iter().any(|x| x.2 == glyph) {
                continue;
            }
            let aliases = row.next().unwrap().split_ascii_whitespace();
            let name = row.nth(1).unwrap().split_ascii_whitespace().take(1);
            for word in aliases.chain(name) {
                if !word.is_ascii() || !fuzzy(query.as_bytes(), word.as_bytes()) {
                    continue;
                }
                let score = (5, word.len());
                if let Some(i) = best.iter().position(|&(tier, len, _)| score < (tier, len)) {
                    best[i..].rotate_right(1);
                    best[i] = (5, word.len(), glyph);
                    break;
                }
            }
        }
    }
    best.into_iter()
        .filter(|x| !x.2.is_empty())
        .map(|x| x.2.to_owned())
        .collect()
}

fn fuzzy(q: &[u8], word: &[u8]) -> bool {
    // Skip the common prefix before trying a deletion, insertion, change or
    // adjacent swap. With at most two edits the search has at most 16 leaves.
    fn edits(mut a: &[u8], mut b: &[u8], left: usize) -> bool {
        if a.len().abs_diff(b.len()) > left {
            return false;
        }
        while !a.is_empty() && a.first() == b.first() {
            a = &a[1..];
            b = &b[1..];
        }
        if a.is_empty() || b.is_empty() {
            return true;
        }
        left > 0
            && (edits(&a[1..], b, left - 1)
                || edits(a, &b[1..], left - 1)
                || edits(&a[1..], &b[1..], left - 1)
                || (a.get(1) == b.first()
                    && b.get(1) == a.first()
                    && edits(&a[2..], &b[2..], left - 1)))
    }
    if edits(q, word, if q.len() <= 4 { 1 } else { 2 }) {
        return true;
    }
    let mut letters = word.iter();
    word.len() <= q.len() + 4 && q.iter().all(|c| letters.any(|x| x == c))
}

// Numeric grammar only. Exponents associate to the right, signs bind tightly
// and a bare number never opens the replacement UI.
struct Parser<'a> {
    rest: &'a str,
    used: bool,
}
impl Parser<'_> {
    fn take(&mut self, c: char) -> bool {
        self.rest = self.rest.trim_start_matches(' ');
        if let Some(rest) = self.rest.strip_prefix(c) {
            self.rest = rest;
            true
        } else {
            false
        }
    }
    fn expr(&mut self, min: u8, depth: u8) -> Option<f64> {
        if depth > 64 {
            return None;
        }
        let negative = self.take('-');
        if !negative {
            self.take('+');
        }
        let mut value = if self.take('(') {
            let n = self.expr(0, depth + 1)?;
            if !self.take(')') {
                return None;
            }
            n
        } else {
            self.rest = self.rest.trim_start_matches(' ');
            let end = self
                .rest
                .bytes()
                .take_while(|c| c.is_ascii_digit() || *c == b'.')
                .count();
            let (number, rest) = self.rest.split_at(end);
            self.rest = rest;
            number.parse::<f64>().ok()?
        };
        if negative {
            value = -value;
        }
        while self.take('%') {
            self.used = true;
            value /= 100.0;
        }
        while let Some(&op) = self.rest.as_bytes().first() {
            let precedence = match op {
                b'+' | b'-' => 1,
                b'*' | b'x' | b'/' => 2,
                b'^' => 3,
                _ => break,
            };
            if precedence < min {
                break;
            }
            self.used = true;
            self.rest = &self.rest[1..];
            let rhs = self.expr(precedence + u8::from(op != b'^'), depth + 1)?;
            value = match op {
                b'+' => value + rhs,
                b'-' => value - rhs,
                b'*' | b'x' => value * rhs,
                b'/' if rhs != 0.0 => value / rhs,
                b'^' => value.powf(rhs),
                _ => return None,
            };
            if !value.is_finite() {
                return None;
            }
        }
        Some(value)
    }
}

fn arithmetic(q: &str) -> Option<String> {
    let mut parser = Parser {
        rest: q.strip_suffix('=').unwrap_or(q),
        used: false,
    };
    let n = parser.expr(0, 0)?;
    if !parser.used || !parser.rest.is_empty() {
        return None;
    }
    number(n, 10, 1e15)
}

fn number(n: f64, digits: usize, whole_limit: f64) -> Option<String> {
    if !n.is_finite() {
        return None;
    }
    if n.fract() == 0.0 && n.abs() < whole_limit {
        return Some((n as i64).to_string());
    }
    let sci = format!("{:.*e}", digits - 1, n);
    let (mantissa, exp) = sci.split_once('e')?;
    let exp = exp.parse::<i32>().ok()?;
    let trim = |s: &str| s.trim_end_matches('0').trim_end_matches('.').to_owned();
    if exp < -4 || exp >= digits as i32 {
        return Some(format!("{}e{exp:+03}", trim(mantissa)));
    }
    let places = (digits as i32 - 1 - exp) as usize;
    let text = format!("{n:.places$}");
    Some(if places > 0 { trim(&text) } else { text })
}

// Unit family, scale and offset in meters, kilograms, kelvin or liters.
fn unit(name: &str) -> Option<(char, f64, f64)> {
    const LB: f64 = 0.45359237;
    const GAL: f64 = 3.785411784;
    Some(match name {
        "mm" | "millimeter" | "millimeters" | "millimetre" | "millimetres" => ('m', 0.001, 0.),
        "cm" | "centimeter" | "centimeters" | "centimetre" | "centimetres" => ('m', 0.01, 0.),
        "m" | "meter" | "meters" | "metre" | "metres" => ('m', 1., 0.),
        "km" | "kilometer" | "kilometers" | "kilometre" | "kilometres" => ('m', 1000., 0.),
        "in" | "inch" | "inches" => ('m', 0.0254, 0.),
        "ft" | "foot" | "feet" => ('m', 0.3048, 0.),
        "yd" | "yard" | "yards" => ('m', 0.9144, 0.),
        "mi" | "mile" | "miles" => ('m', 1609.344, 0.),
        "mg" | "milligram" | "milligrams" => ('g', 1e-6, 0.),
        "g" | "gram" | "grams" => ('g', 0.001, 0.),
        "kg" | "kgs" | "kilo" | "kilos" | "kilogram" | "kilograms" => ('g', 1., 0.),
        "oz" | "ounce" | "ounces" => ('g', LB / 16., 0.),
        "lb" | "lbs" | "pound" | "pounds" => ('g', LB, 0.),
        "st" | "stone" | "stones" => ('g', LB * 14., 0.),
        "c" | "celsius" | "centigrade" => ('k', 1., 273.15),
        "f" | "fahrenheit" => ('k', 5. / 9., 459.67 * 5. / 9.),
        "k" | "kelvin" => ('k', 1., 0.),
        "ml" | "milliliter" | "milliliters" | "millilitre" | "millilitres" => ('l', 0.001, 0.),
        "l" | "liter" | "liters" | "litre" | "litres" => ('l', 1., 0.),
        "cup" | "cups" => ('l', GAL / 16., 0.),
        "tbsp" | "tablespoon" | "tablespoons" => ('l', GAL / 256., 0.),
        "tsp" | "teaspoon" | "teaspoons" => ('l', GAL / 768., 0.),
        "floz" => ('l', GAL / 128., 0.),
        "gal" | "gallon" | "gallons" => ('l', GAL, 0.),
        "pt" | "pint" | "pints" => ('l', GAL / 8., 0.),
        "qt" | "quart" | "quarts" => ('l', GAL / 4., 0.),
        _ => return None,
    })
}

// Cotabby's bundled approximate units per USD. These are never live quotes.
fn currency(name: &str) -> Option<(&'static str, f64)> {
    Some(match name {
        "usd" | "us" | "usa" | "dollar" | "dollars" | "buck" | "bucks" | "$" => ("$", 1.),
        "eur" | "euro" | "euros" => ("€", 0.92),
        "gbp" | "pound" | "pounds" | "quid" | "sterling" => ("£", 0.79),
        "jpy" | "yen" => ("¥", 151.),
        "cad" | "c$" => ("CA$", 1.36),
        "aud" | "a$" => ("A$", 1.51),
        "chf" | "franc" | "francs" => ("CHF ", 0.90),
        "cny" | "yuan" | "rmb" | "renminbi" => ("CN¥", 7.24),
        "inr" | "rupee" | "rupees" => ("₹", 83.4),
        "mxn" | "peso" | "pesos" => ("MX$", 17.1),
        "brl" | "real" | "reais" | "r$" => ("R$", 5.05),
        "zar" | "rand" => ("ZAR ", 18.6),
        "krw" | "won" => ("₩", 1360.),
        "sgd" | "s$" => ("SGD ", 1.35),
        "hkd" | "hk$" => ("HK$", 7.82),
        "nzd" | "nz$" => ("NZ$", 1.63),
        "sek" => ("SEK ", 10.5),
        "nok" => ("NOK ", 10.7),
        "dkk" => ("DKK ", 6.87),
        "pln" | "zloty" => ("PLN ", 3.95),
        "try" => ("TRY ", 32.1),
        "rub" | "ruble" | "rubles" | "rouble" => ("RUB ", 90.),
        "aed" | "dirham" | "dirhams" => ("AED ", 3.67),
        "sar" | "riyal" | "rial" => ("SAR ", 3.75),
        "thb" | "baht" => ("THB ", 36.5),
        "idr" | "rupiah" => ("IDR ", 15800.),
        "myr" | "ringgit" => ("MYR ", 4.70),
        "php" => ("₱", 56.5),
        "czk" => ("CZK ", 23.2),
        "huf" | "forint" => ("HUF ", 360.),
        "ils" | "shekel" | "shekels" => ("₪", 3.70),
        "twd" | "nt$" => ("NT$", 32.3),
        _ => return None,
    })
}

fn convert(q: &str) -> Option<String> {
    let (left, right) = q.split_once("->").or_else(|| q.split_once(" to "))?;
    let to = right.trim();
    let (num, from) = if let Some(n) = left.strip_prefix('$') {
        (n.trim(), "$")
    } else {
        let end = left
            .bytes()
            .take_while(|b| b.is_ascii_digit() || b"+-.".contains(b))
            .count();
        (&left[..end], left[end..].trim())
    };
    let value = num.parse::<f64>().ok()?;
    if let (Some((kind, a, b)), Some((target, c, d))) = (unit(from), unit(to)) {
        if kind != target {
            return None;
        }
        let mut converted = (value * a + b - d) / c;
        if kind == 'k' && converted.abs() < 1e-12 {
            converted = 0.;
        }
        return Some(format!("{} {to}", number(converted, 4, 1e12)?));
    }
    let (symbol, rate) = currency(to)?;
    let converted = value / currency(from)?.1 * rate;
    if !converted.is_finite() || converted.abs() > 1e13 {
        return None;
    }
    let decimals = if matches!(symbol, "¥" | "₩") { 0 } else { 2 };
    let mut amount = format!("{:.decimals$}", converted.abs());
    let mut i = amount.find('.').unwrap_or(amount.len());
    while i > 3 {
        i -= 3;
        amount.insert(i, ',');
    }
    let sign = if converted < 0. { "-" } else { "" };
    Some(format!("≈ {sign}{symbol}{amount}"))
}

fn generate(q: &str) -> Option<String> {
    let (low, high) = match q {
        "uuid" | "guid" => return Some(format!("{:?}", unsafe { CoCreateGuid().ok()? })),
        "dice" | "die" | "roll" => (1, 6),
        "coin" | "flip" | "coinflip" | "coin-flip" => {
            return Some(if roll(0, 1)? == 0 { "Heads" } else { "Tails" }.into());
        }
        "random" | "rand" | "rnd" => (0, 100),
        _ if q.starts_with('d') => (1, q[1..].parse().ok()?),
        _ => {
            let (name, args) = q.strip_suffix(')')?.split_once('(')?;
            if !matches!(name, "random" | "rand" | "rnd") {
                return None;
            }
            if let Some((a, b)) = args.split_once(',') {
                let a = a.trim().parse::<i32>().ok()?;
                let b = b.trim().parse::<i32>().ok()?;
                (a.min(b), a.max(b))
            } else {
                (1, args.parse().ok()?)
            }
        }
    };
    Some(roll(low, high)?.to_string())
}

fn roll(low: i32, high: i32) -> Option<i64> {
    if low > high {
        return None;
    }
    let span = (high as i64 - low as i64 + 1) as u64;
    // Rejection sampling keeps all results equally likely, even for d20.
    for _ in 0..4 {
        let mut data = [0u8; 8];
        if unsafe {
            BCryptGenRandom(
                std::ptr::null_mut(),
                data.as_mut_ptr(),
                8,
                BCRYPT_USE_SYSTEM_PREFERRED_RNG,
            )
        } != 0
        {
            return None;
        }
        let random = u64::from_le_bytes(data);
        if random >= span.wrapping_neg() % span {
            return Some(low as i64 + (random % span) as i64);
        }
    }
    None
}

// Treat local clock components as calendar data. Day offsets do not cross
// time zones or add elapsed hours across a daylight saving transition.
fn days(mut now: SYSTEMTIME, delta: i32) -> Option<SYSTEMTIME> {
    let mut file = FILETIME::default();
    if unsafe { SystemTimeToFileTime(&now, &mut file) } == 0 {
        return None;
    }
    let ticks = (file.dwHighDateTime as i64) << 32 | file.dwLowDateTime as i64;
    let shifted = ticks.checked_add((delta as i64).checked_mul(864_000_000_000)?)?;
    if shifted < 0 {
        return None;
    }
    file.dwHighDateTime = (shifted >> 32) as u32;
    file.dwLowDateTime = shifted as u32;
    if unsafe { FileTimeToSystemTime(&file, &mut now) } == 0 || now.wYear > 9999 {
        return None;
    }
    Some(now)
}

fn offset(mut now: SYSTEMTIME, key: &str) -> Option<SYSTEMTIME> {
    if key.starts_with(['+', '-']) {
        let end = key.find(|c: char| c.is_ascii_alphabetic())?;
        let n = key[..end].parse::<i32>().ok()?;
        let months = match &key[end..] {
            "d" | "day" | "days" => return days(now, n),
            "w" | "wk" | "wks" | "week" | "weeks" => return days(now, n.checked_mul(7)?),
            "mo" | "month" | "months" => n,
            "y" | "yr" | "yrs" | "year" | "years" => n.checked_mul(12)?,
            _ => return None,
        };
        let month = (now.wYear as i32 * 12 + now.wMonth as i32 - 1).checked_add(months)?;
        if !(1601 * 12..10000 * 12).contains(&month) {
            return None;
        }
        now.wYear = (month / 12) as u16;
        now.wMonth = (month % 12 + 1) as u16;
        // Clamp end-of-month dates (e.g. January 31 + one month).
        while days(now, 0).is_none() {
            now.wDay = now.wDay.checked_sub(1)?;
        }
        return Some(now);
    }
    let prefix = ["next", "this", "last"]
        .into_iter()
        .find(|p| key.starts_with(p))?;
    let weekday = match key[prefix.len()..].trim_start_matches(['-', '_', ' ']) {
        "sun" | "sunday" => 0,
        "mon" | "monday" => 1,
        "tue" | "tues" | "tuesday" => 2,
        "wed" | "weds" | "wednesday" => 3,
        "thu" | "thur" | "thurs" | "thursday" => 4,
        "fri" | "friday" => 5,
        "sat" | "saturday" => 6,
        _ => return None,
    };
    let diff = (weekday + 7 - now.wDayOfWeek as i32) % 7;
    days(
        now,
        match prefix {
            "last" => diff - 7,
            "next" if diff == 0 => 7,
            _ => diff,
        },
    )
}

fn date(q: &str, now: SYSTEMTIME) -> Option<String> {
    const MONTHS: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    let (key, style) = q
        .strip_suffix(')')
        .and_then(|s| s.split_once('('))
        .unwrap_or((q, ""));
    if !matches!(style, "" | "iso" | "short" | "long" | "24h") {
        return None;
    }
    let time = |h: u16, m: u16| {
        if style == "24h" {
            format!("{h:02}:{m:02}")
        } else {
            format!(
                "{}:{m:02} {}",
                (h + 11) % 12 + 1,
                if h < 12 { "AM" } else { "PM" }
            )
        }
    };
    let d = match key {
        "today" | "date" | "tdy" | "tod" | "tody" | "2day" | "datetime" | "dt" => now,
        "tomorrow" | "tmr" | "tmrw" | "tmw" | "tom" | "tomo" | "tomorow" | "2moro" | "2mrw" => {
            days(now, 1)?
        }
        "yesterday" | "yest" | "yday" | "ystdy" | "yesty" | "yesterdy" => days(now, -1)?,
        "now" | "time" | "rn" | "rightnow" | "atm" => return Some(time(now.wHour, now.wMinute)),
        "noon" | "midday" | "noontime" => return Some(time(12, 0)),
        "midnight" | "midnite" => return Some(time(0, 0)),
        _ => offset(now, key)?,
    };
    let (year, month, day) = (d.wYear, d.wMonth, d.wDay);
    let name = MONTHS.get(month.checked_sub(1)? as usize)?;
    let mut text = match style {
        "iso" => format!("{year:04}-{month:02}-{day:02}"),
        "short" => format!("{month}/{day}/{year}"),
        "long" => format!("{name} {day}, {year}"),
        _ => format!("{} {day}, {year}", &name[..3]),
    };
    if matches!(key, "datetime" | "dt") {
        text.push(' ');
        text.push_str(&time(now.wHour, now.wMinute));
    }
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn first(query: &str) -> String {
        let (trigger, choices) =
            suggest(query, "").unwrap_or_else(|| panic!("missing match for {query}"));
        assert_eq!(query, trigger);
        assert!((1..=3).contains(&choices.len()));
        choices[0].clone()
    }
    #[test]
    fn reject_partial_and_unsafe_replacements() {
        for q in [
            "hello:wave",
            "12:30",
            "abc/today",
            "https://example.org",
            "/1/0",
            "/1e2+3",
            "/5",
            "/d0",
            "/1kg->ft",
            "/random(,1)",
            "/10€->usd",
            "/today\n",
            ":wave!",
            ":wave::",
            "/2^1024",
            "/+9999999999days",
            "/(((2+2)",
        ] {
            assert!(suggest(q, "").is_none(), "{q}");
        }
        assert!(suggest("/today", "later").is_none());
        assert!(suggest(&format!("/{}2+2{}", "(".repeat(70), ")".repeat(70)), "").is_none());
        assert!(suggest(&format!(":{}", "a".repeat(257)), "").is_none());
        assert_eq!(suggest("🔥 /TODAY(iso)", " ").unwrap().0, "/TODAY(iso)");
    }
    #[test]
    fn emoji_catalog_aliases_and_intents() {
        assert!(fuzzy(b"recieve", b"receive"));
        assert!(fuzzy(b"thnk", b"thinking"));
        assert!(emoji("rockte").contains(&"🚀".to_owned()));
        for (q, text) in [
            (":", "😂"),
            (":wave", "👋"),
            (":+1:", "👍"),
            (":smile:", "😄"),
            (":LoL", "😂"),
            (":heart", "❤️"),
            (":rocket", "🚀"),
        ] {
            assert_eq!(first(q), text, "{q}");
        }
        assert_eq!(suggest("hi :hea", "").unwrap().1.len(), 3);
    }
    #[test]
    fn arithmetic_precedence_and_precision() {
        assert_eq!(first("/( 2 + 3 ) * 4"), "20");
        assert!(suggest("/2 3+1", "").is_none());
        for (q, text) in [
            ("/2^3^2=", "512"),
            ("/3x4+6", "18"),
            ("/12/4=", "3"),
            ("/(3+4)*5", "35"),
            ("/-2*-3", "6"),
            ("/200*15%", "30"),
            ("/0.1+0.2", "0.3"),
            ("/10/3", "3.333333333"),
        ] {
            assert_eq!(first(q), text, "{q}");
        }
    }
    #[test]
    fn conversions_are_offline_and_currency_is_marked() {
        for (q, text) in [
            ("/10km->mi", "6.214 mi"),
            ("/3cup->ml", "709.8 ml"),
            ("/1 pound to kg", "0.4536 kg"),
            ("/1mm->km", "1e-06 km"),
            ("/100f->c", "37.78 c"),
            ("/32f->c", "0 c"),
            ("/1 kilometer to meters", "1000 meters"),
            ("/100 dollars to yen", "≈ ¥15,100"),
            ("/$25 to CAD", "≈ CA$34.00"),
            ("/100usd->eur", "≈ €92.00"),
        ] {
            assert_eq!(first(q), text, "{q}");
        }
    }
    #[test]
    fn local_calendar_clamps_leap_days_and_weekday_offsets() {
        let now = SYSTEMTIME {
            wYear: 2024,
            wMonth: 1,
            wDay: 31,
            wDayOfWeek: 3,
            wHour: 13,
            wMinute: 5,
            ..Default::default()
        };
        for (q, text) in [
            ("today", "Jan 31, 2024"),
            ("+1mo(iso)", "2024-02-29"),
            ("+3d(short)", "2/3/2024"),
            ("next-wed", "Feb 7, 2024"),
            ("lastwed", "Jan 24, 2024"),
            ("this wed", "Jan 31, 2024"),
            ("time(24h)", "13:05"),
            ("dt", "Jan 31, 2024 1:05 PM"),
        ] {
            assert_eq!(date(q, now).unwrap(), text, "{q}");
        }
    }
    #[test]
    fn generator_ranges_and_guid() {
        assert_eq!(first("/uuid").len(), 36);
        assert!(matches!(first("/coin").as_str(), "Heads" | "Tails"));
        assert!((1..=20).contains(&first("/d20").parse::<i32>().unwrap()));
        assert_eq!(first("/random(-7,-7)"), "-7");
        assert!((-20..=-2).contains(&first("/rnd(-2,-20)").parse::<i32>().unwrap()));
    }
}
