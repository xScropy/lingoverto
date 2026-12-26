//! The supported languages, and guessing which one a text is written in.

pub struct Lang {
    pub code: &'static str,
    /// Name used by Wiktionary.
    pub name: &'static str,
    pub mymemory: &'static str,
    /// Target code of the DeepL API.
    pub deepl: &'static str,
}

const fn lang(code: &'static str, name: &'static str, mymemory: &'static str, deepl: &'static str) -> Lang {
    Lang { code, name, mymemory, deepl }
}

/// Every language works online, and offline once its pack is installed.
pub const LANGS: &[Lang] = &[
    lang("ar", "Arabic", "ar", "AR"),
    lang("en", "English", "en", "EN-US"),
    lang("fr", "French", "fr", "FR"),
    lang("zh", "Chinese", "zh-CN", "ZH-HANS"),
    lang("es", "Spanish", "es", "ES"),
    lang("de", "German", "de", "DE"),
    lang("pt", "Portuguese", "pt-PT", "PT-PT"),
    lang("ru", "Russian", "ru", "RU"),
    lang("ja", "Japanese", "ja", "JA"),
    lang("ko", "Korean", "ko", "KO"),
    lang("it", "Italian", "it", "IT"),
    lang("tr", "Turkish", "tr", "TR"),
    lang("hi", "Hindi", "hi", "HI"),
    lang("ur", "Urdu", "ur", "UR"),
    lang("fa", "Persian", "fa", "FA"),
    lang("id", "Indonesian", "id", "ID"),
    lang("nl", "Dutch", "nl", "NL"),
    lang("pl", "Polish", "pl", "PL"),
];

pub fn find(code: &str) -> Option<&'static Lang> {
    LANGS.iter().find(|l| l.code == code)
}

/// The three languages that share one dictionary and one pack.
pub fn base(code: &str) -> bool {
    matches!(code, "ar" | "en" | "fr")
}

pub fn is_rtl(code: &str) -> bool {
    matches!(code, "ar" | "ur" | "fa")
}

/// Common short words, and letters that few other languages use.
const LATIN: &[(&str, &str, &str)] = &[
    ("en", "the a an and is are of to in that it for on with as was were this these be by at or from not have has but you he she they we i my your his her what which will would can do does where how", ""),
    ("fr", "le la les un une des du de et est en que qui dans pour pas sur au aux avec ce cette ces il elle nous vous ils je tu ne se sont mais ou son sa ses par plus être été très où bonjour merci", "éèêàçœùû"),
    ("es", "el la los las un una de del y es en que por para con no se su al lo como más pero está son muy qué dónde cómo yo tú él ella hola gracias", "ñ¿¡áíóú"),
    ("de", "der die das und ist in zu den dem des ein eine einen nicht mit von für auf ich du er sie es wir ihr sind war hat haben auch wie was wo aber oder bei nach danke", "ßäöü"),
    ("pt", "o a os as um uma de do da dos das e é em no na que não por para com se seu sua mais mas como está são muito onde eu você ele ela obrigado olá", "ãõçáéíóúâê"),
    ("it", "il lo la gli le un una di del della e è in che non per con si suo sua più ma come sono molto dove io tu lui lei noi ciao grazie nel alla", "àèìòù"),
    ("tr", "ve bir bu da de için ile çok ne nerede ben sen o biz siz var yok değil gibi daha mi mı mu ama olarak merhaba", "ğşıçöü"),
    ("id", "yang dan di ke dari ini itu untuk dengan tidak adalah saya kamu anda dia kami kita mereka ada akan pada juga apa mana bisa sudah terima kasih", ""),
    ("nl", "de het een en van in is dat op te zijn met voor niet aan er om ook als maar bij nog wat waar ik jij hij zij wij dit deze heeft naar", "ij"),
    ("pl", "i w na z do się nie to jest że jak o po co ale za od czy dla są był była gdzie ja ty on ona my dziękuję tak przez", "łąęśżźćńó"),
];

/// `known(lang, word)` tells whether the offline dictionary has the word.
pub fn detect(text: &str, known: impl Fn(&str, &str) -> bool) -> &'static str {
    if let Some(l) = by_script(text) {
        return l;
    }
    let lower = text.to_lowercase().replace('’', "'");
    let words: Vec<&str> = lower.split(|c: char| !c.is_alphabetic()).filter(|w| !w.is_empty()).collect();
    let mut best = ("en", 0);
    for (code, common, letters) in LATIN {
        let common: Vec<&str> = common.split(' ').collect();
        let hits = words.iter().filter(|w| common.contains(w)).count() as i32;
        let special = if *code == "nl" {
            words.iter().filter(|w| w.contains("ij")).count() as i32
        } else {
            lower.chars().filter(|c| letters.contains(*c)).count() as i32
        };
        let mut score = hits * 2 + special.min(4);
        if *code == "fr" {
            let elided = |w: &str| ["l'", "d'", "qu'", "j'", "n'", "c'", "s'"].iter().any(|p| w.starts_with(p) && w.len() > p.len() + 1);
            score += 2 * lower.split_whitespace().filter(|w| elided(w)).count() as i32;
        }
        if score > best.1 {
            best = (code, score);
        }
    }
    if words.len() <= 3 && best.1 < 4 {
        // Too short for statistics: trust the dictionaries, preferring English
        // for words several languages share, such as "table".
        let own_letters = lower.chars().any(|c| !c.is_ascii() && c.is_alphabetic()) || lower.contains(['¿', '¡']);
        let (en, fr) = (known("en", text), known("fr", text));
        if !own_letters && (en || fr) {
            return if en { "en" } else { "fr" };
        }
        if own_letters && fr && !en {
            return "fr";
        }
        if let Some((l, ..)) = LATIN.iter().find(|(l, ..)| !base(l) && best.1 == 0 && known(l, text)) {
            return l;
        }
    }
    LANGS.iter().find(|l| l.code == best.0).map_or("en", |l| l.code)
}

