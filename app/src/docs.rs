//! Reads Word, PDF and text files, and writes translated Word files.
use quick_xml::events::{BytesEnd, BytesStart, BytesText, Event};
use quick_xml::{Reader, Writer};
use std::collections::HashMap;
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};
use zip::write::SimpleFileOptions;
use zip::{ZipArchive, ZipWriter};

/// Refuse to unpack parts beyond this size (damaged or hostile files).
const MAX_PART: u64 = 200 << 20;

pub struct Doc {
    pub path: PathBuf,
    pub paragraphs: Vec<String>,
    word: bool,
}

pub fn open(path: &Path) -> Result<Doc, String> {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
    let read = || std::fs::read(path).map_err(|e| format!("The file could not be read: {e}"));
    let (paragraphs, word) = match ext.as_str() {
        "docx" => (docx_text(&read()?)?, true),
        "pdf" => (pdf_text(path)?, false),
        "txt" | "md" => (paragraphs(&String::from_utf8_lossy(&read()?)), false),
        "doc" => return Err("This is the old .doc format. Open it in Word, save it as .docx, and drop that file here.".into()),
        _ => return Err("Only PDF, Word (.docx) and text files can be translated.".into()),
    };
    if !paragraphs.iter().any(|p| p.chars().any(char::is_alphabetic)) {
        return Err(if ext == "pdf" {
            "This PDF has no readable text. It is probably a scan, and scanned pages are not supported yet.".into()
        } else {
            "No text was found in this file.".into()
        });
    }
    Ok(Doc { path: path.to_path_buf(), paragraphs, word })
}

