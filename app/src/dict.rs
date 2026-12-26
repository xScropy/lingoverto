//! Offline dictionary lookup over `dict.db`.
use norm::key;
use rusqlite::{params, Connection, OpenFlags};
use serde::Serialize;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;

type Res<T> = rusqlite::Result<T>;

#[derive(Serialize, Default, Debug)]
pub struct Lookup {
    /// One section per dictionary word; an inflected form can lead to several.
    pub sections: Vec<Section>,
    pub suggestions: Vec<String>,
}

#[derive(Serialize, Default, Debug)]
pub struct Section {
    pub word: String,
    pub head: String,
    pub ipa: String,
    pub roman: String,
    pub audio: String,
    pub groups: Vec<Group>,
    pub defs: Vec<Def>,
}

#[derive(Serialize, Debug)]
pub struct Group {
    pub pos: String,
    pub items: Vec<Item>,
}

#[derive(Serialize, Debug, Clone)]
pub struct Item {
    pub text: String,
    pub roman: String,
    pub sense: String,
    pub sources: Vec<&'static str>,
    #[serde(skip)]
    pos: String,
    score: f32,
}

#[derive(Serialize, Debug)]
pub struct Def {
    pub pos: String,
    pub gloss: String,
    pub example: String,
    pub example_tr: String,
}

pub struct Dict(Mutex<Connection>);

/// Name and trust weight of each source id written by `dictbuild`.
fn source(id: i64) -> (&'static str, f32) {
    match id {
        1 => ("Wiktionary", 4.0),
        2 => ("Wiktionary (reverse)", 1.5),
        3 => ("WikDict", 3.0),
        4 => ("FreeDict", 1.0),
        _ => ("Wiktionary (via English)", 2.0),
    }
}

impl Dict {
    pub fn open(path: &Path) -> Res<Self> {
        let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        db.query_row("SELECT count(*) FROM (SELECT 1 FROM tr LIMIT 1)", [], |_| Ok(()))?;
        Ok(Self(Mutex::new(db)))
    }

    pub fn knows(&self, lang: &str, word: &str) -> bool {
        let k = key(word);
        self.0
            .lock()
            .unwrap()
            .prepare_cached(
                "SELECT EXISTS(SELECT 1 FROM entries WHERE lang=?1 AND key=?2 AND pos<>'name') OR EXISTS(SELECT 1 FROM forms WHERE lang=?1 AND key=?2)",
            )
            .and_then(|mut q| q.query_row(params![lang, k], |r| r.get(0)))
            .unwrap_or(false)
    }

    pub fn lookup(&self, text: &str, from: &str, to: &str) -> Res<Lookup> {
        let db = self.0.lock().unwrap();
        let text = text.trim().trim_matches(|c: char| !c.is_alphanumeric() && !norm::is_arabic(c));
        let k = key(text);
        let mut out = Lookup::default();
        if k.is_empty() || k.chars().count() > 80 {
            return Ok(out);
        }
        for variant in variants(&k, from) {
            let mut keys = vec![variant.clone()];
            let mut q = db.prepare_cached("SELECT lemma FROM forms WHERE lang=? AND key=? LIMIT 12")?;
            for lemma in q.query_map(params![from, variant], |r| r.get::<_, String>(0))? {
                let l = key(&lemma?);
                if !keys.contains(&l) {
                    keys.push(l);
                }
            }
            let exact = keys[0].clone();
            for k in keys {
                if let Some(s) = section(&db, &k, text, from, to)? {
                    out.sections.push(s);
                }
            }
            if !out.sections.is_empty() {
                // The word itself stays first; other base forms follow by how much is known about them.
                let skip = usize::from(key(&out.sections[0].word) == exact);
                out.sections[skip..].sort_by_key(|s| std::cmp::Reverse(s.groups.iter().map(|g| g.items.len()).sum::<usize>()));
                out.sections.truncate(4);
                break;
            }
        }
        if out.sections.is_empty() {
            out.suggestions = suggest(&db, &k, from)?;
        }
        Ok(out)
    }
}

