//! Requests from the page: its files, the models, and `/api/...` calls.
use crate::dict::Dict;
use crate::packs;
use crate::docs::{self, Doc};
use crate::online::Online;
use crate::settings::{self, Settings};
use crate::window::Mode;
use crate::{clipboard, lang, speech, Msg};
use serde_json::{json, Value};
use std::borrow::Cow;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, RwLock};
use tao::event_loop::EventLoopProxy;
use wry::http::{Request, Response};

type Body = Cow<'static, [u8]>;

pub struct App {
    data: PathBuf,
    pub user_dir: PathBuf,
    /// The dictionaries of the installed packs.
    dict: RwLock<Dict>,
    /// Set to stop the running pack download; one runs at a time.
    cancel_pack: AtomicBool,
    pack_busy: AtomicBool,
    online: Online,
    settings: Mutex<Settings>,
    /// The open document and its number, so a late reply cannot touch a newer file.
    doc: Mutex<(u64, Option<Arc<Doc>>, Option<PathBuf>)>,
    pub proxy: Mutexed<EventLoopProxy<Msg>>,
    /// The window that owns the file dialog.
    pub hwnd: AtomicIsize,
}

/// `EventLoopProxy` is `Send` but not `Sync`.
pub struct Mutexed<T>(Mutex<T>);
impl Mutexed<EventLoopProxy<Msg>> {
    pub fn send_event(&self, m: Msg) -> bool {
        self.0.lock().unwrap().send_event(m).is_ok()
    }
}

impl App {
    pub fn new(data: PathBuf, proxy: EventLoopProxy<Msg>) -> Self {
        // Tests point this elsewhere so they never touch the user's settings.
        let user_dir = std::env::var_os("LINGOVERTO_USERDATA").map_or_else(|| data.join("userdata"), PathBuf::from);
        let app = Self {
            settings: Mutex::new(Settings::load(&user_dir)),
            data,
            user_dir,
            dict: RwLock::default(),
            cancel_pack: AtomicBool::new(false),
            pack_busy: AtomicBool::new(false),
            online: Online::new(),
            doc: Mutex::default(),
            proxy: Mutexed(Mutex::new(proxy)),
            hwnd: AtomicIsize::new(0),
        };
        app.load_dictionaries();
        app
    }