impl Doc {
    /// Saves the translation beside the original, never over an existing file.
    pub fn save(&self, translated: &[String], to: &str) -> Result<PathBuf, String> {
        if translated.len() != self.paragraphs.len() {
            return Err("The translation is incomplete.".into());
        }
        let bytes = if self.word {
            let original = std::fs::read(&self.path).map_err(|e| format!("The original could not be read again: {e}"))?;
            docx_translate(&original, &self.paragraphs, translated, crate::lang::is_rtl(to))?
        } else {
            docx_new(translated, crate::lang::is_rtl(to))?
        };
        let stem = self.path.file_stem().and_then(|s| s.to_str()).unwrap_or("document");
        for n in 1..1000 {
            let name = if n == 1 { format!("{stem}.{to}.docx") } else { format!("{stem}.{to} ({n}).docx") };
            let target = self.path.with_file_name(name);
            match std::fs::OpenOptions::new().write(true).create_new(true).open(&target) {
                Ok(mut f) => {
                    f.write_all(&bytes).map_err(|e| format!("The translation could not be saved: {e}"))?;
                    return Ok(target);
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(format!("The translation could not be saved: {e}")),
            }
        }
        Err("Too many copies of this translation already exist.".into())
    }
}

// ---- Word ------------------------------------------------------------------

/// Just enough of an XML tree to edit paragraphs and write everything else back untouched.
enum Node {
    Elem(BytesStart<'static>, Vec<Node>),
    Other(Event<'static>),
}

fn parse(xml: &[u8]) -> Result<Vec<Node>, String> {
    let bad = |_| "This Word file is damaged.".to_string();
    let mut r = Reader::from_reader(xml);
    let mut stack: Vec<(BytesStart<'static>, Vec<Node>)> = Vec::new();
    let mut top = Vec::new();
    let mut buf = Vec::new();
    loop {
        let node = match r.read_event_into(&mut buf).map_err(bad)? {
            Event::Eof if stack.is_empty() => return Ok(top),
            Event::Eof => return Err("This Word file is damaged.".into()),
            Event::Start(s) => {
                if stack.len() > 400 {
                    return Err("This Word file is nested too deeply.".into());
                }
                stack.push((s.into_owned(), Vec::new()));
                continue;
            }
            Event::End(_) => {
                let (s, kids) = stack.pop().ok_or("This Word file is damaged.")?;
                Node::Elem(s, kids)
            }
            Event::Empty(s) => Node::Elem(s.into_owned(), Vec::new()),
            e => Node::Other(e.into_owned()),
        };
        stack.last_mut().map_or(&mut top, |(_, k)| k).push(node);
        buf.clear();
    }
}

fn write_nodes<W: Write>(w: &mut Writer<W>, nodes: Vec<Node>) -> std::io::Result<()> {
    for n in nodes {
        match n {
            Node::Elem(s, kids) if kids.is_empty() => w.write_event(Event::Empty(s))?,
            Node::Elem(s, kids) => {
                let name = s.name().as_ref().to_string();
                w.write_event(Event::Start(s))?;
                write_nodes(w, kids)?;
                w.write_event(Event::End(BytesEnd::new(name)))?;
            }
            Node::Other(e) => w.write_event(e)?,
        }
    }
    Ok(())
}

fn elem(name: &str, val: Option<&str>) -> Node {
    let mut s = BytesStart::new(name.to_string());
    if let Some(v) = val {
        s.push_attribute(("w:val", v));
    }
    Node::Elem(s, Vec::new())
}

fn is(n: &Node, name: &str) -> bool {
    matches!(n, Node::Elem(s, _) if s.name().as_ref() == name)
}

/// Text of a `w:t` element, with `&amp;`-style references resolved.
fn text_of(kids: &[Node]) -> String {
    let mut out = String::new();
    for k in kids {
        match k {
            Node::Other(Event::Text(t)) => out.push_str(t),
            Node::Other(Event::CData(t)) => out.push_str(t),
            Node::Other(Event::GeneralRef(r)) => match &**r {
                "amp" => out.push('&'),
                "lt" => out.push('<'),
                "gt" => out.push('>'),
                "quot" => out.push('"'),
                "apos" => out.push('\''),
                n => {
                    let code = n.strip_prefix("#x").map(|h| u32::from_str_radix(h, 16)).or_else(|| n.strip_prefix('#').map(str::parse));
                    out.extend(code.and_then(Result::ok).and_then(char::from_u32));
                }
            },
            _ => {}
        }
    }
    out
}

/// Walks a paragraph's own text. Tabs, line breaks and drawings split it into
/// separately translated segments, so columns and layout stay in place. Nested
/// paragraphs (text boxes) are left to the caller.
struct Segments<'a> {
    current: Vec<&'a mut Vec<Node>>,
    done: Vec<Vec<&'a mut Vec<Node>>>,
}

impl<'a> Segments<'a> {
    fn cut(&mut self) {
        if !self.current.is_empty() {
            self.done.push(std::mem::take(&mut self.current));
        }
    }

    fn walk(&mut self, nodes: &'a mut [Node], nested: &mut Vec<&'a mut Node>) {
        for n in nodes {
            let name = match n {
                Node::Elem(s, _) => s.name().as_ref().to_string(),
                _ => continue,
            };
            match name.as_str() {
                "w:t" => {
                    if let Node::Elem(_, kids) = n {
                        self.current.push(kids);
                    }
                }
                "w:tab" | "w:br" | "w:cr" => self.cut(),
                "w:drawing" | "w:pict" | "w:object" | "mc:AlternateContent" => {
                    self.cut();
                    nested.push(n);
                }
                // Field instructions, deleted text and formatting hold nothing to translate.
                "w:pPr" | "w:rPr" | "w:del" | "w:instrText" => {}
                _ => {
                    if let Node::Elem(_, kids) = n {
                        self.walk(kids, nested);
                    }
                }
            }
        }
    }
}

/// Calls `f` with every segment's text, in order. When `f` returns a
/// replacement it is written back into the segment.
fn each_segment(nodes: &mut [Node], f: &mut dyn FnMut(String) -> Option<String>) {
    for n in nodes {
        let para = is(n, "w:p");
        let Node::Elem(_, kids) = n else { continue };
        if !para {
            each_segment(kids, f);
            continue;
        }
        let mut seg = Segments { current: vec![], done: vec![] };
        let mut nested = Vec::new();
        seg.walk(kids, &mut nested);
        seg.cut();
        for parts in seg.done {
            let texts: Vec<String> = parts.iter().map(|k| text_of(k)).collect();
            let all = texts.concat();
            if all.trim().is_empty() {
                continue;
            }
            if let Some(new) = f(all.clone()) {
                // Word order changes in translation, so the whole sentence takes
                // the formatting of the run that held most of the text.
                let main = (0..texts.len()).max_by_key(|&i| (texts[i].chars().count(), usize::MAX - i)).unwrap_or(0);
                let lead = &all[..all.len() - all.trim_start().len()];
                let tail = &all[all.trim_end().len()..];
                for (i, kids) in parts.into_iter().enumerate() {
                    kids.clear();
                    let t = if i == main { format!("{lead}{}{tail}", new.trim()) } else { String::new() };
                    kids.push(Node::Other(Event::Text(BytesText::new(&t).into_owned())));
                }
            }
        }
        for n in nested {
            each_segment(std::slice::from_mut(n), f);
        }
    }
}

/// Elements that must follow `w:bidi`, `w:rtl` and `w:bidiVisual` in Word's schema.
const AFTER_BIDI: &[&str] = &[
    "w:adjustRightInd", "w:snapToGrid", "w:spacing", "w:ind", "w:contextualSpacing", "w:mirrorIndents",
    "w:suppressOverlap", "w:jc", "w:textDirection", "w:textAlignment", "w:textboxTightWrap", "w:outlineLvl", "w:divId",
    "w:cnfStyle", "w:rPr", "w:sectPr", "w:pPrChange",
];
const AFTER_RTL: &[&str] = &["w:cs", "w:em", "w:lang", "w:eastAsianLayout", "w:specVanish", "w:oMath", "w:rPrChange"];
const AFTER_VISUAL: &[&str] = &[
    "w:tblStyleRowBandSize", "w:tblStyleColBandSize", "w:tblW", "w:jc", "w:tblCellSpacing", "w:tblInd", "w:tblBorders",
    "w:shd", "w:tblLayout", "w:tblCellMar", "w:tblLook", "w:tblCaption", "w:tblDescription", "w:tblPrChange",
];

fn set_flag(kids: &mut Vec<Node>, props: &str, flag: &str, after: &[&str], on: bool) {
    if !kids.first().is_some_and(|k| is(k, props)) {
        kids.insert(0, elem(props, None));
    }
    if let Node::Elem(_, p) = &mut kids[0] {
        p.retain(|k| !is(k, flag));
        let at = p.iter().position(|k| after.iter().any(|a| is(k, a))).unwrap_or(p.len());
        p.insert(at, elem(flag, Some(if on { "1" } else { "0" })));
    }
}

fn set_direction(nodes: &mut [Node], rtl: bool) {
    for n in nodes {
        let (p, r, t) = (is(n, "w:p"), is(n, "w:r"), is(n, "w:tbl"));
        if let Node::Elem(_, kids) = n {
            set_direction(kids, rtl);
            if p {
                set_flag(kids, "w:pPr", "w:bidi", AFTER_BIDI, rtl);
            } else if r && kids.iter().any(|k| is(k, "w:t")) {
                set_flag(kids, "w:rPr", "w:rtl", AFTER_RTL, rtl);
            } else if t {
                set_flag(kids, "w:tblPr", "w:bidiVisual", AFTER_VISUAL, rtl);
            }
        }
    }
}

fn is_text_part(name: &str) -> bool {
    let Some(f) = name.strip_prefix("word/") else { return false };
    f == "document.xml"
        || f == "footnotes.xml"
        || f == "endnotes.xml"
        || ((f.starts_with("header") || f.starts_with("footer")) && f.ends_with(".xml"))
}

fn part<R: Read>(f: R) -> Result<Vec<u8>, String> {
    let mut v = Vec::new();
    f.take(MAX_PART + 1).read_to_end(&mut v).map_err(|_| "This Word file is damaged.")?;
    if v.len() as u64 > MAX_PART { Err("This Word file is too large.".into()) } else { Ok(v) }
}

fn archive(bytes: &[u8]) -> Result<ZipArchive<Cursor<&[u8]>>, String> {
    let a = ZipArchive::new(Cursor::new(bytes)).map_err(|_| "This is not a readable Word file. It may be damaged or password-protected.")?;
    if a.index_for_name("word/document.xml").is_none() {
        return Err("This is not a readable Word file.".into());
    }
    Ok(a)
}

fn docx_text(bytes: &[u8]) -> Result<Vec<String>, String> {
    let mut zip = archive(bytes)?;
    let mut out = Vec::new();
    for i in 0..zip.len() {
        let f = zip.by_index(i).map_err(|_| "This Word file is damaged.")?;
        let name = f.name().map_err(|_| "This Word file is damaged.")?.into_owned();
        if is_text_part(&name) {
            let mut tree = parse(&part(f)?)?;
            each_segment(&mut tree, &mut |t| {
                out.push(t);
                None
            });
        }
    }
    Ok(out)
}

fn docx_translate(bytes: &[u8], from: &[String], to: &[String], rtl: bool) -> Result<Vec<u8>, String> {
    let mut zip = archive(bytes)?;
    let mut out = ZipWriter::new(Cursor::new(Vec::new()));
    let mut next = 0;
    let mut changed = false;
    for i in 0..zip.len() {
        let f = zip.by_index_raw(i).map_err(|_| "This Word file is damaged.")?;
        let name = f.name().map_err(|_| "This Word file is damaged.")?.into_owned();
        if !is_text_part(&name) {
            out.raw_copy_file(f).map_err(|e| e.to_string())?;
            continue;
        }
        drop(f);
        let mut tree = parse(&part(zip.by_index(i).map_err(|_| "This Word file is damaged.")?)?)?;
        each_segment(&mut tree, &mut |t| {
            changed |= from.get(next) != Some(&t);
            next += 1;
            to.get(next - 1).cloned()
        });
        set_direction(&mut tree, rtl);
        let mut w = Writer::new(Vec::new());
        write_nodes(&mut w, tree).map_err(|e| e.to_string())?;
        out.start_file(&name, SimpleFileOptions::default()).map_err(|e| e.to_string())?;
        out.write_all(&w.into_inner()).map_err(|e| e.to_string())?;
    }
    if changed || next != from.len() {
        return Err("The original file changed while it was being translated. Drop it again.".into());
    }
    Ok(out.finish().map_err(|e| e.to_string())?.into_inner())
}

/// A plain Word document, one paragraph per entry.
fn docx_new(paragraphs: &[String], rtl: bool) -> Result<Vec<u8>, String> {
    const HEAD: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#;
    let flag = u8::from(rtl);
    let mut body = String::new();
    for p in paragraphs {
        let text = quick_xml::escape::escape(p.as_str());
        body.push_str(&format!(
            r#"<w:p><w:pPr><w:bidi w:val="{flag}"/><w:spacing w:after="160" w:line="276" w:lineRule="auto"/></w:pPr><w:r><w:rPr><w:rFonts w:ascii="Calibri" w:hAnsi="Calibri" w:cs="Arial"/><w:sz w:val="22"/><w:szCs w:val="26"/><w:rtl w:val="{flag}"/></w:rPr><w:t xml:space="preserve">{text}</w:t></w:r></w:p>"#
        ));
    }
    let files = [
        ("[Content_Types].xml", format!(r#"{HEAD}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#)),
        ("_rels/.rels", format!(r#"{HEAD}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#)),
        ("word/document.xml", format!(r#"{HEAD}<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>{body}<w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1134" w:right="1134" w:bottom="1134" w:left="1134" w:header="567" w:footer="567" w:gutter="0"/></w:sectPr></w:body></w:document>"#)),
    ];
    let mut z = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, text) in files {
        z.start_file(name, SimpleFileOptions::default()).map_err(|e| e.to_string())?;
        z.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
    }
    Ok(z.finish().map_err(|e| e.to_string())?.into_inner())
}

// ---- PDF -------------------------------------------------------------------

pub const PDF_WORKER: &str = "--extract-pdf";

/// PDF files are parsed in a separate process, so a malformed one can crash
/// only that process and never the app.
fn pdf_text(path: &Path) -> Result<Vec<String>, String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let out = std::process::Command::new(exe)
        .arg(PDF_WORKER)
        .arg(path)
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err("This PDF could not be read. It may be damaged or password-protected.".into());
    }
    serde_json::from_slice(&out.stdout).map_err(|_| "This PDF could not be read.".into())
}

/// Body of the separate process: prints the paragraphs as JSON.
pub fn pdf_worker(path: &Path) -> i32 {
    match crate::pdf::paragraphs(path) {
        Ok(p) => i32::from(std::io::stdout().write_all(serde_json::to_string(&p).unwrap_or_default().as_bytes()).is_err()),
        Err(_) => 1,
    }
}

/// Splits plain text at blank lines and joins the lines between them.
fn paragraphs(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut open = false;
    for line in text.lines() {
        let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if line.is_empty() {
            open = false;
            continue;
        }
        match out.last_mut() {
            Some(last) if open && !starts_item(&line) => join_line(last, &line),
            _ => out.push(line),
        }
        open = true;
    }
    out
}

pub fn starts_item(line: &str) -> bool {
    line.starts_with(['•', '▪', '●', '◦', '–', '*']) || line.starts_with("- ")
}

/// Continues a paragraph, mending a word broken at the line end ("trans-" + "lation").
pub fn join_line(paragraph: &mut String, line: &str) {
    if paragraph.ends_with('-') && line.starts_with(char::is_lowercase) {
        paragraph.pop();
    } else {
        paragraph.push(' ');
    }
    paragraph.push_str(line);
}

/// Counts how often each language appears, to label a whole document.
pub fn main_language(paragraphs: &[String], detect: impl Fn(&str) -> &'static str) -> &'static str {
    let mut votes: HashMap<&'static str, usize> = HashMap::new();
    for p in paragraphs.iter().filter(|p| p.split(' ').count() > 3).take(60) {
        *votes.entry(detect(p)).or_default() += p.len();
    }
    votes.into_iter().max_by_key(|v| v.1).map_or_else(|| detect(&paragraphs.join(" ")), |v| v.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const BODY: &str = r#"<?xml version="1.0"?><w:document xmlns:w="w" xmlns:mc="m"><w:body><w:p><w:pPr><w:pStyle w:val="Heading1"/><w:jc w:val="center"/></w:pPr><w:r><w:t>Terms &amp; </w:t></w:r><w:r><w:rPr><w:b/><w:lang w:val="en"/></w:rPr><w:t>conditions of use</w:t></w:r></w:p><w:tbl><w:tblPr><w:tblStyle w:val="Grid"/><w:tblW w:w="0"/></w:tblPr><w:tr><w:tc><w:p><w:r><w:t>Name</w:t><w:tab/><w:t>Date</w:t></w:r></w:p></w:tc></w:tr></w:tbl><w:p><w:r><w:instrText>PAGE</w:instrText><w:drawing id="7"><w:txbxContent><w:p><w:r><w:t>In a box</w:t></w:r></w:p></w:txbxContent></w:drawing></w:r></w:p></w:body></w:document>"#;

    fn sample() -> Vec<u8> {
        let mut z = ZipWriter::new(Cursor::new(Vec::new()));
        for (n, b) in [("word/document.xml", BODY.as_bytes()), ("word/media/image1.png", b"\x89PNG-data")] {
            z.start_file(n, SimpleFileOptions::default()).unwrap();
            z.write_all(b).unwrap();
        }
        z.finish().unwrap().into_inner()
    }

    fn read_part(docx: &[u8], name: &str) -> Vec<u8> {
        part(archive(docx).unwrap().by_name(name).unwrap()).unwrap()
    }

    #[test]
    fn word_round_trip_keeps_structure() {
        let doc = sample();
        let text = docx_text(&doc).unwrap();
        assert_eq!(text, ["Terms & conditions of use", "Name", "Date", "In a box"]);
        let ar: Vec<String> = ["الشروط <و> الأحكام", "الاسم", "التاريخ", "في مربع"].map(String::from).to_vec();
        let new = docx_translate(&doc, &text, &ar, true).unwrap();
        assert_eq!(docx_text(&new).unwrap(), ar);
        assert_eq!(read_part(&new, "word/media/image1.png"), b"\x89PNG-data");
        let xml = String::from_utf8(read_part(&new, "word/document.xml")).unwrap();
        assert!(xml.contains(r#"<w:pStyle w:val="Heading1"/><w:bidi w:val="1"/><w:jc w:val="center"/>"#), "{xml}");
        assert!(xml.contains(r#"<w:b/><w:rtl w:val="1"/><w:lang w:val="en"/>"#), "{xml}");
        assert!(xml.contains(r#"<w:tblStyle w:val="Grid"/><w:bidiVisual w:val="1"/><w:tblW w:w="0"/>"#), "{xml}");
        assert!(xml.contains("<w:instrText>PAGE</w:instrText>") && xml.contains(r#"<w:drawing id="7">"#));
    }

    #[test]
    fn detects_a_changed_original() {
        let doc = sample();
        let stale = vec!["Something else".to_string(); 4];
        assert!(docx_translate(&doc, &stale, &stale, false).is_err());
    }

    #[test]
    fn new_document_is_readable() {
        let p = vec!["مرحبا & أهلا".to_string(), "سطر ثان".to_string()];
        assert_eq!(docx_text(&docx_new(&p, true).unwrap()).unwrap(), p);
    }

    #[test]
    fn saving_never_overwrites() {
        let dir = std::env::temp_dir().join(format!("lingoverto-docs-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.docx");
        std::fs::write(&path, sample()).unwrap();
        let doc = open(&path).unwrap();
        let t = doc.paragraphs.clone();
        let (one, two) = (doc.save(&t, "fr").unwrap(), doc.save(&t, "fr").unwrap());
        assert_ne!(one, two);
        assert_eq!(std::fs::read(&path).unwrap(), sample());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn rejects_other_files() {
        assert!(open(Path::new("x.exe")).is_err());
        assert!(open(Path::new("x.doc")).err().unwrap().contains(".docx"));
        assert!(docx_text(b"not a zip").is_err());
    }

    #[test]
    fn rebuilds_paragraphs() {
        let p = paragraphs("This is a trans-\nlation of the\ntext.\n\n\nSecond one.\n• item a\n• item b");
        assert_eq!(p, ["This is a translation of the text.", "Second one.", "• item a", "• item b"]);
    }
}
