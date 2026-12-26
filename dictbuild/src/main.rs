//! Builds `dict.db`, the app's single offline dictionary, from open data:
//! Wiktionary (kaikki.org), WikDict and FreeDict.
//!
//! Usage: dictbuild <raw-data-dir> <output.db>
use flate2::read::MultiGzDecoder;
use norm::{gloss_words, key};
use rusqlite::{params, Connection, Transaction};
use serde::Deserialize;
use std::collections::hash_map::DefaultHasher;
use std::collections::HashSet;
use std::error::Error;
use std::fs::File;
use std::hash::{Hash, Hasher};
use std::io::{BufRead, BufReader};
use std::path::Path;

type Res<T> = Result<T, Box<dyn Error>>;

/// Where a translation came from. The app weights and labels them.
mod src {
    pub const WIKTIONARY: u8 = 1;
    pub const WIKTIONARY_REVERSE: u8 = 2;
    pub const WIKDICT: u8 = 3;
    pub const FREEDICT: u8 = 4;
    /// French↔Arabic pairs that share one English Wiktionary sense.
    pub const VIA_ENGLISH: u8 = 5;
}

const SCHEMA: &str = "
CREATE TABLE entries(id INTEGER PRIMARY KEY, lang TEXT, key TEXT, word TEXT, head TEXT, pos TEXT,
                     ipa TEXT, roman TEXT, audio TEXT, defs TEXT);
CREATE TABLE tr(lang TEXT, key TEXT, word TEXT, dst TEXT, pos TEXT, sense TEXT, text TEXT, roman TEXT, src INTEGER);
CREATE TABLE forms(lang TEXT, key TEXT, lemma TEXT, PRIMARY KEY(lang, key, lemma)) WITHOUT ROWID;
-- How many translations (into any language) Wiktionary has for an English word:
-- a good stand-in for how common the word is.
CREATE TABLE popularity(key TEXT PRIMARY KEY, n INTEGER) WITHOUT ROWID;
";

