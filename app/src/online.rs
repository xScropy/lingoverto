//! Free online services used to check and extend the offline answer.
use crate::lang;
use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

/// MyMemory rejects requests above 500 bytes.
const MYMEMORY_BYTES: usize = 480;
/// Longer texts would burn the free daily allowance in one go.
const MYMEMORY_TOTAL: usize = 3000;

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Translation {
    pub text: String,
    pub provider: &'static str,
    /// Other close answers of the same service, best first.
    pub alternatives: Vec<String>,
}

#[derive(Serialize, Clone, Default, Debug, PartialEq)]
pub struct WordInfo {
    pub ipa: String,
    pub audio: String,
    pub defs: Vec<(String, String)>,
    pub provider: &'static str,
}

/// A single word looked up in Wiktionary: its translations with their meanings.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct WordTranslation {
    /// (translation, meaning), the main meaning first.
    pub items: Vec<(String, String)>,
}

pub struct Online {
    pub agent: ureq::Agent,
    cache: Mutex<HashMap<String, Translation>>,
    words: Mutex<HashMap<String, WordTranslation>>,
    /// Wiktionary pages: one word needs the same page for several things.
    pages: Mutex<HashMap<String, String>>,
    /// Held during a request to Wiktionary, which wants them one at a time.
    turn: Mutex<()>,
}

/// Someone saying a word, recorded for Wiktionary.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Recording {
    /// "UK", "US", ... or empty.
    pub accent: String,
    /// File name on Wikimedia Commons.
    pub file: String,
}

