//! Rebuilds readable paragraphs from a PDF.
//!
//! A PDF stores letters at positions, not text. Arabic in particular is often
//! stored from left to right in pre-shaped letters. So the reading order, the
//! spaces and the paragraphs are worked out here from where each letter stands.
use crate::docs::{join_line, starts_item};
use pdf_extract::{output_doc, Document, MediaBox, OutputDev, OutputError, Transform};
use std::path::Path;

#[derive(Clone, Debug)]
struct Glyph {
    x0: f64,
    x1: f64,
    /// Grows downwards.
    y: f64,
    size: f64,
    text: String,
}

#[derive(Debug)]
struct Line {
    x0: f64,
    x1: f64,
    y: f64,
    size: f64,
    text: String,
    /// One of several pieces on the same height, such as table cells.
    cell: bool,
}

#[derive(Default)]
struct Collector {
    pages: Vec<Vec<Glyph>>,
}

impl OutputDev for Collector {
    fn begin_page(&mut self, _: u32, _: &MediaBox, _: Option<(f64, f64, f64, f64)>) -> Result<(), OutputError> {
        self.pages.push(Vec::new());
        Ok(())
    }
    fn output_character(&mut self, t: &Transform, width: f64, _: f64, font_size: f64, text: &str) -> Result<(), OutputError> {
        let size = ((t.m11 * t.m22 - t.m12 * t.m21).abs()).sqrt() * font_size.abs();
        if let (Some(page), true) = (self.pages.last_mut(), size > 0.0 && size.is_finite()) {
            let x0 = t.m31;
            page.push(Glyph { x0, x1: x0 + width.max(0.0) * size, y: -t.m32, size, text: norm::unshape(text) });
        }
        Ok(())
    }
    fn end_page(&mut self) -> Result<(), OutputError> {
        Ok(())
    }
    fn begin_word(&mut self) -> Result<(), OutputError> {
        Ok(())
    }
    fn end_word(&mut self) -> Result<(), OutputError> {
        Ok(())
    }
    fn end_line(&mut self) -> Result<(), OutputError> {
        Ok(())
    }
}

pub fn paragraphs(path: &Path) -> Result<Vec<String>, String> {
    let mut doc = Document::load(path).map_err(|e| e.to_string())?;
    if doc.is_encrypted() {
        doc.decrypt("").map_err(|e| e.to_string())?;
    }
    let mut c = Collector::default();
    output_doc(&doc, &mut c).map_err(|e| e.to_string())?;
    let mut out: Vec<String> = Vec::new();
    for page in c.pages {
        let mut new = join(&lines(page));
        // A sentence that runs over the page break continues with a small letter.
        if let (Some(last), Some(first)) = (out.last_mut(), new.first()) {
            if !ends_sentence(last) && first.starts_with(char::is_lowercase) {
                join_line(last, first);
                new.remove(0);
            }
        }
        out.extend(new);
    }
    Ok(out)
}

/// Groups letters into lines. The order in the file is kept between lines, so
/// that columns, which are written one after the other, stay apart.
fn lines(glyphs: Vec<Glyph>) -> Vec<Line> {
    let mut rows: Vec<Vec<Glyph>> = Vec::new();
    for g in glyphs {
        match rows.last_mut() {
            Some(row) if (row[0].y - g.y).abs() < 0.5 * row[0].size.max(g.size) => row.push(g),
            _ => rows.push(vec![g]),
        }
    }
    let mut out = Vec::new();
    for row in rows {
        let pieces = split_cells(row);
        let cell = pieces.len() > 1;
        let rtl = pieces.iter().flatten().map(|g| direction(&g.text)).sum::<i32>() > 0;
        let mut found: Vec<Line> = pieces
            .into_iter()
            .map(|p| Line {
                x0: p[0].x0,
                x1: p.iter().map(|g| g.x1).fold(f64::MIN, f64::max),
                y: p[0].y,
                size: p.iter().map(|g| g.size).fold(0.0, f64::max),
                text: read(&p),
                cell,
            })
            .filter(|l| !l.text.is_empty())
            .collect();
        if rtl {
            found.reverse();
        }
        out.extend(found);
    }
    out
}