/// Spellings to try in order, for words written joined to a prefix or article.
fn variants(k: &str, lang: &str) -> Vec<String> {
    let mut v = vec![k.to_string()];
    let mut add = |s: &str| {
        if s.chars().count() >= 2 && !v.iter().any(|x| x == s) {
            v.push(s.to_string());
        }
    };
    match lang {
        "ar" => {
            const PREFIXES: &[&str] =
                &["وال", "فال", "بال", "كال", "ولل", "ال", "لل", "وب", "ول", "وس", "فس", "و", "ف", "ب", "ل", "ك", "س"];
            const SUFFIXES: &[&str] = &["هما", "كما", "هم", "هن", "كم", "كن", "نا", "ها", "ني", "ه", "ك", "ي"];
            let mut stems: Vec<&str> = vec![k];
            stems.extend(PREFIXES.iter().filter_map(|p| k.strip_prefix(p)).filter(|s| s.chars().count() >= 2));
            for s in &stems {
                add(s);
            }
            for s in &stems {
                for x in SUFFIXES.iter().filter_map(|x| s.strip_suffix(x)).filter(|s| s.chars().count() >= 3) {
                    add(x);
                    // مدرستها → مدرسه: the feminine ending is written ت before a suffix.
                    if let Some(b) = x.strip_suffix('ت') {
                        add(&format!("{b}ه"));
                    }
                }
            }
        }
        "fr" => {
            if let Some((_, rest)) = k.split_once('\'') {
                add(rest);
            }
            for a in ["le ", "la ", "les ", "un ", "une ", "des ", "se "] {
                k.strip_prefix(a).map(&mut add);
            }
        }
        _ => {
            for a in ["to ", "the ", "a ", "an "] {
                k.strip_prefix(a).map(&mut add);
            }
            k.strip_suffix("'s").map(&mut add);
        }
    }
    v
}

fn section(db: &Connection, k: &str, typed: &str, from: &str, to: &str) -> Res<Option<Section>> {
    let mut s = Section::default();
    let mut items: Vec<Item> = Vec::new();
    let mut seen: HashMap<String, usize> = HashMap::new();
    let mut merge = |text: String, roman: String, sense: String, pos: String, name: &'static str, score: f32| {
        let i = *seen.entry(key(&text)).or_insert_with(|| {
            items.push(Item { text: text.clone(), roman: String::new(), sense: String::new(), sources: vec![], pos: String::new(), score: 0.0 });
            items.len() - 1
        });
        let it = &mut items[i];
        if it.roman.is_empty() && !roman.is_empty() {
            it.text = text; // the entry with a transliteration also carries vowel marks
            it.roman = roman;
        }
        if it.sense.is_empty() {
            it.sense = sense;
        }
        if it.pos.is_empty() {
            it.pos = pos;
        }
        if !it.sources.contains(&name) {
            it.sources.push(name);
        }
        it.score += score;
    };

    // Several spellings can share a key (résumé / resume); prefer the one typed.
    let mut q = db.prepare_cached(
        "SELECT word, head, pos, ipa, roman, audio, defs FROM entries WHERE lang=? AND key=? ORDER BY word<>?, id LIMIT 12",
    )?;
    let mut rows = q.query(params![from, k, typed])?;
    while let Some(r) = rows.next()? {
        let (word, head, pos, defs): (String, String, String, String) = (r.get(0)?, r.get(1)?, r.get(2)?, r.get(6)?);
        let fill = |slot: &mut String, v: String| {
            if slot.is_empty() {
                *slot = v;
            }
        };
        fill(&mut s.word, word);
        fill(&mut s.head, head);
        fill(&mut s.ipa, r.get(3)?);
        fill(&mut s.roman, r.get(4)?);
        fill(&mut s.audio, r.get(5)?);
        let mut glosses = 0; // earlier meanings of the same entry matter more
        for line in defs.lines() {
            let mut p = line.splitn(3, '\t').map(str::to_string);
            let mut next = || p.next().unwrap_or_default();
            let d = Def { pos: pos.clone(), gloss: next(), example: next(), example_tr: next() };
            // Wiktionary explains Arabic and French words in English, so its
            // definitions are themselves English translations.
            if to == "en" && from != "en" {
                for w in norm::gloss_words(&d.gloss) {
                    merge(w, String::new(), String::new(), pos.clone(), "Wiktionary", 3.0 / (1.0 + 0.1 * glosses as f32));
                    glosses += 1;
                }
            }
            if s.defs.len() < 24 {
                s.defs.push(d);
            }
        }
    }
    drop(rows);

    let mut q = db.prepare_cached(
        "SELECT word, pos, sense, text, roman, src FROM tr WHERE lang=? AND key=? AND dst=? ORDER BY word<>?, rowid LIMIT 200",
    )?;
    let mut rows = q.query(params![from, k, to, typed])?;
    let mut rank: HashMap<i64, f32> = HashMap::new();
    while let Some(r) = rows.next()? {
        if s.word.is_empty() {
            s.word = r.get(0)?;
            s.head = s.word.clone();
        }
        let id: i64 = r.get(5)?;
        let (name, weight) = source(id);
        // Order carries meaning only in lists written for this headword. Rows
        // collected backwards from English entries come in alphabetical order.
        let ordered = !(from != "en" && matches!(id, 1 | 5)) && id != 2;
        let n = rank.entry(id).or_default();
        merge(r.get(3)?, r.get(4)?, r.get(2)?, r.get(1)?, name, if ordered { weight / (1.0 + 0.1 * *n) } else { weight });
        *n += 1.0;
    }
    drop(rows);
    if s.word.is_empty() {
        return Ok(None);
    }

    // Many English words lead back to one Arabic or French word; common ones first.
    if to == "en" {
        let mut q = db.prepare_cached("SELECT n FROM popularity WHERE key=?")?;
        for it in &mut items {
            let n: i64 = q.query_row([key(&it.text)], |r| r.get(0)).unwrap_or(0);
            it.score *= 0.3 + (1.0 + n as f32).ln() / 4.0;
        }
    }
    items.sort_by(|a, b| b.score.total_cmp(&a.score));
    items.truncate(30);
    for it in items {
        match s.groups.iter_mut().find(|g| g.pos == it.pos) {
            Some(g) => g.items.push(it),
            None => s.groups.push(Group { pos: it.pos.clone(), items: vec![it] }),
        }
    }
    Ok(Some(s))
}