/// Languages that their writing system gives away.
fn by_script(text: &str) -> Option<&'static str> {
    let count = |f: fn(char) -> bool| text.chars().filter(|c| f(*c)).count();
    let latin = count(|c| c.is_alphabetic() && c < '\u{0250}');
    let arabic = count(norm::is_arabic);
    let han = count(|c| matches!(c, '\u{3400}'..='\u{9FFF}'));
    let kana = count(|c| matches!(c, '\u{3040}'..='\u{30FF}'));
    let others: [(&str, usize); 4] = [
        ("ar", arabic),
        ("ko", count(|c| matches!(c, '\u{AC00}'..='\u{D7AF}' | '\u{1100}'..='\u{11FF}'))),
        ("ru", count(|c| matches!(c, '\u{0400}'..='\u{04FF}'))),
        ("hi", count(|c| matches!(c, '\u{0900}'..='\u{097F}'))),
    ];
    // These scripts say more per letter, so half as many outweigh Latin ones.
    let strong = |n: usize| n > 0 && n * 2 >= latin;
    if strong(han + kana) {
        return Some(if kana > 0 { "ja" } else { "zh" });
    }
    let (code, n) = others.into_iter().max_by_key(|o| o.1)?;
    if !strong(n) {
        return None;
    }
    if code == "ar" {
        // A stray Persian letter in an Arabic text is a foreign name, not Persian.
        let share = |set: &str| text.chars().filter(|c| set.contains(*c)).count() * 20 >= arabic;
        return Some(if share("ٹڈڑےںہھ") {
            "ur"
        } else if share("پچژگکی") {
            "fa"
        } else {
            "ar"
        });
    }
    Some(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_sentences() {
        let none = |_: &str, _: &str| false;
        for (want, text) in [
            ("ar", "ذهب الولد إلى school اليوم"),
            ("ar", "أين تقع محطة القطار؟"),
            ("en", "The boy went to the school today"),
            ("fr", "Le garçon est allé à l’école"),
            ("fr", "Il ne mange pas de viande"),
            ("en", "I went to a café with Zoé"),
            ("en", "1234 !!"),
            ("zh", "火车站在哪里？"),
            ("ja", "駅はどこですか？"),
            ("ko", "기차역이 어디에 있나요?"),
            ("ru", "Где находится вокзал?"),
            ("hi", "रेलवे स्टेशन कहाँ है?"),
            ("ur", "ریلوے اسٹیشن کہاں ہے؟"),
            ("fa", "ایستگاه قطار کجاست؟"),
            ("es", "¿Dónde está la estación de tren?"),
            ("es", "El médico me dijo que descansara tres días."),
            ("de", "Wo ist der Bahnhof?"),
            ("de", "Der Arzt hat mir gesagt, ich solle mich ausruhen."),
            ("pt", "Onde fica a estação de comboios?"),
            ("pt", "O médico disse-me para descansar durante três dias."),
            ("it", "Dov'è la stazione dei treni?"),
            ("it", "Il dottore mi ha detto di riposare per tre giorni."),
            ("tr", "Tren istasyonu nerede?"),
            ("tr", "Doktor bana üç gün dinlenmemi söyledi."),
            ("id", "Di mana stasiun kereta api?"),
            ("id", "Dokter menyuruh saya beristirahat dan tidak bekerja."),
            ("nl", "Waar is het treinstation?"),
            ("nl", "De dokter zei dat ik drie dagen moest rusten."),
            ("pl", "Gdzie jest dworzec kolejowy?"),
            ("pl", "Lekarz kazał mi odpoczywać przez trzy dni."),
        ] {
            assert_eq!(detect(text, none), want, "{text}");
        }
    }

    #[test]
    fn single_words_use_the_dictionary() {
        let known = |l: &str, w: &str| matches!((l, w), ("fr", "maison" | "table" | "école") | ("en", "table" | "house" | "die"));
        assert_eq!(detect("maison", known), "fr");
        assert_eq!(detect("house", known), "en");
        assert_eq!(detect("table", known), "en");
        assert_eq!(detect("école", known), "fr");
        assert_eq!(detect("die", known), "en");
        assert_eq!(detect("Straße", known), "de");
        assert_eq!(detect("mañana", known), "es");
    }
}
