use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=assets/Cotabby.ico");
    println!("cargo:rerun-if-changed=assets/app.rc");
    embed_resource::compile("assets/app.rc", embed_resource::NONE)
        .manifest_required()
        .unwrap();
    build_emoji();
    let source = "assets/frequency_dictionary_en_82_765.txt";
    println!("cargo:rerun-if-changed={source}");
    let dictionary = fs::read_to_string(source).unwrap();
    let mut words: Vec<_> = dictionary
        .lines()
        .filter_map(|line| {
            let (word, count) = line.split_once(' ')?;
            let count: u64 = count.trim().parse().ok()?;
            (count > 0 && word.len() <= 48 && word.bytes().all(|c| c.is_ascii_lowercase()))
                .then_some((word, count))
        })
        .collect();
    // The shipped word list favors British spellings. Add matching forms
    // for US English, retaining both when ranking.
    let mut variants = Vec::new();
    for (word, frequency) in &words {
        for (uk, us) in [
            ("colour", "color"),
            ("behaviour", "behavior"),
            ("favour", "favor"),
            ("honour", "honor"),
            ("neighbour", "neighbor"),
            ("flavour", "flavor"),
            ("labour", "labor"),
            ("armour", "armor"),
            ("organis", "organiz"),
            ("optimis", "optimiz"),
            ("customis", "customiz"),
            ("realise", "realize"),
            ("recognis", "recogniz"),
            ("travell", "travel"),
            ("licence", "license"),
            ("analyse", "analyze"),
            ("centre", "center"),
            ("defence", "defense"),
        ] {
            if let Some(rest) = word.strip_prefix(uk)
                && !(uk == "organis" && rest.starts_with('m'))
                && !(uk == "optimis" && (rest.starts_with('m') || rest.starts_with('t')))
                && (uk != "travell" || rest.starts_with(['e', 'i']))
            {
                variants.push((format!("{us}{rest}"), frequency.saturating_add(1)));
            }
        }
    }
    words.extend(variants.iter().map(|(w, n)| (w.as_str(), *n)));
    words.sort_unstable_by(|a, b| a.0.cmp(b.0).then(b.1.cmp(&a.1)));
    words.dedup_by_key(|item| item.0);
    assert!(words.len() > 60_000);
    // Sorted offset + frequency table followed by a contiguous UTF-8 pool.
    let mut data = Vec::new();
    let mut pool = Vec::new();
    data.extend((words.len() as u32).to_le_bytes());
    for (word, count) in words {
        data.extend((pool.len() as u32).to_le_bytes());
        data.extend((count as f32).ln().to_le_bytes());
        pool.extend_from_slice(word.as_bytes());
    }
    data.extend((pool.len() as u32).to_le_bytes());
    data.extend(pool);
    fs::write(
        PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("words.bin"),
        data,
    )
    .unwrap();
}

// Keep the original catalog, popularity and intent aliases as the single source.
// Embed just the searchable fields in rank order. No JSON parsing while typing.
fn build_emoji() {
    let read = |file: &str| {
        let path = format!("assets/{file}");
        println!("cargo:rerun-if-changed={path}");
        fs::read_to_string(path).unwrap()
    };
    let entries: Vec<serde_json::Value> = serde_json::from_str(&read("emoji.json")).unwrap();
    let prior = read("popularity.txt");
    let popularity: Vec<_> = prior.lines().collect();
    let intents = read("synonyms.tsv");
    let mut synonyms = std::collections::HashMap::<_, Vec<_>>::new();
    for line in intents.lines() {
        let mut strings = line.split('\t');
        let intent = strings.next().unwrap();
        for alias in strings {
            synonyms.entry(alias).or_default().push(intent);
        }
    }
    assert!(entries.len() > 1500 && popularity.len() > 200 && synonyms.len() > 100);
    let mut rows = Vec::new();
    for item in &entries {
        let tokens = |name: &str| {
            item[name]
                .as_array()
                .unwrap()
                .iter()
                .map(|t| t.as_str().unwrap())
                .collect::<Vec<_>>()
        };
        let aliases = tokens("aliases");
        let rank = popularity
            .iter()
            .position(|a| *a == aliases[0])
            .unwrap_or(usize::MAX);
        let intent = aliases
            .iter()
            .filter_map(|a| synonyms.get(a))
            .flatten()
            .copied()
            .collect::<Vec<_>>()
            .join(" ");
        let glyph = item["glyph"].as_str().unwrap();
        let name = item["name"]
            .as_str()
            .unwrap()
            .to_lowercase()
            .replace(' ', "_");
        let words = tokens("keywords").join(" ");
        let row = format!("{glyph}\t{}\t{intent}\t{name} {words}\n", aliases.join(" "));
        assert!(!glyph.is_empty() && !glyph.chars().any(char::is_control));
        assert!(row.lines().count() == 1 && row.matches('\t').count() == 3);
        rows.push((rank, row));
    }
    rows.sort_by_key(|x| x.0);
    let data: String = rows.into_iter().map(|(_, row)| row).collect();
    fs::write(
        PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("emoji.tsv"),
        data,
    )
    .unwrap();
}
