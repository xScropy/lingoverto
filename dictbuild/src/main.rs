//! Builds the offline dictionaries from open data: Wiktionary (kaikki.org),
//! WikDict and FreeDict.
//!
//!     dictbuild <raw-data-dir> <output.db>        Arabic, English and French (dict.db)
//!     dictbuild english <English.jsonl.gz> <dir>  starts one pack per other language
//!     dictbuild pack <code> <dir> <Language.jsonl.gz> [en-xx.sqlite3] [xx-en.sqlite3]
//!                                                 completes <dir>/<code>.db
//!     dictbuild polish <code> <file.db>           repeats the last step on a finished pack
//!
//! `build_packs.py` downloads the sources and runs the last two.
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

/// Languages with a pack of their own.
const PACKS: &[&str] = &["zh", "es", "de", "pt", "ru", "ja", "ko", "it", "tr", "hi", "ur", "fa", "id", "nl", "pl"];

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
    /// Simplified Chinese pages only point to the traditional one.
    redirects: Vec<String>,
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
    zh_pron: String,
    tags: Vec<String>,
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
        match if self.code.is_empty() { &*self.lang_code } else { &*self.code } {
            "cmn" => "zh",
            l => l,
        }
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
    each_entry(path, lang, |e| wiktionary_entry(out, e, lang))
}

fn each_entry(path: &Path, lang: &str, mut each: impl FnMut(&Entry) -> Res<()>) -> Res<()> {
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
        each(&e)?;
    }
    println!("{lang}: {n} Wiktionary records, {bad} unreadable");
    // A truncated or reformatted dump must not quietly produce a thin dictionary.
    if n < 5_000 || bad * 100 > n {
        return Err(format!("{} looks damaged", path.display()).into());
    }
    Ok(())
}