    pub fn settings(&self) -> MutexGuard<'_, Settings> {
        self.settings.lock().unwrap()
    }

    pub fn to_page(&self, v: Value) {
        self.proxy.send_event(Msg::ToPage(v.to_string()));
    }

    fn detect(&self, text: &str) -> &'static str {
        lang::detect(text, |l, w| self.dict.read().unwrap().knows(l, w))
    }

    /// Reads a file in the background and tells the page about it.
    pub fn open_document(self: &Arc<Self>, path: PathBuf) {
        if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip")) {
            return self.open_pack(path);
        }
        let app = self.clone();
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        self.to_page(json!({ "type": "doc-loading", "name": name }));
        // Deeply nested files need more stack than a default thread has.
        let _ = std::thread::Builder::new().stack_size(32 << 20).spawn(move || match docs::open(&path) {
            Ok(doc) => {
                let from = docs::main_language(&doc.paragraphs, |t| app.detect(t));
                let paragraphs = doc.paragraphs.clone();
                let id = {
                    let mut d = app.doc.lock().unwrap();
                    *d = (d.0 + 1, Some(Arc::new(doc)), None);
                    d.0
                };
                app.to_page(json!({ "type": "doc", "id": id, "name": name, "from": from, "paragraphs": paragraphs }));
            }
            Err(e) => app.to_page(json!({ "type": "doc-error", "name": name, "error": e })),
        });
    }

    fn load_dictionaries(&self) {
        match packs::open_all(&self.data) {
            Ok(d) => *self.dict.write().unwrap() = d,
            Err(e) => self.to_page(json!({ "type": "pack", "code": "", "state": "error", "error": e })),
        }
    }

    /// Installs a pack in the background, from a file or else from the project page.
    fn start_pack(self: &Arc<Self>, pack: packs::Pack, file: Option<PathBuf>) -> Result<(), String> {
        if self.pack_busy.swap(true, Ordering::Relaxed) {
            return Err("Another pack is being installed. Please wait until it is finished.".into());
        }
        self.cancel_pack.store(false, Ordering::Relaxed);
        self.proxy.send_event(Msg::Busy(true));
        let app = self.clone();
        std::thread::spawn(move || {
            let tell = |state: &str, done: u64, error: &str| {
                app.to_page(json!({ "type": "pack", "code": pack.code, "state": state, "done": done, "total": pack.size, "error": error }));
            };
            let run = || -> Result<(), String> {
                let zip = match &file {
                    Some(f) => f.clone(),
                    None => {
                        tell("downloading", 0, "");
                        let last = std::cell::Cell::new(std::time::Instant::now());
                        packs::download(&app.online.agent, &pack, &app.user_dir.join("downloads"), &app.cancel_pack, |done| {
                            if last.get().elapsed().as_millis() > 200 {
                                last.set(std::time::Instant::now());
                                tell("downloading", done, "");
                            }
                        })?
                    }
                };
                tell("installing", pack.size, "");
                *app.dict.write().unwrap() = Dict::default(); // Windows cannot replace open files
                let result = packs::install(&zip, &pack, &app.data);
                app.load_dictionaries();
                if file.is_none() && result.is_ok() {
                    let _ = std::fs::remove_file(zip);
                }
                result
            };
            let result = run();
            app.pack_busy.store(false, Ordering::Relaxed);
            app.proxy.send_event(Msg::Busy(false));
            match result {
                Ok(()) => tell("done", pack.size, ""),
                Err(e) if e == packs::CANCELLED => tell("cancelled", 0, ""),
                Err(e) => tell("error", 0, &e),
            }
        });
        Ok(())
    }

    /// A zip file dropped or chosen by the user.
    fn open_pack(self: &Arc<Self>, path: PathBuf) {
        let app = self.clone();
        self.to_page(json!({ "type": "pack", "code": "", "state": "checking" }));
        std::thread::spawn(move || {
            if let Err(e) = packs::identify(&path).and_then(|p| app.start_pack(p, Some(path))) {
                app.to_page(json!({ "type": "pack", "code": "", "state": "error", "error": e }));
            }
        });
    }

    fn state(&self) -> Value {
        let s = self.settings();
        json!({
            "welcomed": s.welcomed, "online": s.online, "first": s.first, "second": s.second,
            "theme": s.theme, "accent": s.accent, "text_size": s.text_size, "width": s.width, "arabic_font": s.arabic_font, "english": s.english,
            "version": env!("CARGO_PKG_VERSION"), "dictionaries": self.dict.read().unwrap().installed(), "models": packs::models(&self.data),
            "packs": packs::all().iter().map(|p| json!({ "code": p.code, "size": p.size })).collect::<Vec<_>>(), "deepl": s.has_deepl(), "autostart": settings::autostart(), "voices": speech::available(),
        })
    }

    fn change_settings(&self, v: &Value) -> Result<Value, String> {
        {
            let mut s = self.settings();
            let flag = |k: &str, slot: &mut bool| if let Some(b) = v[k].as_bool() { *slot = b };
            flag("welcomed", &mut s.welcomed);
            flag("online", &mut s.online);
            let pick = |k: &str, allowed: &[&str], slot: &mut String| {
                if let Some(x) = v[k].as_str().filter(|x| allowed.contains(x)) {
                    *slot = x.into();
                }
            };
            let codes: Vec<&str> = lang::LANGS.iter().map(|l| l.code).collect();
            pick("first", &codes, &mut s.first);
            pick("second", &codes, &mut s.second);
            pick("theme", &["auto", "light", "sepia", "dark", "black"], &mut s.theme);
            pick("accent", &["teal", "blue", "violet", "rose", "orange", "gray"], &mut s.accent);
            pick("width", &["narrow", "normal", "wide"], &mut s.width);
            pick("arabic_font", &["system", "majalla", "typesetting", "dubai", "tahoma"], &mut s.arabic_font);
            pick("english", &["us", "uk"], &mut s.english);
            if let Some(n) = v["text_size"].as_u64() {
                s.text_size = n.clamp(80, 160) as u32;
            }
            let (width, zoom) = s.look();
            self.proxy.send_event(Msg::Look(width, zoom));
            if let Some(k) = v["deepl_key"].as_str() {
                if !s.set_deepl_key(k) {
                    return Err("Windows could not encrypt the key, so it was not saved.".into());
                }
            }
            s.save(&self.user_dir).map_err(|e| format!("Settings could not be saved: {e}"))?;
        }
        if let Some(on) = v["autostart"].as_bool() {
            settings::set_autostart(on)?;
        }
        Ok(self.state())
    }

    fn call(self: &Arc<Self>, cmd: &str, v: &Value) -> Result<Value, String> {
        let s = |k: &str| v[k].as_str().unwrap_or("");
        let language = |k: &str| lang::find(s(k)).map(|l| l.code).ok_or("Unknown language");
        // Enforced here too, so that no mistake in the page can send text out.
        let allow_online = || if self.settings().online { Ok(()) } else { Err("Online mode is off") };
        Ok(match cmd {
            "state" => self.state(),
            "settings" => self.change_settings(v)?,
            "detect" => json!(self.detect(s("text"))),
            "lookup" => {
                let found = self.dict.read().unwrap().lookup(s("text"), language("from")?, language("to")?);
                json!(found.map_err(|e| e.to_string())?)
            }
            "pack-download" => {
                let pack = packs::find(s("code"))?;
                self.start_pack(pack, None)?;
                json!(true)
            }
            "pack-cancel" => {
                self.cancel_pack.store(true, Ordering::Relaxed);
                json!(true)
            }
            "pack-remove" => {
                if self.pack_busy.load(Ordering::Relaxed) {
                    return Err("Please wait until the current pack is finished".into());
                }
                *self.dict.write().unwrap() = Dict::default(); // Windows cannot delete open files
                let result = packs::remove(s("code"), &self.data);
                self.load_dictionaries();
                result?;
                self.state()
            }
            "online" => {
                allow_online()?;
                let key = self.settings().deepl_key();
                json!(self.online.translate(s("text"), language("from")?, language("to")?, &key)?)
            }
            "word-translation" => {
                allow_online()?;
                json!(self.online.word_translation(s("text"), language("from")?, language("to")?)?)
            }
            "recordings" => {
                allow_online()?;
                json!(self.online.recordings(s("text"), language("lang")?)?)
            }
            "word" => {
                allow_online()?;
                json!(self.online.word(s("text"), language("lang")?)?)
            }
            "copy" => json!(clipboard::write(s("text"))),
            "open" => {
                let url = s("url");
                if !url.starts_with("https://") && url != "ms-settings:speech" {
                    return Err("Blocked link".into());
                }
                shell_open(url);
                json!(true)
            }
            "pick" => {
                if let Some(p) = pick_file(self.hwnd.load(Ordering::Relaxed))? {
                    self.open_document(p);
                }
                json!(true)
            }
            // Lets automated tests open a file without a real drag and drop.
            #[cfg(debug_assertions)]
            "test-open" => {
                self.open_document(s("path").into());
                json!(true)
            }
            "doc-save" => {
                let texts: Vec<String> = serde_json::from_value(v["texts"].clone()).map_err(|e| e.to_string())?;
                let doc = {
                    let d = self.doc.lock().unwrap();
                    d.1.clone().filter(|_| v["id"].as_u64() == Some(d.0)).ok_or("This document is no longer open")?
                };
                let path = doc.save(&texts, language("to")?)?;
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
                self.doc.lock().unwrap().2 = Some(path);
                json!(name)
            }
            "doc-show" | "doc-open" => {
                let path = self.doc.lock().unwrap().2.clone().ok_or("Nothing has been saved yet")?;
                if cmd == "doc-open" { shell_open(&path.to_string_lossy()) } else { reveal(&path) }
                json!(true)
            }
            "window" => {
                let msg = match s("do") {
                    "hide" => Msg::Hide,
                    "drag" => Msg::Drag,
                    "pin" => Msg::Pin(v["on"] == true),
                    "busy" => Msg::Busy(v["on"] == true),
                    "card" => Msg::Mode(Mode::Card),
                    "document" => Msg::Mode(Mode::Document),
                    "height" => Msg::Height(v["height"].as_f64().unwrap_or(0.0)),
                    _ => return Err("Unknown window action".into()),
                };
                json!(self.proxy.send_event(msg))
            }
            _ => return Err("Unknown request".into()),
        })
    }
}