impl Online {
    pub fn new() -> Self {
        let tls = TlsConfig::builder().provider(TlsProvider::NativeTls).root_certs(RootCerts::PlatformVerifier).build();
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(12)))
            .http_status_as_error(false)
            .user_agent(concat!("lingoverto/", env!("CARGO_PKG_VERSION")))
            .tls_config(tls)
            .build()
            .new_agent();
        Self { agent, cache: Mutex::default(), words: Mutex::default(), pages: Mutex::default(), turn: Mutex::default() }
    }

    /// Uses DeepL when the user has added a key, and MyMemory otherwise or if DeepL fails.
    pub fn translate(&self, text: &str, from: &str, to: &str, deepl_key: &str) -> Result<Translation, String> {
        let text = text.trim();
        let id = format!("{from}>{to}>{}>{text}", !deepl_key.is_empty());
        if let Some(t) = self.cache.lock().unwrap().get(&id) {
            return Ok(t.clone());
        }
        let result = if deepl_key.is_empty() {
            self.mymemory(text, from, to)
        } else {
            self.deepl(text, from, to, deepl_key)
                .or_else(|e| self.mymemory(text, from, to).map_err(|e2| format!("{e}; {e2}")))
        }?;
        let mut cache = self.cache.lock().unwrap();
        if cache.len() >= 500 {
            cache.clear();
        }
        cache.insert(id, result.clone());
        Ok(result)
    }

    fn deepl(&self, text: &str, from: &str, to: &str, key: &str) -> Result<Translation, String> {
        let host = if key.ends_with(":fx") { "api-free.deepl.com" } else { "api.deepl.com" };
        let target = lang::find(to).map_or("EN-US", |l| l.deepl);
        let body = serde_json::json!({ "text": [text], "source_lang": from.to_uppercase(), "target_lang": target });
        let mut r = self
            .agent
            .post(format!("https://{host}/v2/translate"))
            .header("Authorization", format!("DeepL-Auth-Key {key}"))
            .header("Content-Type", "application/json")
            .send(body.to_string())
            .map_err(|e| offline("DeepL", e))?;
        match r.status().as_u16() {
            200 => {}
            403 => return Err("DeepL rejected the key".into()),
            456 => return Err("DeepL's free monthly limit is used up".into()),
            s => return Err(format!("DeepL error {s}")),
        }
        parse_deepl(&r.body_mut().read_to_string().map_err(|e| offline("DeepL", e))?)
    }

    fn mymemory(&self, text: &str, from: &str, to: &str) -> Result<Translation, String> {
        if text.len() > MYMEMORY_TOTAL {
            return Err("Text is too long for the free online service".into());
        }
        let mut out = String::new();
        let mut alternatives = Vec::new();
        let code = |l: &'static str, own: &str| lang::find(own).map_or(l, |x| x.mymemory);
        let pair = format!("{}|{}", code("en", from), code("en", to));
        let ask = |text: &str, strict: bool| -> Result<Vec<String>, String> {
            let mut r = self
                .agent
                .get("https://api.mymemory.translated.net/get")
                .query("q", text)
                .query("langpair", &pair)
                .call()
                .map_err(|e| offline("MyMemory", e))?;
            parse_mymemory(&r.body_mut().read_to_string().map_err(|e| offline("MyMemory", e))?, strict && is_sentence(text))
        };
        for chunk in chunks(text, MYMEMORY_BYTES) {
            if chunk.trim().is_empty() {
                out.push_str(&chunk);
                continue;
            }
            let t = chunk.trim();
            // When a user's bad sentence is the only match, asking without the
            // final sign misses it and brings a machine translation instead.
            let bare = t.trim_end_matches(['.', '?', '!', '؟', '。', '？', '！', '۔', '।']);
            let unsure = |r: &Result<Vec<String>, String>| matches!(r, Err(e) if e == UNRELIABLE);
            let mut found = ask(t, true);
            if unsure(&found) && bare != t {
                found = ask(bare, true);
            }
            if unsure(&found) {
                found = ask(bare, false); // the closest match is better than nothing
            }
            let found = found?;
            let mut found = found.into_iter();
            out.push_str(&found.next().unwrap_or_default());
            alternatives = found.collect();
            out.push_str(&chunk[chunk.trim_end().len()..]);
        }
        if text.len() > MYMEMORY_BYTES {
            alternatives.clear(); // they belong to the last piece only
        }
        Ok(Translation { text: out, provider: "MyMemory", alternatives })
    }

    /// Translates one word with Wiktionary's tables, which people have checked.
    /// They are kept in the English Wiktionary, so other pairs meet in English.
    pub fn word_translation(&self, word: &str, from: &str, to: &str) -> Result<WordTranslation, String> {
        let word = word.trim();
        let id = format!("{from}>{to}>{word}");
        if let Some(w) = self.words.lock().unwrap().get(&id) {
            return Ok(w.clone());
        }
        let mut items = Vec::new();
        if from == "en" {
            items = self.table(word, to)?;
        } else {
            for english in self.english_glosses(word, from)?.into_iter().take(if to == "en" { 12 } else { 2 }) {
                if to == "en" {
                    items.push((english, String::new()));
                } else {
                    // Only the main meaning: the others may not be meant at all.
                    let found = self.table(&english, to).unwrap_or_default();
                    let main = found.first().map(|f| f.1.clone()).unwrap_or_default();
                    items.extend(found.into_iter().filter(|f| f.1 == main).map(|f| (f.0, english.clone())));
                }
            }
        }
        let mut seen = std::collections::HashSet::new();
        items.retain(|i| seen.insert(norm::key(&i.0)));
        items.truncate(24);
        if items.is_empty() {
            return Err("Not found in Wiktionary".into());
        }
        let found = WordTranslation { items };
        let mut words = self.words.lock().unwrap();
        if words.len() >= 500 {
            words.clear();
        }
        words.insert(id, found.clone());
        Ok(found)
    }

    fn page(&self, title: &str) -> Result<String, String> {
        let url = format!("https://en.wiktionary.org/w/api.php?action=parse&format=json&formatversion=2&prop=wikitext&page={}", encode(title));
        let v = json(&self.wiktionary(&url)?)?;
        Ok(v["parse"]["wikitext"].as_str().ok_or(NOT_FOUND)?.to_string())
    }

    fn wiktionary(&self, url: &str) -> Result<String, String> {
        let _turn = self.turn.lock().unwrap();
        // Someone waiting for the same page finds it here.
        if let Some(p) = self.pages.lock().unwrap().get(url) {
            return Ok(p.clone());
        }
        for wait in [0, 1500] {
            std::thread::sleep(Duration::from_millis(wait));
            let mut r = self.agent.get(url).call().map_err(|e| offline("Wiktionary", e))?;
            match r.status().as_u16() {
                200 => {
                    let body = r.body_mut().read_to_string().map_err(|e| offline("Wiktionary", e))?;
                    let mut pages = self.pages.lock().unwrap();
                    if pages.len() >= 60 {
                        pages.clear();
                    }
                    pages.insert(url.into(), body.clone());
                    return Ok(body);
                }
                429 => continue,
                _ => return Err(NOT_FOUND.into()),
            }
        }
        Err(BUSY.into())
    }

    /// Recordings of a word by native speakers: for English the first British
    /// and American ones, for other languages the first.
    pub fn recordings(&self, word: &str, lang: &str) -> Result<Vec<Recording>, String> {
        let bare: String = if lang::is_rtl(lang) { word.chars().filter(|c| !norm::is_mark(*c)).collect() } else { word.into() };
        let text = self.page(&bare).or_else(|e| {
            let lower = bare.to_lowercase();
            if lower != bare { self.page(&lower) } else { Err(e) }
        })?;
        Ok(parse_recordings(&text, lang))
    }

    pub fn recording_audio(&self, file: &str) -> Result<Vec<u8>, String> {
        let get = || self.audio(self.agent.get(format!("https://commons.wikimedia.org/wiki/Special:FilePath/{}", encode(file))));
        get().or_else(|_| {
            std::thread::sleep(Duration::from_millis(1200));
            get()
        })
    }

    /// Reads a text with the voice of Google Translate.
    pub fn google_voice(&self, text: &str, lang: &str, british: bool) -> Result<Vec<u8>, String> {
        let voice = match lang {
            "zh" => "zh-CN",
            "en" if british => "en-GB",
            "en" => "en-US",
            l => l,
        };
        let mut sound = Vec::new();
        for part in chunks(text, 190).iter().map(|p| p.trim()).filter(|p| p.chars().any(char::is_alphanumeric)) {
            let r = self.agent.get("https://translate.google.com/translate_tts").query("ie", "UTF-8").query("client", "tw-ob");
            sound.extend(self.audio(r.query("tl", voice).query("q", part))?);
        }
        if sound.is_empty() { Err("Nothing to read".into()) } else { Ok(sound) }
    }

    fn audio(&self, request: ureq::RequestBuilder<ureq::typestate::WithoutBody>) -> Result<Vec<u8>, String> {
        let mut r = request.call().map_err(|e| offline("The voice service", e))?;
        let kind = r.headers().get("Content-Type").and_then(|t| t.to_str().ok()).unwrap_or("").to_string();
        if r.status().as_u16() != 200 || !(kind.starts_with("audio/") || kind == "application/ogg") {
            return Err(format!("The voice service gave no sound ({} {kind})", r.status().as_u16()));
        }
        r.body_mut().read_to_vec().map_err(|e| offline("The voice service", e))
    }

    fn table(&self, english: &str, to: &str) -> Result<Vec<(String, String)>, String> {
        let text = self.page(english).or_else(|e| {
            let lower = english.to_lowercase();
            if lower != english { self.page(&lower) } else { Err(e) }
        })?;
        // Very common words keep their long tables on a page of their own.
        let mut found = Vec::new();
        if text.contains("{{see translation subpage") {
            found = parse_table(&self.page(&format!("{}/translations", english.to_lowercase()))?, to);
        }
        found.extend(parse_table(&text, to));
        Ok(found)
    }

    fn english_glosses(&self, word: &str, from: &str) -> Result<Vec<String>, String> {
        // Page titles carry no Arabic vowel marks.
        let bare: String = if lang::is_rtl(from) { word.chars().filter(|c| !norm::is_mark(*c)).collect() } else { word.into() };
        let mut tries = vec![bare.clone(), bare.to_lowercase()];
        let mut next = 0;
        while let Some(w) = tries.get(next).cloned() {
            next += 1;
            if tries[..next - 1].contains(&w) || next > 4 {
                continue;
            }
            let info = match self.definitions(&w, from) {
                Err(e) if e == BUSY => return Err(e),
                Err(_) => continue,
                Ok(i) => i,
            };
            let mut out: Vec<String> = Vec::new();
            for (_, gloss) in &info.defs {
                if let Some(base) = base_form(gloss) {
                    tries.push(base); // "plural of libro": look there
                    continue;
                }
                for g in norm::gloss_words(gloss) {
                    if !out.contains(&g) {
                        out.push(g);
                    }
                }
            }
            if !out.is_empty() {
                return Ok(out);
            }
        }
        Err("Not found in Wiktionary".into())
    }

    fn definitions(&self, word: &str, lang: &str) -> Result<WordInfo, String> {
        let url = format!("https://en.wiktionary.org/api/rest_v1/page/definition/{}", encode(word));
        parse_wiktionary(&self.wiktionary(&url)?, lang)
    }

    /// Phonetics, recorded audio and definitions for one word.
    pub fn word(&self, word: &str, lang: &str) -> Result<WordInfo, String> {
        let get = |url: String| -> Result<Option<String>, String> {
            let mut r = self.agent.get(&url).call().map_err(|e| offline("Dictionary", e))?;
            match r.status().as_u16() {
                200 => r.body_mut().read_to_string().map(Some).map_err(|e| offline("Dictionary", e)),
                404 => Ok(None),
                s => Err(format!("Dictionary error {s}")),
            }
        };
        let w = encode(word);
        if lang == "en" {
            if let Ok(Some(b)) = get(format!("https://api.dictionaryapi.dev/api/v2/entries/en/{w}")) {
                return parse_dictionaryapi(&b);
            }
        }
        self.definitions(word, lang)
    }
}

