//! Search-key normalisation shared by the dictionary builder and the app.
//! Both sides must agree exactly, otherwise lookups silently miss.
use unicode_normalization::char::is_combining_mark;
use unicode_normalization::UnicodeNormalization;

/// Lower-cases, drops accents and Arabic vowel marks, and folds spelling
/// variants (أ/إ/آ → ا, ى → ي, ة → ه, œ → oe) so that what people type finds
/// what dictionaries print.
pub fn key(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut space = false;
    for c in s.nfd() {
        let c = match c {
            '\u{0300}'..='\u{036F}' | '\u{0610}'..='\u{061A}' | '\u{064B}'..='\u{065F}' | '\u{0670}'
            | '\u{06D6}'..='\u{06ED}' | '\u{0640}' | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}'
            | '\u{2066}'..='\u{2069}' | '\u{FEFF}' | '\u{00AD}' => continue,
            'ٱ' => 'ا',
            'ى' | 'ی' => 'ي',
            'ک' => 'ك',
            'ة' => 'ه',
            '\u{2018}' | '\u{2019}' | '\u{02BC}' => '\'',
            c => c,
        };
        if c.is_whitespace() {
            space = !out.is_empty();
            continue;
        }
        if space {
            out.push(' ');
            space = false;
        }
        match c {
            'œ' | 'Œ' => out.push_str("oe"),
            'æ' | 'Æ' => out.push_str("ae"),
            c => out.extend(c.to_lowercase()),
        }
    }
    out
}

/// Turns an English gloss such as "to write, to pen; to compose" into the bare
/// headwords it lists. Long explanatory glosses yield nothing.
pub fn gloss_words(gloss: &str) -> Vec<String> {
    let mut plain = String::new();
    let mut depth = 0;
    for c in gloss.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            c if depth <= 0 => plain.push(c),
            _ => {}
        }
    }
    plain
        .split([',', ';'])
        .map(|p| {
            let p = p.trim().trim_end_matches('.');
            ["to ", "a ", "an ", "the "].iter().find_map(|a| p.strip_prefix(a)).unwrap_or(p).trim().to_string()
        })
        .filter(|p| !p.is_empty() && p.split(' ').count() <= 3 && !p.contains([':', '"', '“', '/']))
        .take(6)
        .collect()
}

pub fn is_mark(c: char) -> bool {
    is_combining_mark(c)
}

/// Replaces the pre-shaped letters found in PDFs (ﻼ, ﬁ) by the ordinary ones.
/// Fonts often label the Arabic ي and ه as their Persian or Urdu look-alikes.
pub fn unshape(s: &str) -> String {
    s.chars()
        .flat_map(|c| {
            let shaped = matches!(c, '\u{FB00}'..='\u{FB06}' | '\u{FB50}'..='\u{FDFF}' | '\u{FE70}'..='\u{FEFC}');
            if shaped { c.nfkc().collect::<Vec<_>>() } else { vec![c] }
        })
        .map(|c| match c {
            'ی' => 'ي',
            'ھ' | 'ہ' => 'ه',
            c => c,
        })
        .collect()
}

pub fn is_arabic(c: char) -> bool {
    matches!(c, '\u{0600}'..='\u{06FF}' | '\u{0750}'..='\u{077F}' | '\u{08A0}'..='\u{08FF}'
        | '\u{FB50}'..='\u{FDFF}' | '\u{FE70}'..='\u{FEFF}')
}

#[cfg(test)]
mod tests {
    use super::{gloss_words, key};

    #[test]
    fn folds_arabic_spelling() {
        assert_eq!(key("أُكْتُبْ"), key("اكتب"));
        assert_eq!(key("مَدْرَسَةٌ"), key("مدرسه"));
        assert_eq!(key("كـــتاب"), "كتاب");
        assert_eq!(key("مستشفى"), key("مستشفي"));
    }

    #[test]
    fn folds_latin_spelling() {
        assert_eq!(key("  École  Élémentaire "), "ecole elementaire");
        assert_eq!(key("cœur"), "coeur");
        assert_eq!(key("l’été"), "l'ete");
    }

    #[test]
    fn extracts_headwords_from_glosses() {
        assert_eq!(gloss_words("to write, to pen; to compose (a letter)"), ["write", "pen", "compose"]);
        assert_eq!(gloss_words("a book"), ["book"]);
        assert!(gloss_words("the act of doing something for someone else").is_empty());
    }
}