fn shell_open(what: &str) {
    use windows::core::{w, HSTRING};
    use windows::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
    unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(what), None, None, SW_SHOWNORMAL) };
}

fn reveal(path: &std::path::Path) {
    use std::os::windows::process::CommandExt;
    let _ = std::process::Command::new("explorer.exe").raw_arg(format!("/select,\"{}\"", path.display())).spawn();
}

/// Shows the Windows file dialog. `None` means that the user cancelled it.
fn pick_file(owner: isize) -> Result<Option<PathBuf>, String> {
    use windows::core::w;
    use windows::Win32::System::Com::*;
    use windows::Win32::UI::Shell::{Common::COMDLG_FILTERSPEC, *};
    use windows::Win32::Foundation::{ERROR_CANCELLED, HWND};
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let run = || -> windows::core::Result<PathBuf> {
            let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL)?;
            d.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: w!("Documents and offline packs"), pszSpec: w!("*.pdf;*.docx;*.txt;*.zip") }])?;
            d.Show(Some(HWND(owner as _)))?;
            let name = d.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
            let path = name.to_string().unwrap_or_default();
            CoTaskMemFree(Some(name.0 as _));
            Ok(path.into())
        };
        let picked = run();
        CoUninitialize();
        match picked {
            Ok(p) => Ok(Some(p)),
            Err(e) if e.code() == ERROR_CANCELLED.to_hresult() => Ok(None),
            Err(e) => Err(format!("The file window could not be opened: {}", e.message())),
        }
    }
}