fn offline(who: &str, e: ureq::Error) -> String {
    match e {
        ureq::Error::Timeout(_) => format!("{who} did not answer in time"),
        _ => format!("{who} could not be reached"),
    }
}

/// Percent-encodes one URL path segment.
pub fn encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            b => format!("%{b:02X}"),
        })
        .collect()
}

/// Splits after sentence ends, then at spaces, keeping every byte of the text.
fn chunks(text: &str, max: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = text;
    while rest.len() > max {
        let mut end = max;
        while !rest.is_char_boundary(end) {
            end -= 1;
        }
        let head = &rest[..end];
        let cut = head
            .rfind(['.', '!', '?', '؟', '\n', '؛', '。', '！', '？', '۔', '।'])
            .or_else(|| head.rfind(char::is_whitespace))
            .map(|i| i + head[i..].chars().next().unwrap().len_utf8())
            .unwrap_or(end);
        out.push(rest[..cut].to_string());
        rest = &rest[cut..];
    }
    out.push(rest.to_string());
    out
}

fn json(body: &str) -> Result<Value, String> {
    serde_json::from_str(body).map_err(|_| "The online service sent an unreadable reply".to_string())
}

const NOT_FOUND: &str = "Not found in Wiktionary";
const BUSY: &str = "Wiktionary is busy, try again in a minute";
const UNRELIABLE: &str = "MyMemory has no reliable translation";