#[derive(Deserialize, Default)]
#[serde(default)]
struct Entry {
    word: String,
    pos: String,
    forms: Vec<Form>,
    sounds: Vec<Sound>,
    senses: Vec<Sense>,
    translations: Vec<Trans>,
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct Form {
    form: String,
    tags: Vec<String>,
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct Sound {
    ipa: String,
    mp3_url: String,
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct Sense {
    glosses: Vec<String>,
    form_of: Vec<Link>,
    alt_of: Vec<Link>,
    examples: Vec<Example>,
    translations: Vec<Trans>,
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct Link {
    word: String,
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct Example {
    text: String,
    english: String,
    translation: String,
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct Trans {
    code: String,
    lang_code: String,
    word: String,
    sense: String,
    roman: String,
}

impl Trans {
    /// Records name the language as `code`, `lang_code`, or both.
    fn lang(&self) -> &str {
        if self.code.is_empty() { &self.lang_code } else { &self.code }
    }
}

struct Out<'a> {
    tx: &'a Transaction<'a>,
    seen: HashSet<u64>,
    english: HashSet<String>,
}

impl Out<'_> {
    #[allow(clippy::too_many_arguments)]
    fn tr(&mut self, lang: &str, word: &str, dst: &str, pos: &str, sense: &str, text: &str, roman: &str, src: u8) -> Res<()> {
        let (word, text) = (word.trim(), text.trim());
        let k = key(word);
        if k.is_empty() || text.is_empty() || k.len() > 120 || text.len() > 160 {
            return Ok(());
        }
        let mut h = DefaultHasher::new();
        (lang, &k, dst, key(text), src).hash(&mut h);
        if self.seen.insert(h.finish()) {
            self.tx
                .prepare_cached("INSERT INTO tr VALUES(?,?,?,?,?,?,?,?,?)")?
                .execute(params![lang, k, word, dst, pos, clip(sense, 90), text, roman, src])?;
        }
        Ok(())
    }

    fn form(&mut self, lang: &str, form: &str, lemma: &str) -> Res<()> {
        let k = key(form);
        if !k.is_empty() && k != key(lemma) {
            self.tx
                .prepare_cached("INSERT OR IGNORE INTO forms VALUES(?,?,?)")?
                .execute(params![lang, k, lemma])?;
        }
        Ok(())
    }
}

fn clip(s: &str, max: usize) -> String {
    let s = s.trim().replace(['\n', '\t'], " ");
    if s.chars().count() <= max {
        return s;
    }
    s.chars().take(max - 1).collect::<String>() + "…"
}

fn wiktionary(out: &mut Out, path: &Path, lang: &str) -> Res<()> {
    let mut reader = BufReader::with_capacity(1 << 20, MultiGzDecoder::new(File::open(path)?));
    let mut line = Vec::new();
    let (mut n, mut bad) = (0u64, 0u64);
    loop {
        line.clear();
        if reader.read_until(b'\n', &mut line)? == 0 {
            break;
        }
        let e: Entry = match serde_json::from_slice(&line) {
            Ok(e) => e,
            Err(e) => {
                if bad == 0 {
                    println!("{lang}: first unreadable record: {e}");
                }
                bad += 1;
                continue;
            }
        };
        n += 1;
        if e.word.is_empty() || e.word.len() > 120 || matches!(e.pos.as_str(), "character" | "symbol" | "punct") {
            continue;
        }
        wiktionary_entry(out, &e, lang)?;
    }
    println!("{lang}: {n} Wiktionary records, {bad} unreadable");
    // A truncated or reformatted dump must not quietly produce a thin dictionary.
    if n < 10_000 || bad * 100 > n {
        return Err(format!("{} looks damaged", path.display()).into());
    }
    Ok(())
}

fn wiktionary_entry(out: &mut Out, e: &Entry, lang: &str) -> Res<()> {
    let tagged = |t: &str| e.forms.iter().find(|f| f.tags.iter().any(|x| x == t)).map(|f| f.form.as_str());
    let roman = tagged("romanization").unwrap_or("");
    let head = tagged("canonical").unwrap_or(&e.word);

    let mut defs = Vec::new();
    for s in &e.senses {
        for l in s.form_of.iter().chain(&s.alt_of) {
            out.form(lang, &e.word, &l.word)?;
        }
        let Some(gloss) = s.glosses.last() else { continue };
        if !s.form_of.is_empty() {
            continue;
        }
        if defs.len() < 8 {
            let ex = s.examples.iter().find(|x| !x.text.is_empty() && x.text.chars().count() < 160);
            let (a, b) = ex.map_or(("", ""), |x| {
                (x.text.as_str(), if x.english.is_empty() { x.translation.as_str() } else { x.english.as_str() })
            });
            defs.push(format!("{}\t{}\t{}", clip(gloss, 260), clip(a, 160), clip(b, 160)));
        }
        if lang != "en" {
            for w in gloss_words(gloss) {
                out.tr("en", &w, lang, &e.pos, "", head, roman, src::WIKTIONARY_REVERSE)?;
            }
        }
    }

    // Arabic verbs and nouns carry their full inflection tables; indexing them
    // lets an inflected word copied from a text find its dictionary form.
    if lang == "ar" {
        for f in &e.forms {
            let skip = f.form.contains(' ')
                || !f.form.chars().any(norm::is_arabic)
                || f.tags.iter().any(|t| matches!(t.as_str(), "romanization" | "canonical" | "table-tags" | "inflection-template"));
            if !skip {
                out.form(lang, &f.form, &e.word)?;
            }
        }
    }

    if lang == "en" {
        out.english.insert(e.word.clone());
        let all: Vec<&Trans> = e.translations.iter().chain(e.senses.iter().flat_map(|s| &s.translations)).collect();
        if all.len() >= 5 {
            out.tx
                .prepare_cached("INSERT INTO popularity VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET n=max(n,?2)")?
                .execute(params![key(&e.word), all.len() as i64])?;
        }
        for t in &all {
            if matches!(t.lang(), "ar" | "fr") {
                out.tr("en", &e.word, t.lang(), &e.pos, &t.sense, &t.word, &t.roman, src::WIKTIONARY)?;
                out.tr(t.lang(), &t.word, "en", &e.pos, &t.sense, &e.word, "", src::WIKTIONARY)?;
            }
        }
        for f in all.iter().filter(|t| t.lang() == "fr" && !t.sense.is_empty()) {
            for a in all.iter().filter(|t| t.lang() == "ar" && t.sense == f.sense) {
                out.tr("fr", &f.word, "ar", &e.pos, &f.sense, &a.word, &a.roman, src::VIA_ENGLISH)?;
                out.tr("ar", &a.word, "fr", &e.pos, &f.sense, &f.word, "", src::VIA_ENGLISH)?;
            }
        }
        if e.pos == "name" && all.is_empty() {
            return Ok(()); // surnames and hamlets: bulk without value here
        }
    }
    if defs.is_empty() {
        return Ok(());
    }
    let ipa = e.sounds.iter().map(|s| s.ipa.as_str()).find(|s| !s.is_empty()).unwrap_or("");
    let audio = e.sounds.iter().map(|s| s.mp3_url.as_str()).find(|s| !s.is_empty()).unwrap_or("");
    out.tx
        .prepare_cached("INSERT INTO entries(lang,key,word,head,pos,ipa,roman,audio,defs) VALUES(?,?,?,?,?,?,?,?,?)")?
        .execute(params![lang, key(&e.word), e.word, head, e.pos, ipa, roman, audio, defs.join("\n")])?;
    Ok(())
}

fn wikdict(out: &mut Out, path: &Path, from: &str, to: &str) -> Res<()> {
    let db = Connection::open(path)?;
    // Scores below 20 are WikDict's guesses (mostly identical proper names).
    let mut q = db.prepare(
        "SELECT written_rep, coalesce(sense,''), trans_list FROM translation WHERE score >= 20 ORDER BY written_rep, score DESC",
    )?;
    let mut rows = q.query([])?;
    let mut n = 0;
    while let Some(r) = rows.next()? {
        let (w, sense, list): (String, String, String) = (r.get(0)?, r.get(1)?, r.get(2)?);
        for t in list.split(" | ") {
            out.tr(from, &w, to, "", &sense, t, "", src::WIKDICT)?;
        }
        n += 1;
    }
    println!("{from}-{to}: {n} WikDict rows");
    Ok(())
}

fn freedict(out: &mut Out, path: &Path, from: &str, to: &str) -> Res<()> {
    let inner = |l: &str, tag: &str| -> Option<String> {
        let s = l.split_once(&format!("<{tag}>"))?.1.split_once(&format!("</{tag}>"))?.0;
        Some(s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&"))
    };
    let (mut head, mut n) = (String::new(), 0);
    for line in BufReader::new(File::open(path)?).lines() {
        let line = line?;
        if let Some(w) = inner(&line, "orth") {
            head = w;
        } else if let Some(mut t) = inner(&line, "quote") {
            // This list capitalises every English word; undo it unless it is a real name.
            let lower = t.to_lowercase();
            if to == "en" && out.english.contains(&lower) {
                t = lower;
            }
            out.tr(from, &head, to, "", "", &t, "", src::FREEDICT)?;
            n += 1;
        }
    }
    println!("{from}-{to}: {n} FreeDict translations");
    Ok(())
}

fn main() -> Res<()> {
    let args: Vec<String> = std::env::args().collect();
    let [_, raw, dest] = &args[..] else { return Err("usage: dictbuild <raw-data-dir> <output.db>".into()) };
    let raw = Path::new(raw);
    let tmp = format!("{dest}.tmp");
    let _ = std::fs::remove_file(&tmp);
    let mut db = Connection::open(&tmp)?;
    db.execute_batch("PRAGMA page_size=8192; PRAGMA journal_mode=OFF; PRAGMA synchronous=OFF; PRAGMA cache_size=-400000;")?;
    db.execute_batch(SCHEMA)?;
    let tx = db.transaction()?;
    let mut out = Out { tx: &tx, seen: HashSet::new(), english: HashSet::new() };

    wiktionary(&mut out, &raw.join("kaikki/English.jsonl.gz"), "en")?;
    wiktionary(&mut out, &raw.join("kaikki/Arabic.jsonl.gz"), "ar")?;
    wiktionary(&mut out, &raw.join("kaikki/French.jsonl.gz"), "fr")?;
    wikdict(&mut out, &raw.join("wikdict/en-fr.sqlite3"), "en", "fr")?;
    wikdict(&mut out, &raw.join("wikdict/fr-en.sqlite3"), "fr", "en")?;
    freedict(&mut out, &raw.join("freedict-ea/x/eng-ara/eng-ara.tei"), "en", "ar")?;
    freedict(&mut out, &raw.join("freedict-ae/x/ara-eng/ara-eng.tei"), "ar", "en")?;
    drop(out);

    tx.execute_batch("CREATE INDEX tr_key ON tr(lang, key, dst); CREATE INDEX entries_key ON entries(lang, key);")?;
    tx.commit()?;
    db.execute_batch("ANALYZE; VACUUM;")?;
    for t in ["entries", "tr", "forms", "popularity"] {
        let n: i64 = db.query_row(&format!("SELECT count(*) FROM {t}"), [], |r| r.get(0))?;
        println!("{t}: {n} rows");
    }
    drop(db);
    std::fs::rename(&tmp, dest)?;
    println!("wrote {dest} ({} MB)", std::fs::metadata(dest)?.len() / 1_000_000);
    Ok(())
}
