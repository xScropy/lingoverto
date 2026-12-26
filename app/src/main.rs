#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! Tray program: Ctrl+C+C opens a small translation window.

mod api;
mod clipboard;
mod dict;
mod docs;
mod hotkey;
mod lang;
mod online;
mod pdf;
mod settings;
mod speech;
mod window;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tao::event::{Event, StartCause, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use window::{Mode, Ui};

/// Once hidden this long, the window is closed to give its memory back.
const UNLOAD_AFTER: Duration = Duration::from_secs(10 * 60);

/// Everything that can ask the main thread for something.
pub enum Msg {
    Hotkey(Option<String>),
    Open,
    Settings,
    Quit,
    /// Another program came to the front.
    FocusLost,
    /// JSON for the page's `receive` function.
    ToPage(String),
    Hide,
    Pin(bool),
    Drag,
    Mode(Mode),
    Height(f64),
    /// Width of the card and zoom of its content.
    Look(f64, f64),
    /// A document is being translated: keep the window alive.
    Busy(bool),
}

/// The folder for `dict.db`, `models/` and settings: the program's own folder,
/// or the project's `data/` during development.
fn data_dir() -> Option<PathBuf> {
    #[cfg(debug_assertions)]
    if std::env::var_os("LINGOVERTO_DATA").is_none() {
        return Some(Path::new(env!("CARGO_MANIFEST_DIR")).join("../data"));
    }
    if let Some(d) = std::env::var_os("LINGOVERTO_DATA") {
        return Some(d.into());
    }
    Some(std::env::current_exe().ok()?.parent()?.to_path_buf())
}

fn fatal(text: &str) -> ! {
    use windows::core::{w, HSTRING};
    use windows::Win32::UI::WindowsAndMessaging::*;
    unsafe { MessageBoxW(None, &HSTRING::from(text), w!("Lingoverto"), MB_OK | MB_ICONERROR) };
    std::process::exit(1)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let [flag, file] = &args[..] {
        if flag == docs::PDF_WORKER {
            std::process::exit(docs::pdf_worker(Path::new(file)));
        }
    }
    if hotkey::wake_running() {
        return;
    }
    let Some(data) = data_dir() else {
        fatal("The program folder could not be found.")
    };
    // Without the offline files the program still works online and explains how to add them.
    let file = data.join("dict.db");
    let dict = file.exists().then(|| {
        dict::Dict::open(&file)
            .unwrap_or_else(|e| fatal(&format!("dict.db is damaged: {e}\n\nReplace it with the one from the offline pack, or delete it.")))
    });

    let event_loop = EventLoopBuilder::<Msg>::with_user_event().build();
    let app = Arc::new(api::App::new(data, dict, event_loop.create_proxy()));

    let proxy = event_loop.create_proxy();
    hotkey::start(move |e| {
        let _ = proxy.send_event(match e {
            hotkey::Event::Translate(text) => Msg::Hotkey(text),
            hotkey::Event::Show => Msg::Open,
            hotkey::Event::Foreground => Msg::FocusLost,
        });
    });

    let menu = Menu::new();
    let (open, prefs, quit) =
        (MenuItem::new("Open translator", true, None), MenuItem::new("Settings", true, None), MenuItem::new("Quit", true, None));
    let _ = menu.append_items(&[&open, &prefs, &PredefinedMenuItem::separator(), &quit]);
    let ids = (open.id().clone(), prefs.id().clone(), quit.id().clone());
    let proxy = event_loop.create_proxy();
    MenuEvent::set_event_handler(Some(Arc::new(move |e: MenuEvent| {
        let msg = match e.id {
            id if id == ids.0 => Msg::Open,
            id if id == ids.1 => Msg::Settings,
            id if id == ids.2 => Msg::Quit,
            _ => return,
        };
        let _ = proxy.send_event(msg);
    })));
    let proxy = event_loop.create_proxy();
    TrayIconEvent::set_event_handler(Some(move |e| {
        if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
            let _ = proxy.send_event(Msg::Open);
        }
    }));

    let hidden_start = args.iter().any(|a| a == "--hidden") && app.settings().welcomed;
    let mut tray = None;
    let mut ui: Option<Ui> = None;
    let mut hidden_at: Option<Instant> = None;
    let mut busy = false;

    event_loop.run(move |event, target, flow| {
        if let Event::NewEvents(StartCause::Init) = event {
            let icon = Icon::from_rgba(include_bytes!("../assets/icon32.rgba").to_vec(), 32, 32).ok();
            let mut b = TrayIconBuilder::new()
                .with_menu(Box::new(menu.clone()))
                .with_menu_on_left_click(false)
                .with_tooltip("Lingoverto: press Ctrl+C+C to translate");
            if let Some(i) = icon {
                b = b.with_icon(i);
            }
            tray = b.build().ok();
            if !hidden_start {
                let _ = app.proxy.send_event(Msg::Open);
            }
        }

        let msg = match event {
            Event::UserEvent(m) => Some(m),
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => Some(Msg::Hide),
            _ => None,
        };
        // Opening messages create the window when it is not there.
        if matches!(msg, Some(Msg::Hotkey(_) | Msg::Open | Msg::Settings)) && ui.is_none() {
            match Ui::new(target, &app) {
                Ok(u) => ui = Some(u),
                Err(e) => fatal(&format!("The window could not be opened: {e}\n\nMicrosoft Edge WebView2 is required.")),
            }
        }
        if let (Some(msg), Some(ui)) = (&msg, ui.as_mut()) {
            match msg {
                Msg::Hotkey(text) => {
                    // A document in progress stays in view instead of being replaced.
                    if !busy {
                        ui.show_popup();
                        ui.send(&serde_json::json!({ "type": "text", "text": text }));
                    } else {
                        ui.show_window();
                    }
                }
                Msg::Open => ui.show_window(),
                Msg::Settings => {
                    ui.show_window();
                    ui.send(&serde_json::json!({ "type": "settings" }));
                }
                Msg::FocusLost => {
                    if ui.closes_on_blur() && !ui.is_front() {
                        ui.hide();
                    }
                }
                Msg::ToPage(js) => ui.send_raw(js),
                Msg::Hide => ui.hide(),
                Msg::Pin(on) => ui.pinned = *on,
                Msg::Drag => ui.drag(),
                Msg::Mode(m) => ui.set_mode(*m),
                Msg::Height(h) => ui.fit(*h),
                Msg::Look(width, zoom) => ui.set_look(*width, *zoom),
                Msg::Busy(b) => busy = *b,
                Msg::Quit => {}
            }
        }
        if let Some(Msg::Quit) = msg {
            ui = None;
            tray = None;
            *flow = ControlFlow::Exit;
            return;
        }

        let visible = ui.as_ref().is_some_and(Ui::is_visible);
        if visible || ui.is_none() || busy {
            hidden_at = None;
        } else if hidden_at.get_or_insert_with(Instant::now).elapsed() >= UNLOAD_AFTER {
            ui = None;
            hidden_at = None;
        }
        *flow = hidden_at.map_or(ControlFlow::Wait, |t| ControlFlow::WaitUntil(t + UNLOAD_AFTER));
        let _ = &tray;
    });
}