fn is_sentence(text: &str) -> bool {
    let dense = text.chars().filter(|c| matches!(c, '\u{3040}'..='\u{9FFF}' | '\u{AC00}'..='\u{D7AF}')).count();
    text.split_whitespace().count() >= 4 || dense >= 6
}

/// MyMemory is a shared memory filled by its users, so an exact match can still
/// be junk. Returns every close match that looks like real text, best first.
fn parse_mymemory(body: &str, sentence: bool) -> Result<Vec<String>, String> {
    let v = json(body)?;
    // The status arrives as a number on success and as a string on some errors.
    let status = v["responseStatus"].as_i64().or_else(|| v["responseStatus"].as_str()?.parse().ok()).unwrap_or(0);
    let text = v["responseData"]["translatedText"].as_str().unwrap_or("").trim();
    if status == 429 || v["quotaFinished"] == true || text.contains("MYMEMORY WARNING") {
        return Err("MyMemory's free daily limit is used up".into());
    }
    let matches: Vec<&Value> = v["matches"].as_array().into_iter().flatten().collect();
    let score = |m: &Value| m["match"].as_f64().unwrap_or(0.0);
    // Quality arrives as a number or as a string.
    let quality = |m: &Value| m["quality"].as_i64().or_else(|| m["quality"].as_str()?.parse().ok()).unwrap_or(0);
    let of = |m: &Value| m["translation"].as_str().unwrap_or("").to_string();
    let mut candidates: Vec<String> = Vec::new();
    if sentence {
        // Users' sentences are often wrong or only similar; the service's own
        // machine translation is the reliable answer.
        candidates.extend(matches.iter().filter(|m| m["created-by"] == "MT!").map(|m| of(m)));
        candidates.extend(matches.iter().filter(|m| score(m) >= 0.95 && quality(m) >= 70).map(|m| of(m)));
        if candidates.is_empty() && !matches.is_empty() && status == 200 {
            return Err(UNRELIABLE.into());
        }
    }
    if !sentence {
        // 1.0 is this very word; 0.99 may be another one, such as "House" on a form.
        let mut close: Vec<&&Value> = matches.iter().filter(|m| score(m) >= 0.95).collect();
        close.sort_by(|a, b| score(b).total_cmp(&score(a)));
        candidates.extend(close.into_iter().map(|m| of(m)));
    }
    candidates.push(text.to_string());
    let mut found: Vec<String> = Vec::new();
    for t in &candidates {
        let t = t.trim().trim_matches('-');
        // Letters from the "presentation forms" blocks come from broken PDF copies, often reversed.
        let broken = t.chars().any(|c| matches!(c, '\u{FB50}'..='\u{FDFF}' | '\u{FE70}'..='\u{FEFC}'));
        if !broken && t.chars().any(char::is_alphabetic) && !found.iter().any(|f| f == t) {
            found.push(t.to_string());
        }
    }
    if status != 200 || found.is_empty() {
        return Err("MyMemory has no translation".into());
    }
    Ok(found)
}

