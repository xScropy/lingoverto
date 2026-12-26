//! Offline languages: downloading, installing and removing their files.
//!
//! A pack is a zip file whose "Lingoverto" folder merges with the program's
//! folder, so unpacking it by hand and installing it here give the same result.
use crate::dict::Dict;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

const RELEASES: &str = "https://github.com/xScropy/lingoverto/releases/download";

/// One downloadable pack, listed in `packs.json`, which is part of the program.
/// Only files with the checksum given there are ever installed.
#[derive(Deserialize, Serialize, Clone, Debug)]
pub struct Pack {
    /// Language code, or "base" for Arabic, English and French together.
    pub code: String,
    /// Release tag and file name.
    pub file: String,
    pub size: u64,
    pub sha256: String,
}

pub fn all() -> Vec<Pack> {
    serde_json::from_str(include_str!("../packs.json")).expect("packs.json is part of the program")
}

pub fn find(code: &str) -> Result<Pack, String> {
    all().into_iter().find(|p| p.code == code).ok_or_else(|| "There is no offline pack for this language".into())
}

/// Folders of `models/` that belong to a pack.
fn pairs(code: &str) -> Vec<String> {
    match code {
        "base" => ["enar", "aren", "enfr", "fren"].map(String::from).to_vec(),
        c => vec![format!("en{c}"), format!("{c}en")],
    }
}

fn dictionary(data: &Path, code: &str) -> PathBuf {
    if code == "base" { data.join("dict.db") } else { data.join("packs").join(format!("{code}.db")) }
}

/// Model folders that are complete enough to be used.
pub fn models(data: &Path) -> Vec<String> {
    let has_model = |d: &Path| std::fs::read_dir(d).is_ok_and(|f| f.flatten().any(|f| f.file_name().to_string_lossy().starts_with("model.")));
    let all = std::fs::read_dir(data.join("models")).into_iter().flatten().flatten();
    all.filter(|d| has_model(&d.path())).map(|d| d.file_name().to_string_lossy().into_owned()).collect()
}

pub fn open_all(data: &Path) -> Result<Dict, String> {
    let mut dict = Dict::default();
    for p in all() {
        let file = dictionary(data, &p.code);
        if file.exists() {
            dict.add(&p.code, &file).map_err(|e| {
                format!("{} is damaged ({e}). Remove it in Settings and install it again.", file.file_name().unwrap_or_default().to_string_lossy())
            })?;
        }
    }
    Ok(dict)
}

/// Downloads a pack, continuing an interrupted download, and returns the checked file.
pub fn download(agent: &ureq::Agent, pack: &Pack, folder: &Path, cancel: &AtomicBool, progress: impl Fn(u64)) -> Result<PathBuf, String> {
    std::fs::create_dir_all(folder).map_err(|e| format!("The download folder could not be made: {e}"))?;
    let name = pack.file.rsplit('/').next().unwrap_or(&pack.file);
    let part = folder.join(format!("{name}.part"));
    let mut have = std::fs::metadata(&part).map_or(0, |m| m.len());
    if have > pack.size {
        have = 0;
    }
    if have < pack.size {
        let unreachable = |_| "The download could not be reached. Check your internet connection.".to_string();
        let mut request = agent.get(format!("{RELEASES}/{}", pack.file));
        if have > 0 {
            request = request.header("Range", format!("bytes={have}-"));
        }
        // Large files take minutes; only a silent connection counts as broken.
        let request = request.config().timeout_global(None).timeout_recv_response(Some(Duration::from_secs(30))).build();
        let mut reply = request.call().map_err(unreachable)?;
        match reply.status().as_u16() {
            206 => {}
            200 => have = 0,
            s => return Err(format!("The download is not available (error {s})")),
        }
        let mut file = File::options().create(true).append(have > 0).write(true).truncate(have == 0).open(&part).map_err(disk)?;
        let mut body = reply.body_mut().as_reader();
        let mut buffer = vec![0; 256 << 10];
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(CANCELLED.into());
            }
            let n = body.read(&mut buffer).map_err(|_| "The connection was lost. Press Download to continue where it stopped.")?;
            if n == 0 {
                break;
            }
            file.write_all(&buffer[..n]).map_err(disk)?;
            have += n as u64;
            progress(have);
        }
    }
    if have < pack.size {
        return Err("The connection was lost. Press Download to continue where it stopped.".into());
    }
    if checksum(&part)? != pack.sha256 {
        let _ = std::fs::remove_file(&part);
        return Err("The downloaded file is damaged. Please download it again.".into());
    }
    Ok(part)
}

pub const CANCELLED: &str = "cancelled";

fn disk(e: std::io::Error) -> String {
    format!("The file could not be written. Is the disk full? ({e})")
}

