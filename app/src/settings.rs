//! User settings, kept in `userdata/settings.json` beside the program.
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{LocalFree, HLOCAL};
use windows::Win32::Security::Cryptography::*;
use windows::Win32::System::Registry::*;

const RUN_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const RUN_NAME: PCWSTR = w!("Lingoverto");

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Settings {
    /// The welcome screen has been answered.
    pub welcomed: bool,
    /// Off until the user has been told what it sends.
    pub online: bool,
    /// Texts are translated into this language...
    #[serde(alias = "latin_to")]
    pub first: String,
    /// ...unless they are already in it; then into this one.
    #[serde(alias = "arabic_to")]
    pub second: String,
    pub theme: String,
    pub accent: String,
    /// Percent of the normal size.
    pub text_size: u32,
    pub width: String,
    pub arabic_font: String,
    /// "us" or "uk": the English pronunciation played first.
    pub english: String,
    /// DeepL key, encrypted by Windows for this user, as hex.
    deepl: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            welcomed: false,
            online: false,
            first: "ar".into(),
            second: "en".into(),
            theme: "auto".into(),
            accent: "teal".into(),
            text_size: 100,
            width: "normal".into(),
            arabic_font: "system".into(),
            english: "us".into(),
            deepl: String::new(),
        }
    }
}

impl Settings {
    pub fn load(dir: &Path) -> Self {
        std::fs::read_to_string(file(dir)).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }

    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(dir)?;
        let tmp = dir.join("settings.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(self)?)?;
        std::fs::rename(tmp, file(dir))
    }

    /// Width of the card and zoom of its content.
    pub fn look(&self) -> (f64, f64) {
        let width = match self.width.as_str() {
            "narrow" => 400.0,
            "wide" => 580.0,
            _ => 460.0,
        };
        (width, f64::from(self.text_size) / 100.0)
    }

    pub fn has_deepl(&self) -> bool {
        !self.deepl.is_empty()
    }

    pub fn deepl_key(&self) -> String {
        let bytes: Option<Vec<u8>> =
            (0..self.deepl.len() / 2).map(|i| u8::from_str_radix(self.deepl.get(i * 2..i * 2 + 2)?, 16).ok()).collect();
        bytes.and_then(|b| protect(&b, false)).and_then(|b| String::from_utf8(b).ok()).unwrap_or_default()
    }

    pub fn set_deepl_key(&mut self, key: &str) -> bool {
        let key = key.trim();
        if key.is_empty() {
            self.deepl.clear();
            return true;
        }
        match protect(key.as_bytes(), true) {
            Some(b) => {
                self.deepl = b.iter().map(|x| format!("{x:02x}")).collect();
                true
            }
            None => false,
        }
    }
}

fn file(dir: &Path) -> PathBuf {
    dir.join("settings.json")
}

/// Encrypts or decrypts with the Windows account of the current user (DPAPI).
fn protect(data: &[u8], encrypt: bool) -> Option<Vec<u8>> {
    let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
    let mut out = CRYPT_INTEGER_BLOB::default();
    unsafe {
        if encrypt {
            CryptProtectData(&input, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out).ok()?;
        } else {
            CryptUnprotectData(&input, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out).ok()?;
        }
        let v = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        LocalFree(Some(HLOCAL(out.pbData as _)));
        Some(v)
    }
}

pub fn autostart() -> bool {
    unsafe { RegGetValueW(HKEY_CURRENT_USER, RUN_KEY, RUN_NAME, RRF_RT_REG_SZ, None, None, None) }.is_ok()
}

pub fn set_autostart(on: bool) -> Result<(), String> {
    let r = unsafe {
        if on {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            let cmd = HSTRING::from(format!("\"{}\" --hidden", exe.display()));
            let bytes = (cmd.len() + 1) * 2;
            RegSetKeyValueW(HKEY_CURRENT_USER, RUN_KEY, RUN_NAME, REG_SZ.0, Some(cmd.as_ptr() as _), bytes as u32)
        } else if autostart() {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, RUN_NAME)
        } else {
            return Ok(());
        }
    };
    r.ok().map_err(|e| e.message().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_is_stored_encrypted_and_survives_saving() {
        let dir = std::env::temp_dir().join(format!("lingoverto-settings-{}", std::process::id()));
        let mut s = Settings::default();
        assert!(s.set_deepl_key(" example-value:fx "));
        s.save(&dir).unwrap();
        let raw = std::fs::read_to_string(file(&dir)).unwrap();
        assert!(!raw.contains("example-value"));
        let back = Settings::load(&dir);
        assert_eq!(back, s);
        assert_eq!(back.deepl_key(), "example-value:fx");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn keeps_choices_from_the_first_version() {
        let s: Settings = serde_json::from_str(r#"{"welcomed":true,"arabic_to":"fr","latin_to":"ar"}"#).unwrap();
        assert_eq!((s.first.as_str(), s.second.as_str(), s.text_size), ("ar", "fr", 100));
    }

    #[test]
    fn damaged_settings_fall_back_to_defaults() {
        let dir = std::env::temp_dir().join(format!("lingoverto-damaged-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(file(&dir), "{oops").unwrap();
        assert_eq!(Settings::load(&dir), Settings::default());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