fn parse_deepl(body: &str) -> Result<Translation, String> {
    let v = json(body)?;
    match v["translations"][0]["text"].as_str() {
        Some(t) if !t.is_empty() => Ok(Translation { text: t.into(), provider: "DeepL", alternatives: vec![] }),
        _ => Err("DeepL has no translation".into()),
    }
}

fn parse_dictionaryapi(body: &str) -> Result<WordInfo, String> {
    let v = json(body)?;
    let mut w = WordInfo { provider: "dictionaryapi.dev", ..Default::default() };
    for e in v.as_array().into_iter().flatten() {
        for p in e["phonetics"].as_array().into_iter().flatten() {
            for (slot, name) in [(&mut w.ipa, "text"), (&mut w.audio, "audio")] {
                if slot.is_empty() {
                    *slot = p[name].as_str().unwrap_or("").to_string();
                }
            }
        }
        for m in e["meanings"].as_array().into_iter().flatten() {
            let pos = m["partOfSpeech"].as_str().unwrap_or("");
            for d in m["definitions"].as_array().into_iter().flatten().take(3) {
                w.defs.push((pos.into(), d["definition"].as_str().unwrap_or("").into()));
            }
        }
    }
    w.defs.truncate(10);
    if w.defs.is_empty() { Err("Not found online".into()) } else { Ok(w) }
}

fn parse_wiktionary(body: &str, lang: &str) -> Result<WordInfo, String> {
    let v = json(body)?;
    let mut w = WordInfo { provider: "Wiktionary", ..Default::default() };
    let name = lang::find(lang).map_or("", |l| l.name);
    let own = v[lang].as_array().into_iter().flatten();
    // Languages without a key of their own are listed under "other".
    let other = v["other"].as_array().into_iter().flatten().filter(|e| e["language"] == name);
    for e in own.chain(other) {
        let pos = e["partOfSpeech"].as_str().unwrap_or("").to_lowercase();
        for d in e["definitions"].as_array().into_iter().flatten().take(4) {
            let text = strip_html(d["definition"].as_str().unwrap_or(""));
            if !text.is_empty() {
                w.defs.push((pos.clone(), text));
            }
        }
    }
    w.defs.truncate(10);
    if w.defs.is_empty() { Err("Not found online".into()) } else { Ok(w) }
}