/// The page can only talk to this program, never to the internet.
const CSP: &str = "default-src 'none'; script-src 'self' 'wasm-unsafe-eval' 'unsafe-eval'; worker-src 'self'; style-src 'self'; \
    img-src 'self' data:; connect-src 'self'; media-src blob:";

fn reply(status: u16, kind: &str, body: impl Into<Body>) -> Response<Body> {
    Response::builder()
        .status(status)
        .header("Content-Type", kind)
        .header("Content-Security-Policy", CSP)
        .header("Cache-Control", "no-store")
        .body(body.into())
        .unwrap()
}

pub fn handle(app: &Arc<App>, r: Request<Vec<u8>>) -> Response<Body> {
    let path = r.uri().path();
    let file = |kind: &str, bytes: &'static [u8]| reply(200, kind, bytes);
    const JS: &str = "text/javascript; charset=utf-8";
    match path {
        "/" => return file("text/html; charset=utf-8", include_bytes!("../ui/index.html")),
        "/style.css" => return file("text/css; charset=utf-8", include_bytes!("../ui/style.css")),
        "/app.js" => return file(JS, include_bytes!("../ui/app.js")),
        "/mt.js" => return file(JS, include_bytes!("../ui/mt.js")),
        "/mt/translator-worker.js" => return file(JS, include_bytes!("../ui/mt/translator-worker.js")),
        "/mt/bergamot-translator-worker.js" => return file(JS, include_bytes!("../ui/mt/bergamot-translator-worker.js")),
        "/mt/bergamot-translator-worker.wasm" => {
            return file("application/wasm", include_bytes!("../ui/mt/bergamot-translator-worker.wasm"))
        }
        _ => {}
    }
    if let Some(name) = path.strip_prefix("/models/") {
        let safe = name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '/')) && !name.contains("..");
        return match std::fs::read(app.data.join("models").join(name)) {
            Ok(b) if safe => reply(200, "application/octet-stream", b),
            _ => reply(404, "text/plain", &b"missing"[..]),
        };
    }
    let Some(cmd) = path.strip_prefix("/api/") else { return reply(404, "text/plain", &b"missing"[..]) };
    let v: Value = serde_json::from_slice(r.body()).unwrap_or(Value::Null);
    if matches!(cmd, "recording" | "google-voice") {
        let text = |k: &str| v[k].as_str().unwrap_or("");
        let sound = if !app.settings().online {
            Err("Online mode is off".into())
        } else if cmd == "recording" {
            app.online.recording_audio(text("file"))
        } else {
            app.online.google_voice(text("text"), text("lang"), text("accent") == "uk")
        };
        return match sound {
            Ok(b) => {
                let kind = if b.starts_with(b"OggS") { "audio/ogg" } else if b.starts_with(b"RIFF") { "audio/wav" } else { "audio/mpeg" };
                reply(200, kind, b)
            }
            Err(e) => reply(500, "text/plain; charset=utf-8", e.into_bytes()),
        };
    }
    if cmd == "speak" {
        return match speech::speak(v["text"].as_str().unwrap_or(""), v["lang"].as_str().unwrap_or("")) {
            Ok(wav) => reply(200, "audio/wav", wav),
            Err(e) => reply(500, "text/plain; charset=utf-8", e.into_bytes()),
        };
    }
    match app.call(cmd, &v) {
        Ok(v) => reply(200, "application/json", v.to_string().into_bytes()),
        Err(e) => reply(500, "text/plain; charset=utf-8", e.into_bytes()),
    }
}