fn wiktionary_entry(out: &mut Out, e: &Entry, lang: &str) -> Res<()> {
    let tagged = |t: &str| e.forms.iter().find(|f| f.tags.iter().any(|x| x == t)).map(|f| f.form.as_str());
    let pinyin = e.sounds.iter().find(|s| !s.zh_pron.is_empty() && s.tags.iter().any(|t| t == "Pinyin")).map(|s| s.zh_pron.as_str());
    let roman = tagged("romanization").or(pinyin).unwrap_or("");
    let simplified = tagged("Simplified-Chinese").filter(|s| lang == "zh" && *s != e.word);
    // Reverse translations show the usual spelling; the entry itself shows both.
    let usual = simplified.or(tagged("canonical")).unwrap_or(&e.word);
    let both = simplified.map(|s| format!("{s} ({})", e.word));
    let head = both.as_deref().unwrap_or(usual);
    for r in &e.redirects {
        out.form(lang, &e.word, r)?;
    }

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
                out.tr("en", &w, lang, &e.pos, "", usual, roman, src::WIKTIONARY_REVERSE)?;
            }
        }
    }

    // Entries carry their full inflection tables; indexing them lets an
    // inflected word copied from a text find its dictionary form.
    if lang != "en" && lang != "fr" {
        for f in &e.forms {
            let skip = f.form.contains(' ')
                || f.form.len() > 60
                || !f.form.chars().any(char::is_alphabetic)
                || (lang == "ar" && !f.form.chars().any(norm::is_arabic))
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

/// Opens an unfinished database with the settings for bulk writing.
fn writer(path: &Path) -> Res<Connection> {
    let db = Connection::open(path)?;
    db.execute_batch("PRAGMA page_size=8192; PRAGMA journal_mode=OFF; PRAGMA synchronous=OFF; PRAGMA cache_size=-60000;")?;
    Ok(db)
}

fn finish(db: Connection, unfinished: &Path, dest: &Path) -> Res<()> {
    db.execute_batch(
        "CREATE INDEX tr_key ON tr(lang, key, dst); CREATE INDEX entries_key ON entries(lang, key); ANALYZE; VACUUM;",
    )?;
    let mut counts = Vec::new();
    for t in ["entries", "tr", "forms", "popularity"] {
        let n: i64 = db.query_row(&format!("SELECT count(*) FROM {t}"), [], |r| r.get(0))?;
        counts.push(format!("{n} {t}"));
    }
    drop(db);
    std::fs::rename(unfinished, dest)?;
    println!("wrote {}: {}, {} MB", dest.display(), counts.join(", "), std::fs::metadata(dest)?.len() / 1_000_000);
    Ok(())
}

/// Reads the large English file once and spreads its translations over the packs.
fn start_packs(english: &Path, dir: &Path) -> Res<()> {
    std::fs::create_dir_all(dir)?;
    let mut dbs = Vec::new();
    for l in PACKS {
        let path = dir.join(format!("{l}.part"));
        let _ = std::fs::remove_file(&path);
        let db = writer(&path)?;
        db.execute_batch(SCHEMA)?;
        dbs.push(db);
    }
    let mut txs = Vec::new();
    for db in &mut dbs {
        txs.push(db.transaction()?);
    }
    let mut outs: Vec<Out> = txs.iter().map(|tx| Out { tx, seen: HashSet::new(), english: HashSet::new() }).collect();
    each_entry(english, "en", |e| {
        let all: Vec<&Trans> = e.translations.iter().chain(e.senses.iter().flat_map(|s| &s.translations)).collect();
        if all.is_empty() {
            return Ok(());
        }
        for (out, lang) in outs.iter_mut().zip(PACKS) {
            let mut found = false;
            for t in all.iter().filter(|t| t.lang() == *lang) {
                found = true;
                out.tr("en", &e.word, lang, &e.pos, &t.sense, &t.word, &t.roman, src::WIKTIONARY)?;
                out.tr(lang, &t.word, "en", &e.pos, &t.sense, &e.word, "", src::WIKTIONARY)?;
                // The same meaning in Arabic and French gives direct pairs.
                for o in all.iter().filter(|o| matches!(o.lang(), "ar" | "fr") && !t.sense.is_empty() && o.sense == t.sense) {
                    out.tr(lang, &t.word, o.lang(), &e.pos, &t.sense, &o.word, &o.roman, src::VIA_ENGLISH)?;
                    out.tr(o.lang(), &o.word, lang, &e.pos, &t.sense, &t.word, &t.roman, src::VIA_ENGLISH)?;
                }
            }
            if found && all.len() >= 5 {
                out.tx
                    .prepare_cached("INSERT INTO popularity VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET n=max(n,?2)")?
                    .execute(params![key(&e.word), all.len() as i64])?;
            }
        }
        Ok(())
    })?;
    drop(outs);
    for tx in txs {
        tx.commit()?;
    }
    println!("started {} packs", PACKS.len());
    Ok(())
}

/// Brings one word of a pack's own language into the form people use, or drops it.
/// The second value is another spelling that should lead to it.
fn tidy(lang: &str, word: &str) -> Option<(String, Option<String>)> {
    if word.contains("{{") || word.contains("For pronunciation") {
        return None; // leftovers of the wiki's own markup
    }
    match lang {
        "zh" => {
            // "詞典 /词典" names the traditional and the simplified spelling. Words
            // without any Chinese character are Dungan or foreign.
            let han = |s: &str| s.chars().any(|c| matches!(c, '\u{3400}'..='\u{9FFF}' | '\u{20000}'..='\u{3FFFF}'));
            let parts: Vec<&str> = word.split('/').map(str::trim).filter(|p| han(p)).collect();
            let last = parts.last()?;
            Some((last.to_string(), (parts.len() > 1).then(|| parts[0].to_string())))
        }
        // Stress marks belong to textbooks, not to Russian spelling.
        "ru" => Some((word.replace('\u{301}', ""), None)),
        _ => Some((word.to_string(), None)),
    }
}

fn is_pinyin(s: &str) -> bool {
    s.chars().any(|c| "āáǎàēéěèīíǐìōóǒòūúǔùǖǘǚǜ".contains(c)) && !s.chars().any(|c| c.is_numeric())
}

/// Rewrites the translations of a pack in tidy form, without the duplicates this brings to light.
fn polish(tx: &Transaction, lang: &str) -> Res<()> {
    tx.execute_batch("ALTER TABLE tr RENAME TO old; CREATE INDEX IF NOT EXISTS pinyin ON entries(lang, key);")?;
    let table = SCHEMA.lines().find(|l| l.starts_with("CREATE TABLE tr(")).ok_or("no table for translations")?;
    tx.execute_batch(table)?;
    let mut out = Out { tx, seen: HashSet::new(), english: HashSet::new() };
    let mut q = tx.prepare("SELECT lang, word, dst, pos, sense, text, roman, src FROM old ORDER BY rowid")?;
    let mut reading = tx.prepare("SELECT roman FROM entries WHERE lang=? AND key=? AND roman<>'' LIMIT 1")?;
    let mut rows = q.query([])?;
    let (mut before, mut dropped) = (0, 0);
    while let Some(r) = rows.next()? {
        before += 1;
        let (from, mut word, dst, pos): (String, String, String, String) = (r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?);
        let (sense, mut text, mut roman, src): (String, String, String, u8) = (r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?);
        let own = if from == lang { &mut word } else { &mut text };
        let Some((tidied, other)) = tidy(lang, own) else {
            dropped += 1;
            continue;
        };
        if let Some(other) = other {
            out.form(lang, &other, &tidied)?;
        }
        *own = tidied;
        if from == lang {
            // "umgehen (mit)" is looked up as "umgehen".
            if let Some((bare, _)) = word.split_once(" (").filter(|(b, _)| !b.is_empty()) {
                word = bare.to_string();
            }
        } else if lang == "zh" && !is_pinyin(&roman) {
            // Readings of other Chinese languages: use the Mandarin one, if known.
            let lemma: Option<String> = tx
                .prepare_cached("SELECT lemma FROM forms WHERE lang='zh' AND key=? LIMIT 1")?
                .query_row([key(&text)], |r| r.get(0))
                .ok();
            roman = [Some(text.clone()), lemma]
                .into_iter()
                .flatten()
                .filter_map(|w| reading.query_row(params![lang, key(&w)], |r| r.get::<_, String>(0)).ok())
                .find(|r| is_pinyin(r))
                .unwrap_or_default();
        }
        out.tr(&from, &word, &dst, &pos, &sense, &text, &roman, src)?;
    }
    drop(rows);
    drop(q);
    drop(reading);
    tx.execute_batch("DROP INDEX pinyin; DROP TABLE old;")?;
    println!("{lang}: tidied {before} translations, dropped {dropped}");
    Ok(())
}

/// Applies `polish` to a finished pack.
fn polish_finished(lang: &str, path: &Path) -> Res<()> {
    let work = path.with_extension("tmp");
    std::fs::copy(path, &work)?;
    let mut db = writer(&work)?;
    db.execute_batch("DROP INDEX tr_key; DROP INDEX entries_key;")?;
    let tx = db.transaction()?;
    polish(&tx, lang)?;
    tx.commit()?;
    finish(db, &work, path)
}

fn complete_pack(lang: &str, dir: &Path, own: &Path, pairs: &[String]) -> Res<()> {
    if !PACKS.contains(&lang) {
        return Err(format!("{lang} has no pack").into());
    }
    let part = dir.join(format!("{lang}.part"));
    // Work on a copy, so that a failed run can be repeated.
    let work = dir.join(format!("{lang}.tmp"));
    std::fs::copy(&part, &work)?;
    let mut db = writer(&work)?;
    let tx = db.transaction()?;
    let mut out = Out { tx: &tx, seen: HashSet::new(), english: HashSet::new() };
    wiktionary(&mut out, own, lang)?;
    for p in pairs {
        let name = Path::new(p).file_stem().and_then(|s| s.to_str()).unwrap_or("");
        let (from, to) = name.split_once('-').ok_or("a WikDict file is named like en-es.sqlite3")?;
        wikdict(&mut out, Path::new(p), from, to)?;
    }
    drop(out);
    polish(&tx, lang)?;
    tx.commit()?;
    finish(db, &work, &dir.join(format!("{lang}.db")))?;
    std::fs::remove_file(part)?;
    Ok(())
}

fn main() -> Res<()> {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("english") if args.len() == 4 => return start_packs(Path::new(&args[2]), Path::new(&args[3])),
        Some("polish") if args.len() == 4 => return polish_finished(&args[2], Path::new(&args[3])),
        Some("pack") if args.len() >= 5 => return complete_pack(&args[2], Path::new(&args[3]), Path::new(&args[4]), &args[5..]),
        _ => {}
    }
    let [_, raw, dest] = &args[..] else { return Err("usage: dictbuild <raw-data-dir> <output.db>".into()) };
    let raw = Path::new(raw);
    let tmp = format!("{dest}.tmp");
    let _ = std::fs::remove_file(&tmp);
    let mut db = writer(Path::new(&tmp))?;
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

    tx.commit()?;
    finish(db, Path::new(&tmp), Path::new(dest))
}

#[cfg(test)]
mod tests {
    use super::{is_pinyin, tidy};

    #[test]
    fn tidies_words() {
        let t = |l: &str, w: &str| tidy(l, w).map(|(a, b)| (a, b.unwrap_or_default()));
        let own = |a: &str, b: &str| Some((a.to_string(), b.to_string()));
        assert_eq!(t("zh", "詞典 /词典"), own("词典", "詞典"));
        assert_eq!(t("zh", "朋友"), own("朋友", ""));
        assert_eq!(t("zh", "фу"), None);
        assert_eq!(t("es", "{{t+|1=es|2=francés}}"), None);
        assert_eq!(t("ru", "кни\u{301}га"), own("книга", ""));
        assert!(is_pinyin("shūběn") && !is_pinyin("chheh") && !is_pinyin("bou⁶⁻² dzai²"));
    }
}
