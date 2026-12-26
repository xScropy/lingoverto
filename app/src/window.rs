//! The translation window: a frameless WebView2 card.
use crate::api::{self, App};
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use tao::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use tao::event_loop::EventLoopWindowTarget;
use tao::platform::windows::{WindowBuilderExtWindows, WindowExtWindows};
use tao::window::{Icon, Window, WindowBuilder};
use windows::Win32::Foundation::POINT;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, GetForegroundWindow};
use wry::{DragDropEvent, MemoryUsageLevel, WebContext, WebView, WebViewBuilder, WebViewBuilderExtWindows, WebViewExtWindows};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mode {
    Card,
    Document,
}

const START_HEIGHT: f64 = 420.0;
const DOC_SIZE: (f64, f64) = (980.0, 700.0);

/// Turns off WebView2's background services. The page itself never
/// needs the internet; online requests are made by this program.
const BROWSER_ARGS: &str = concat!(
    "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,DnsOverHttps,OptimizationHints ",
    "--disable-background-networking --disable-component-update --disable-sync --disable-domain-reliability --no-pings ",
    "--host-resolver-rules=\"MAP * ~NOTFOUND, EXCLUDE 127.0.0.1\"",
);

pub struct Ui {
    window: Window,
    webview: WebView,
    pub pinned: bool,
    popup: bool,
    mode: Mode,
    /// Width of the card and zoom of its content.
    look: (f64, f64),
    /// Messages wait here until the page says it is ready.
    queue: Rc<RefCell<Vec<String>>>,
    ready: Rc<Cell<bool>>,
}

impl Ui {
    pub fn new(target: &EventLoopWindowTarget<crate::Msg>, app: &Arc<App>) -> Result<Self, Box<dyn std::error::Error>> {
        let look = app.settings().look();
        let window = WindowBuilder::new()
            .with_title("Lingoverto")
            .with_window_icon(Icon::from_rgba(include_bytes!("../assets/icon32.rgba").to_vec(), 32, 32).ok())
            .with_inner_size(LogicalSize::new(look.0 * look.1, START_HEIGHT))
            .with_min_inner_size(LogicalSize::new(360.0, 200.0))
            .with_decorations(false)
            .with_undecorated_shadow(true)
            .with_always_on_top(true)
            .with_visible(false)
            .build(target)?;
        let mut context = WebContext::new(Some(new_browser_dir(&app.user_dir.join("webview"))));
        app.hwnd.store(window.hwnd(), std::sync::atomic::Ordering::Relaxed);
        let handler = app.clone();
        let dropped = app.clone();
        let (queue, ready) = (Rc::new(RefCell::new(Vec::new())), Rc::new(Cell::new(false)));
        let webview = WebViewBuilder::new_with_web_context(&mut context)
            .with_asynchronous_custom_protocol("lingoverto".into(), move |_, request, responder| {
                // Lookups, speech and online requests must never block the window.
                let app = handler.clone();
                std::thread::spawn(move || responder.respond(api::handle(&app, request)));
            })
            .with_drag_drop_handler(move |e| {
                match e {
                    DragDropEvent::Enter { .. } => dropped.to_page(serde_json::json!({ "type": "drag", "on": true })),
                    DragDropEvent::Leave => dropped.to_page(serde_json::json!({ "type": "drag", "on": false })),
                    DragDropEvent::Drop { paths, .. } => {
                        dropped.to_page(serde_json::json!({ "type": "drag", "on": false }));
                        if let Some(p) = paths.into_iter().next() {
                            dropped.open_document(p);
                        }
                    }
                    _ => {}
                }
                true
            })
            .with_ipc_handler({
                let (app, ready) = (app.clone(), ready.clone());
                move |r| {
                    if r.body() == "ready" {
                        ready.set(true);
                        app.to_page(serde_json::json!({ "type": "flush" }));
                    }
                }
            })
            .with_navigation_handler(|url| url.starts_with("https://lingoverto.localhost/"))
            .with_new_window_req_handler(|_, _| wry::NewWindowResponse::Deny)
            .with_https_scheme(true)
            .with_additional_browser_args(BROWSER_ARGS)
            .with_default_context_menus(cfg!(debug_assertions))
            .with_browser_accelerator_keys(cfg!(debug_assertions))
            .with_url("lingoverto://localhost/")
            .build(&window)?;
        webview.zoom(look.1)?;
        Ok(Self { window, webview, pinned: false, popup: true, mode: Mode::Card, look, queue, ready })
    }

    pub fn send(&self, v: &serde_json::Value) {
        self.send_raw(&v.to_string());
    }

    pub fn send_raw(&self, json: &str) {
        self.queue.borrow_mut().push(json.to_string());
        if self.ready.get() {
            for m in self.queue.borrow_mut().drain(..) {
                let _ = self.webview.evaluate_script(&format!("receive({m})"));
            }
        }
    }