fn checksum(file: &Path) -> Result<String, String> {
    let mut f = File::open(file).map_err(|e| format!("The file could not be read: {e}"))?;
    let mut hash = Sha256::new();
    std::io::copy(&mut f, &mut hash).map_err(|e| format!("The file could not be read: {e}"))?;
    Ok(hash.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Recognises a pack file chosen by the user by its content.
pub fn identify(file: &Path) -> Result<Pack, String> {
    let size = std::fs::metadata(file).map_err(|e| format!("The file could not be read: {e}"))?.len();
    let candidates: Vec<Pack> = all().into_iter().filter(|p| p.size == size).collect();
    if !candidates.is_empty() {
        let sum = checksum(file)?;
        if let Some(p) = candidates.into_iter().find(|p| p.sha256 == sum) {
            return Ok(p);
        }
    }
    Err("This is not an offline pack of this version, or it is damaged. Download it again from the project page.".into())
}

/// Where an entry of the zip belongs, or `None` for anything unexpected.
fn target(code: &str, name: &str) -> Option<PathBuf> {
    let name = name.strip_prefix("Lingoverto/")?;
    let parts: Vec<&str> = name.split('/').collect();
    let plain = |s: &str| !s.is_empty() && !s.starts_with('.') && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'));
    if !parts.iter().all(|p| plain(p)) {
        return None;
    }
    let ok = match parts[..] {
        ["dict.db"] => code == "base",
        ["packs", db] => db == format!("{code}.db"),
        ["models", pair, _] => pairs(code).iter().any(|p| p == pair),
        [text] => text.ends_with(".txt"),
        _ => false,
    };
    ok.then(|| parts.iter().collect())
}

/// Unpacks a checked pack into the program's folder.
pub fn install(file: &Path, pack: &Pack, data: &Path) -> Result<(), String> {
    let damaged = |_| "The pack could not be unpacked. Please download it again.".to_string();
    let mut zip = zip::ZipArchive::new(File::open(file).map_err(disk)?).map_err(damaged)?;
    // Everything is written beside the old files first, then swapped in.
    let mut ready = Vec::new();
    let mut unpack = || -> Result<(), String> {
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i).map_err(damaged)?;
            if entry.is_dir() {
                continue;
            }
            let name = entry.name().map_err(damaged)?.into_owned();
            let Some(path) = target(&pack.code, &name).map(|p| data.join(p)) else { continue };
            std::fs::create_dir_all(path.parent().unwrap_or(data)).map_err(disk)?;
            let new = path.with_extension("new");
            ready.push((new.clone(), path));
            std::io::copy(&mut entry, &mut File::create(&new).map_err(disk)?).map_err(disk)?;
        }
        Ok(())
    };
    let result = unpack().and_then(|()| ready.iter().try_for_each(|(new, path)| std::fs::rename(new, path).map_err(disk)));
    if result.is_err() {
        for (new, _) in &ready {
            let _ = std::fs::remove_file(new);
        }
    }
    result
}

pub fn remove(code: &str, data: &Path) -> Result<(), String> {
    find(code)?;
    for path in std::iter::once(dictionary(data, code)).chain(pairs(code).iter().map(|p| data.join("models").join(p))) {
        let gone = if path.is_dir() { std::fs::remove_dir_all(&path) } else if path.exists() { std::fs::remove_file(&path) } else { Ok(()) };
        gone.map_err(|e| format!("The files could not be removed: {e}"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packs_only_write_their_own_files() {
        let t = |c: &str, n: &str| target(c, n).map(|p| p.to_string_lossy().replace('\\', "/"));
        assert_eq!(t("es", "Lingoverto/packs/es.db").as_deref(), Some("packs/es.db"));
        assert_eq!(t("es", "Lingoverto/models/enes/model.enes.intgemm.alphas.bin").as_deref(), Some("models/enes/model.enes.intgemm.alphas.bin"));
        assert_eq!(t("base", "Lingoverto/dict.db").as_deref(), Some("dict.db"));
        for bad in ["Lingoverto/packs/de.db", "Lingoverto/models/ende/x.bin", "Lingoverto/dict.db", "Lingoverto/Lingoverto.exe", "Lingoverto/../x.txt",
                    "Lingoverto/models/enes/../../x.bin", "C:/x.txt", "/x.txt", "Lingoverto/userdata/settings.json", "other/packs/es.db"] {
            assert_eq!(t("es", bad), None, "{bad}");
        }
    }

    #[test]
    fn installs_and_removes() {
        let dir = std::env::temp_dir().join(format!("lingoverto-packs-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("p.zip");
        let mut z = zip::ZipWriter::new(File::create(&file).unwrap());
        for n in ["Lingoverto/packs/es.db", "Lingoverto/models/enes/model.enes.bin", "Lingoverto/Lingoverto.exe"] {
            z.start_file(n, zip::write::SimpleFileOptions::default()).unwrap();
            z.write_all(b"x").unwrap();
        }
        z.finish().unwrap();
        let pack = Pack { code: "es".into(), file: "t/p.zip".into(), size: 0, sha256: String::new() };
        install(&file, &pack, &dir).unwrap();
        assert!(dir.join("packs/es.db").exists() && !dir.join("Lingoverto.exe").exists());
        assert_eq!(models(&dir), ["enes"]);
        assert!(identify(&file).is_err());
        remove("es", &dir).unwrap();
        assert!(!dir.join("packs/es.db").exists() && models(&dir).is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn every_language_has_a_pack() {
        let codes: Vec<String> = all().into_iter().map(|p| p.code).collect();
        for l in crate::lang::LANGS {
            assert!(crate::lang::base(l.code) || codes.iter().any(|c| c == l.code), "{}", l.code);
        }
        assert!(codes.contains(&"base".to_string()) && all().iter().all(|p| p.sha256.len() == 64 && p.size > 0));
    }
}