/// Close spellings for a word that was not found.
fn suggest(db: &Connection, k: &str, lang: &str) -> Res<Vec<String>> {
    let chars: Vec<char> = k.chars().collect();
    if chars.len() < 3 || k.contains(' ') {
        return Ok(vec![]);
    }
    let stem: String = chars[..2].iter().collect();
    let mut q = db.prepare_cached(
        "SELECT word, key FROM entries WHERE lang=? AND key>=? AND key<? AND length(key) BETWEEN ? AND ? GROUP BY key",
    )?;
    let max = if chars.len() < 6 { 1 } else { 2 };
    let rows = q.query_map(params![lang, stem, format!("{stem}\u{10FFFF}"), (chars.len() - max) as i64, (chars.len() + max) as i64], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    })?;
    let mut found = Vec::new();
    for r in rows {
        let (word, other) = r?;
        let d = distance(&chars, &other.chars().collect::<Vec<_>>());
        if d <= max {
            found.push((d, word));
        }
    }
    found.sort();
    Ok(found.into_iter().take(6).map(|(_, w)| w).collect())
}

/// Edit distance where swapping two neighbouring letters counts as one mistake.
fn distance(a: &[char], b: &[char]) -> usize {
    let mut d = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for (i, row) in d.iter_mut().enumerate() {
        row[0] = i;
    }
    for j in 0..=b.len() {
        d[0][j] = j;
    }
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            d[i][j] = (d[i - 1][j] + 1).min(d[i][j - 1] + 1).min(d[i - 1][j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                d[i][j] = d[i][j].min(d[i - 2][j - 2] + 1);
            }
        }
    }
    d[a.len()][b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_joined_prefixes() {
        assert!(variants(&key("والكتاب"), "ar").contains(&"كتاب".to_string()));
        assert!(variants(&key("مدرستها"), "ar").contains(&key("مدرسة")));
        assert!(variants("l'ecole", "fr").contains(&"ecole".to_string()));
        assert!(variants("to write", "en").contains(&"write".to_string()));
    }

    #[test]
    fn measures_typos() {
        let d = |a: &str, b: &str| distance(&a.chars().collect::<Vec<_>>(), &b.chars().collect::<Vec<_>>());
        assert_eq!(d("recieve", "receive"), 1);
        assert_eq!(d("house", "house"), 0);
        assert_eq!(d("kitten", "sitting"), 3);
    }

    /// Runs against the real database when it has been built.
    #[test]
    fn finds_common_words() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../data/dict.db");
        if !path.exists() {
            eprintln!("SKIPPED: {} is not built", path.display());
            return;
        }
        let d = Dict::open(&path).unwrap();
        let cases = include_str!("../tests/words.tsv");
        let mut missing = Vec::new();
        for line in cases.lines().filter(|l| !l.is_empty() && !l.starts_with('#')) {
            let f: Vec<&str> = line.split('\t').collect();
            let (from, to, word) = (f[0], f[1], f[2]);
            let r = d.lookup(word, from, to).unwrap();
            // "Visible at a glance": among the first ten answers of any section.
            let top: Vec<String> = r
                .sections
                .iter()
                .flat_map(|s| {
                    let mut all: Vec<&Item> = s.groups.iter().flat_map(|g| &g.items).collect();
                    all.sort_by(|a, b| b.score.total_cmp(&a.score));
                    all.into_iter().take(10).map(|i| key(&i.text)).collect::<Vec<_>>()
                })
                .collect();
            if !f[3].split('|').any(|want| top.contains(&key(want))) {
                missing.push(format!("{from}>{to} {word}: wanted {}, got {:?}", f[3], &top[..top.len().min(8)]));
            }
        }
        let book = d.lookup("والكتاب", "ar", "en").unwrap();
        assert_eq!(book.sections[0].groups[0].items[0].text, "book");
        let write = d.lookup("يكتبون", "ar", "en").unwrap();
        let best = write.sections[0].groups.iter().flat_map(|g| &g.items).max_by(|a, b| a.score.total_cmp(&b.score));
        assert_eq!(best.unwrap().text, "write");
        assert!(missing.is_empty(), "{} missing:\n{}", missing.len(), missing.join("\n"));
    }
}
