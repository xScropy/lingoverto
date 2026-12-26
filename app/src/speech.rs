//! Speaks text with the voices installed in Windows, offline.
use windows::core::HSTRING;
use windows::Media::SpeechSynthesis::{SpeechSynthesizer, VoiceInformation};
use windows::Storage::Streams::DataReader;

fn voice(lang: &str) -> Option<VoiceInformation> {
    let all: Vec<_> = SpeechSynthesizer::AllVoices().ok()?.into_iter().collect();
    let tag = |v: &VoiceInformation| v.Language().map(|l| l.to_string()).unwrap_or_default();
    let prefix = format!("{lang}-");
    all.iter().find(|v| tag(v) == "en-US" && lang == "en").or_else(|| all.iter().find(|v| tag(v).starts_with(&prefix))).cloned()
}

pub fn available() -> Vec<&'static str> {
    crate::lang::LANGS.iter().map(|l| l.code).filter(|l| voice(l).is_some()).collect()
}

/// Returns a WAV file.
pub fn speak(text: &str, lang: &str) -> Result<Vec<u8>, String> {
    let voice = voice(lang).ok_or("no-voice")?;
    let run = || -> windows::core::Result<Vec<u8>> {
        let s = SpeechSynthesizer::new()?;
        s.SetVoice(&voice)?;
        let stream = s.SynthesizeTextToStreamAsync(&HSTRING::from(text))?.join()?;
        let size = stream.Size()? as u32;
        let reader = DataReader::CreateDataReader(&stream)?;
        reader.LoadAsync(size)?.join()?;
        let mut wav = vec![0; size as usize];
        reader.ReadBytes(&mut wav)?;
        Ok(wav)
    };
    run().map_err(|e| e.message().to_string())
}

#[cfg(test)]
mod tests {
    #[test]
    fn speaks_every_installed_language() {
        let langs = super::available();
        eprintln!("installed voices: {langs:?}");
        for l in langs {
            let wav = super::speak(if l == "ar" { "مرحبا" } else { "table" }, l).unwrap();
            assert!(wav.starts_with(b"RIFF") && wav.len() > 5000, "{l}");
        }
        assert_eq!(super::speak("x", "zz").unwrap_err(), "no-voice");
    }
}