    pub fn closes_on_blur(&self) -> bool {
        self.popup && !self.pinned && self.mode == Mode::Card && self.is_visible()
    }

    pub fn is_visible(&self) -> bool {
        self.window.is_visible()
    }

    pub fn is_front(&self) -> bool {
        unsafe { GetForegroundWindow() }.0 as isize == self.window.hwnd()
    }

    pub fn drag(&self) {
        let _ = self.window.drag_window();
    }

    pub fn hide(&mut self) {
        self.window.set_visible(false);
        let _ = self.webview.set_visible(false);
        let _ = self.webview.set_memory_usage_level(MemoryUsageLevel::Low);
        self.send(&serde_json::json!({ "type": "hidden" }));
    }

    fn reveal(&self) {
        let _ = self.webview.set_memory_usage_level(MemoryUsageLevel::Normal);
        let _ = self.webview.set_visible(true);
        self.window.set_visible(true);
        self.window.set_minimized(false);
        self.window.set_focus();
        let _ = self.webview.focus();
    }

    /// Opens beside the mouse, as after Ctrl+C+C.
    pub fn show_popup(&mut self) {
        // A window the user pinned or placed keeps its position.
        if !(self.is_visible() && self.pinned) {
            self.popup = true;
            self.set_mode(Mode::Card);
            let mut p = POINT::default();
            let _ = unsafe { GetCursorPos(&mut p) };
            self.place(p.x + 14, p.y + 18, p);
        }
        self.reveal();
    }

    /// Opens in the middle of the screen and stays when other windows are used,
    /// so that files can be dragged onto it.
    pub fn show_window(&mut self) {
        if !self.is_visible() {
            self.popup = false;
            let mut p = POINT::default();
            let _ = unsafe { GetCursorPos(&mut p) };
            let (area, size) = (work_area(p), self.window.outer_size());
            let x = (area.left + area.right - size.width as i32) / 2;
            let y = (area.top + area.bottom - size.height as i32) / 2;
            self.place(x, y, p);
        }
        self.reveal();
    }

    /// Moves the window, keeping it inside the monitor that holds `on`.
    fn place(&self, x: i32, y: i32, on: POINT) {
        let (area, size) = (work_area(on), self.window.outer_size());
        let x = x.min(area.right - size.width as i32).max(area.left);
        let y = y.min(area.bottom - size.height as i32).max(area.top);
        self.window.set_outer_position(PhysicalPosition::new(x, y));
    }

    fn keep_on_screen(&self) {
        if let Ok(p) = self.window.outer_position() {
            self.place(p.x, p.y, POINT { x: p.x, y: p.y });
        }
    }

    pub fn set_mode(&mut self, mode: Mode) {
        if self.mode == mode {
            return;
        }
        self.mode = mode;
        let card = mode == Mode::Card;
        self.window.set_always_on_top(card);
        self.window.set_inner_size(if card { LogicalSize::new(self.look.0 * self.look.1, START_HEIGHT) } else { LogicalSize::new(DOC_SIZE.0, DOC_SIZE.1) });
        self.keep_on_screen();
    }

    pub fn set_look(&mut self, width: f64, zoom: f64) {
        if self.look == (width, zoom) {
            return;
        }
        self.look = (width, zoom);
        let _ = self.webview.zoom(zoom);
        if self.mode == Mode::Card {
            let height = self.window.inner_size().height;
            let width = (width * zoom * self.window.scale_factor()).round() as u32;
            self.window.set_inner_size(PhysicalSize::new(width, height));
            self.keep_on_screen();
        }
    }

    /// Grows or shrinks the card to its content.
    pub fn fit(&self, height: f64) {
        if self.mode != Mode::Card || !height.is_finite() {
            return;
        }
        let scale = self.window.scale_factor();
        let h = ((height * self.look.1).clamp(200.0, 640.0 * self.look.1.max(1.0)) * scale).round() as u32;
        let now = self.window.inner_size();
        if now.height != h {
            self.window.set_inner_size(PhysicalSize::new(now.width, h));
            self.keep_on_screen();
        }
    }
}

/// WebView2 has a built-in Microsoft account sign-in that opens a connection
/// of its own, almost always when a browser folder is used again. There is no
/// switch against it and a new folder prevents most, not all, of these. It
/// never carries the user's text: the page can only talk to this program.
fn new_browser_dir(parent: &Path) -> PathBuf {
    for old in std::fs::read_dir(parent).into_iter().flatten().flatten() {
        let _ = std::fs::remove_dir_all(old.path()); // may still be in use; next time then
    }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
    parent.join(now.to_string())
}

fn work_area(p: POINT) -> windows::Win32::Foundation::RECT {
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let _ = unsafe { GetMonitorInfoW(MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST), &mut info) };
    info.rcWork
}