/// "plural of libro" → "libro"
fn base_form(gloss: &str) -> Option<String> {
    const KINDS: &[&str] = &["plural", "singular", "feminine", "masculine", "participle", "inflection", "form", "genitive", "dative",
        "accusative", "nominative", "imperative", "present", "past", "preterite", "indicative", "subjunctive", "gerund", "spelling"];
    let (kind, rest) = gloss.rsplit_once(" of ")?;
    let last = kind.rsplit([' ', '/']).next()?;
    let base = rest.trim_end_matches([':', '.', ';']).split([' ', '(', ',']).next()?;
    (KINDS.contains(&last) && !base.is_empty()).then(|| base.to_string())
}

/// Reads `{{audio|en|en-uk-house.ogg|a=UK}}` entries of one language.
fn parse_recordings(wikitext: &str, lang: &str) -> Vec<Recording> {
    let code = if lang == "zh" { "cmn" } else { lang };
    let mut out: Vec<Recording> = Vec::new();
    for part in wikitext.split("{{audio|").skip(1) {
        let Some((body, _)) = part.split_once("}}") else { continue };
        let f: Vec<&str> = body.split('|').map(str::trim).collect();
        if f.len() < 2 || f[0] != code {
            continue;
        }
        let place = f.iter().find_map(|x| x.strip_prefix("a=")).unwrap_or("").replace(['<', '>'], "");
        let accent = match place.split([',', ' ', '(']).next().unwrap_or("") {
            "US" | "GA" | "GenAm" => "US",
            "UK" | "RP" | "SSB" => "UK",
            _ if lang == "en" => continue, // regional ones would mislead learners
            _ => "",
        };
        if !out.iter().any(|r| r.accent == accent) {
            out.push(Recording { accent: accent.into(), file: f[1].into() });
        }
    }
    out
}

/// Reads `{{t+|es|casa|f}}` entries of one language, with the meaning each
/// table is headed by.
fn parse_table(wikitext: &str, to: &str) -> Vec<(String, String)> {
    let codes: &[&str] = match to {
        "zh" => &["cmn", "zh"],
        "fa" => &["fa", "fa-ira", "fa-cls"],
        other => lang::find(other).map_or(&[], |l| std::slice::from_ref(&l.code)),
    };
    let mut out = Vec::new();
    let mut sense = String::new();
    for part in wikitext.split("{{").skip(1) {
        let Some((body, _)) = part.split_once("}}") else { continue };
        let f: Vec<&str> = body.split('|').collect();
        match f[0].trim() {
            "trans-top" | "trans-top-also" | "trans-top-see" => {
                sense = f[1..].iter().find(|s| !s.contains('=')).map_or("", |s| s.trim()).replace(['[', ']'], "");
            }
            "checktrans-top" => sense = "?".into(), // unverified ones
            "t" | "t+" | "tt" | "tt+" if sense != "?" && f.len() > 2 && codes.contains(&f[1].trim()) => {
                let shown = f.iter().find_map(|x| x.strip_prefix("alt=")).unwrap_or(f[2]);
                // Stress marks help learners, but are not part of Russian spelling.
                let word = shown.replace(['[', ']'], "").replace(if to == "ru" { "\u{301}" } else { "[" }, "").trim().to_string();
                if !word.is_empty() && !word.contains('=') {
                    out.push((word, sense.clone()));
                }
            }
            _ => {}
        }
    }
    out
}