/// Sorts a row from left to right and cuts it at gaps too wide to be spaces.
fn split_cells(mut row: Vec<Glyph>) -> Vec<Vec<Glyph>> {
    row.sort_by(|a, b| a.x0.total_cmp(&b.x0));
    let mut out: Vec<Vec<Glyph>> = Vec::new();
    let mut end = f64::MIN;
    for g in row {
        // Blank letters must not bridge the gap between two cells.
        if g.text.trim().is_empty() {
            if let Some(piece) = out.last_mut() {
                if g.x0 < end + 2.0 * g.size {
                    piece.push(g);
                }
            }
            continue;
        }
        if out.is_empty() || g.x0 > end + 2.0 * g.size {
            out.push(Vec::new());
        }
        end = end.max(g.x1);
        out.last_mut().unwrap().push(g);
    }
    out
}

/// +1 for a right-to-left letter, -1 for a left-to-right one, 0 for the rest.
fn direction(s: &str) -> i32 {
    match s.chars().find(|c| c.is_alphabetic()) {
        Some(c) if norm::is_arabic(c) => 1,
        Some(_) => -1,
        None => 0,
    }
}

/// Reads one piece, sorted from left to right, in its proper direction.
fn read(glyphs: &[Glyph]) -> String {
    // Word draws some spaces underneath a letter; those separate nothing.
    let covered = |s: &Glyph| {
        let slack = 0.05 * s.size;
        glyphs.iter().any(|g| !g.text.trim().is_empty() && g.x0 < s.x0 + slack && s.x1 - slack < g.x1)
    };
    let mut units: Vec<String> = Vec::new();
    let mut end = f64::MAX;
    for g in glyphs {
        let mark = !g.text.is_empty() && g.text.chars().all(norm::is_mark);
        if g.x0 > end + 0.18 * g.size && !mark && units.last().is_some_and(|u| u != " ") {
            units.push(" ".into());
        }
        if g.text.trim().is_empty() {
            if covered(g) {
                continue;
            }
            if units.last().is_some_and(|u| u != " ") {
                units.push(" ".into());
            }
        } else if mark && units.last().is_some_and(|u| u != " ") {
            units.last_mut().unwrap().push_str(&g.text); // vowel sign: stays with its letter
        } else {
            units.push(g.text.clone());
        }
        end = if end == f64::MAX { g.x1 } else { end.max(g.x1) };
    }
    let rtl_line = units.iter().map(|u| direction(u)).sum::<i32>() > 0;

    // Give digits, signs and spaces the direction of their surroundings.
    let class: Vec<i32> = units
        .iter()
        .map(|u| if u.chars().any(|c| c.is_ascii_digit() || matches!(c, '٠'..='٩')) { -1 } else { direction(u) })
        .collect();
    let base = if rtl_line { 1 } else { -1 };
    let around = |i: usize| {
        let before = class[..i].iter().rev().find(|c| **c != 0);
        let after = class[i..].iter().find(|c| **c != 0);
        if before.is_some() && before == after { *before.unwrap() } else { base }
    };
    let dir: Vec<i32> = (0..units.len()).map(|i| if class[i] != 0 { class[i] } else { around(i) }).collect();

    let mut runs: Vec<(i32, Vec<String>)> = Vec::new();
    for (u, d) in units.into_iter().zip(dir) {
        match runs.last_mut() {
            Some((rd, r)) if *rd == d => r.push(u),
            _ => runs.push((d, vec![u])),
        }
    }
    if rtl_line {
        runs.reverse();
    }
    let mut text = String::new();
    for (d, mut r) in runs {
        if d > 0 {
            r.reverse();
            for u in &mut r {
                *u = u.chars().map(mirror).collect();
            }
        }
        text.extend(r);
    }
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Brackets are stored as drawn, so they face the other way in Arabic.
fn mirror(c: char) -> char {
    match c {
        '(' => ')',
        ')' => '(',
        '[' => ']',
        ']' => '[',
        '{' => '}',
        '}' => '{',
        '«' => '»',
        '»' => '«',
        c => c,
    }
}

fn ends_sentence(s: &str) -> bool {
    s.trim_end_matches(['"', '”', '»', ')', '\'']).ends_with(['.', '!', '?', '؟', ':', '؛', '…'])
}

/// Joins lines into paragraphs by spacing, letter size and line length.
fn join(lines: &[Line]) -> Vec<String> {
    let mut leading: Vec<f64> = lines
        .windows(2)
        .filter(|w| !w[0].cell && !w[1].cell && w[1].y > w[0].y)
        .map(|w| (w[1].y - w[0].y) / w[1].size)
        .collect();
    leading.sort_by(f64::total_cmp);
    let usual = leading.get(leading.len() / 4).copied().unwrap_or(1.2).clamp(1.0, 2.2);
    let widest = lines.iter().map(|l| l.x1 - l.x0).fold(0.0, f64::max);

    let mut out: Vec<String> = Vec::new();
    for (i, l) in lines.iter().enumerate() {
        let joins = i > 0 && {
            let p = &lines[i - 1];
            let gap = (l.y - p.y) / l.size;
            let same_size = (l.size / p.size - 1.0).abs() < 0.12;
            let short = p.x1 - p.x0 < 0.8 * widest;
            let next_column = gap < 0.0 && !ends_sentence(&p.text);
            !p.cell && !l.cell && same_size && !starts_item(&l.text)
                && ((gap > 0.0 && gap <= usual * 1.25) || next_column)
                // Splitting after a full stop is harmless, so it is done when in doubt.
                && !(ends_sentence(&p.text) && (short || gap > 1.75))
        };
        match out.last_mut() {
            Some(last) if joins => join_line(last, &l.text),
            _ => out.push(l.text.clone()),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(name: &str) -> Vec<String> {
        paragraphs(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join(name)).unwrap()
    }

    #[test]
    fn reads_latin_paragraphs() {
        let p = sample("pdf-en.pdf");
        assert_eq!(p.len(), 3, "{p:#?}");
        assert_eq!(p[0], "Rental agreement");
        assert_eq!(p[2], ["Either party may end this agreement by giving thirty days' written notice."; 3].join(" "));
        let p = sample("pdf-fr.pdf");
        assert_eq!(p.len(), 3, "{p:#?}");
        assert!(p[1].starts_with("Le locataire paie le loyer le premier jour de chaque mois. Tout retard entraîne des frais."));
    }

    #[test]
    fn reads_arabic_from_a_browser() {
        let p = sample("pdf-ar.pdf");
        assert_eq!(p[0], "عقد إيجار", "{p:#?}");
        assert_eq!(p[1], ["يلتزم المستأجر بدفع الإيجار في أول يوم من كل شهر. يخضع التأخير في السداد لغرامة."; 3].join(" "));
        assert_eq!(p[2], ["يجوز لأي من الطرفين إنهاء هذا العقد بإشعار كتابي مدته ثلاثون يوما."; 3].join(" "));
    }

    #[test]
    fn reads_arabic_from_word() {
        let p = sample("word-ar.pdf");
        assert!(p.contains(&"يلتزم المستأجر بدفع الإيجار في أول يوم من كل شهر. يخضع التأخير في السداد لغرامة.".to_string()), "{p:#?}");
        assert!(p.contains(&"يجوز لأي من الطرفين إنهاء هذا العقد بإشعار كتابي مدته ثلاثون يوما.".to_string()), "{p:#?}");
        for cell in ["الاسم", "المبلغ", "الإيجار الشهري", "500 دولار"] {
            assert!(p.iter().any(|x| x == cell), "{cell} in {p:#?}");
        }
    }

    #[test]
    fn a_scan_has_no_text() {
        assert!(sample("scan.pdf").is_empty());
    }

    #[test]
    fn mixed_directions() {
        // Drawn from left to right: ").2024 (" + reversed Arabic "عام".
        let g = |i: usize, t: &str| Glyph { x0: i as f64 * 5.0, x1: i as f64 * 5.0 + 5.0, y: 0.0, size: 10.0, text: t.into() };
        let drawn: Vec<Glyph> = ["(", "2", "0", "2", "4", ")", " ", "م", "ا", "ع"].iter().enumerate().map(|(i, t)| g(i, t)).collect();
        assert_eq!(read(&drawn), "عام (2024)");
    }
}