fn strip_html(s: &str) -> String {
    let mut out = String::new();
    let mut tag = false;
    for c in s.chars() {
        match c {
            '<' => tag = true,
            '>' if tag => tag = false,
            c if !tag => out.push(c),
            _ => {}
        }
    }
    let out = out.replace("&nbsp;", " ").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'").replace("&amp;", "&");
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_mymemory_replies() {
        let ok = r#"{"responseData":{"translatedText":"بيت"},"quotaFinished":false,"responseStatus":200}"#;
        assert_eq!(parse_mymemory(ok, false).unwrap(), ["بيت"]);
        let junk = r#"{"responseData":{"translatedText":"ﻼﻫﺍ"},"responseStatus":200,"matches":[{"match":1,"translation":"ﻼﻫﺍ"},
            {"match":0.99,"translation":"×××"},{"match":0.99,"translation":"مرحبًا"},{"match":0.6,"translation":"بعيد"}]}"#;
        assert_eq!(parse_mymemory(junk, false).unwrap(), ["مرحبًا"]);
        let quota = r#"{"responseData":{"translatedText":"MYMEMORY WARNING: YOU USED ALL AVAILABLE FREE TRANSLATIONS"},"responseStatus":429}"#;
        assert!(parse_mymemory(quota, false).unwrap_err().contains("limit"));
        let bad = r#"{"responseData":{"translatedText":"INVALID LANGUAGE PAIR"},"responseStatus":"403"}"#;
        assert!(parse_mymemory(bad, false).is_err());
        assert!(parse_mymemory("<html>502</html>", false).is_err());
    }

    #[test]
    fn reads_translation_tables() {
        let t = "{{trans-top|human abode}}\n* Spanish: {{tt+|es|casa|f}}\n* Chinese: {{t+|cmn|[[房子]]|tr=fángzi}}\n{{trans-bottom}}\n\
                 {{trans-top|to shelter}} {{t|es|albergar}} {{checktrans-top}} {{t|es|mal}}";
        let own = |a: &str, b: &str| (a.to_string(), b.to_string());
        assert_eq!(parse_table(t, "es"), [own("casa", "human abode"), own("albergar", "to shelter")]);
        assert_eq!(parse_table(t, "zh"), [own("房子", "human abode")]);
        assert_eq!(base_form("plural of libro").as_deref(), Some("libro"));
        assert_eq!(base_form("first-person singular present indicative of comer").as_deref(), Some("comer"));
        assert_eq!(base_form("a kind of tree"), None);
    }

    #[test]
    fn reads_recordings() {
        let t = "{{audio|en|en-us-house-noun.ogg|a=US}} {{audio|en|En-uk-house.ogg|a=UK}} {{audio|en|x.ogg|a=CA}} {{audio|en|y.ogg|a=US}} \
                 {{audio|de|De-Haus.ogg}} {{audio|de|De-Haus2.ogg|a=<<Germany>> (<<Berlin>>)}}";
        let files = |l: &str| parse_recordings(t, l).into_iter().map(|r| format!("{} {}", r.accent, r.file)).collect::<Vec<_>>();
        assert_eq!(files("en"), ["US en-us-house-noun.ogg", "UK En-uk-house.ogg"]);
        assert_eq!(files("de"), [" De-Haus.ogg"]);
        assert!(files("ar").is_empty());
    }

    /// Run with: cargo test live_sound -- --ignored --nocapture
    #[test]
    #[ignore = "needs the internet"]
    fn live_sound() {
        let o = Online::new();
        for (l, w) in [("en", "schedule"), ("de", "Haus"), ("fr", "maison"), ("ar", "كتاب")] {
            let r = o.recordings(w, l).unwrap();
            println!("{l} {w}: {r:?} {:?}", r.first().map(|r| o.recording_audio(&r.file).map(|b| b.len())));
        }
        for (l, t) in [("ar", "أهلا وسهلا بكم في القاهرة"), ("en", "The schedule was changed."), ("zh", "火车站在哪里？")] {
            println!("google {l}: {:?}", o.google_voice(t, l, true).map(|b| b.len()));
        }
        println!("tr book {:?}", o.word_translation("book", "en", "tr"));
        println!("de Haus {:?}", o.word_translation("Haus", "de", "ar"));
    }

    #[test]
    fn prefers_exact_matches_for_words() {
        let house = r#"{"responseData":{"translatedText":"المبلغ"},"responseStatus":200,"matches":[
            {"match":0.99,"quality":74,"created-by":"X","translation":"المبلغ"},
            {"match":1,"quality":0,"created-by":"X","translation":"بيت"}]}"#;
        assert_eq!(parse_mymemory(house, false).unwrap(), ["بيت", "المبلغ"]);
    }

    #[test]
    fn prefers_machine_translation_for_sentences() {
        let hindi = r#"{"responseData":{"translatedText":"Bharthana Ka time"},"responseStatus":200,"matches":[
            {"match":0.98,"quality":"0","created-by":"X","translation":"Bharthana Ka time"},
            {"match":0.85,"quality":70,"created-by":"MT!","translation":"रेलवे स्टेशन कहाँ है?"}]}"#;
        assert_eq!(parse_mymemory(hindi, true).unwrap()[0], "रेलवे स्टेशन कहाँ है?");
        let chickens = r#"{"responseData":{"translatedText":"Ada tiga ayam"},"responseStatus":200,"matches":[
            {"match":1,"quality":"0","created-by":"X","translation":"Ada tiga ayam"}]}"#;
        assert_eq!(parse_mymemory(chickens, true).unwrap_err(), UNRELIABLE);
        assert!(is_sentence("Where is the station?") && is_sentence("火车站在哪里？") && !is_sentence("thank you"));
    }

    #[test]
    fn reads_deepl_replies() {
        assert_eq!(parse_deepl(r#"{"translations":[{"text":"Bonjour"}]}"#).unwrap().text, "Bonjour");
        assert!(parse_deepl(r#"{"message":"x"}"#).is_err());
    }

    #[test]
    fn reads_word_replies() {
        let b = r#"[{"phonetics":[{"audio":""},{"text":"/x/","audio":"https://a/b.mp3"}],"meanings":[{"partOfSpeech":"noun","definitions":[{"definition":"A thing."}]}]}]"#;
        let w = parse_dictionaryapi(b).unwrap();
        assert_eq!((w.ipa.as_str(), w.audio.as_str(), w.defs.len()), ("/x/", "https://a/b.mp3", 1));
        let b = r#"{"fr":[{"partOfSpeech":"Noun","definitions":[{"definition":"<b>house</b> &amp; home"}]}]}"#;
        assert_eq!(parse_wiktionary(b, "fr").unwrap().defs[0], ("noun".into(), "house & home".into()));
        assert!(parse_wiktionary(b, "ar").is_err());
    }

    #[test]
    fn chunks_keep_the_whole_text() {
        let t = "جملة أولى طويلة قليلا. جملة ثانية! ".repeat(40);
        let c = chunks(&t, MYMEMORY_BYTES);
        assert!(c.len() > 1 && c.iter().all(|x| x.len() <= MYMEMORY_BYTES));
        assert_eq!(c.concat(), t);
        assert_eq!(chunks(&"a".repeat(1000), 480).concat().len(), 1000);
    }

    #[test]
    fn encodes_words() {
        assert_eq!(encode("thank you/é"), "thank%20you%2F%C3%A9");
    }

    /// Asks the real service. Run with: cargo test -- --ignored --nocapture
    #[test]
    #[ignore = "needs the internet"]
    fn live_words() {
        let o = Online::new();
        for (from, to, w) in [
            ("en", "ar", "house"), ("en", "es", "house"), ("en", "de", "freedom"), ("en", "ru", "water"), ("en", "zh", "friend"),
            ("en", "tr", "book"), ("en", "hi", "water"), ("en", "id", "house"), ("de", "ar", "Haus"), ("es", "ar", "libro"),
            ("ru", "en", "дом"), ("ja", "en", "水"), ("zh", "en", "学校"), ("ko", "en", "친구"), ("it", "en", "libertà"), ("tr", "ar", "okul"), ("es", "en", "libros"),
            ("ar", "es", "كتاب"), ("hi", "en", "पानी"), ("ur", "en", "گھر"), ("fa", "ar", "کتاب"), ("pl", "en", "dom"), ("nl", "en", "huis"), ("pt", "en", "água"),
        ] {
            std::thread::sleep(Duration::from_millis(1100));
            let t = o.word_translation(w, from, to).map(|t| t.items.into_iter().take(5).collect::<Vec<_>>());
            println!("{from}>{to} {w}: {t:?}");
        }
    }
}
