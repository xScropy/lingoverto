//! Detects Ctrl+C pressed twice in a row, anywhere in Windows.
//!
//! Uses Raw Input rather than a keyboard hook: it only observes, so it can
//! neither delay nor swallow the user's typing. Nothing but the state of
//! Ctrl and C is looked at, and nothing is stored.
use std::cell::RefCell;
use std::time::Duration;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Accessibility::{SetWinEventHook, HWINEVENTHOOK};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Input::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const CLASS: PCWSTR = w!("LingovertoHotkeyWindow");
const WM_SHOW: u32 = WM_APP + 1;
const GAP_MS: u32 = 500;

pub enum Event {
    /// Ctrl+C+C, with the text it copied, if any.
    Translate(Option<String>),
    /// The program was started a second time.
    Show,
    /// Another window came to the front.
    Foreground,
}

/// Recognises the double press from a stream of key events.
#[derive(Default)]
struct DoubleC {
    c_down: bool,
    first: Option<u32>,
}

enum Press {
    None,
    First,
    Double,
}

impl DoubleC {
    fn key(&mut self, vk: u16, down: bool, ctrl_only: bool, time: u32) -> Press {
        if vk != VK_C.0 {
            let modifier = [VK_CONTROL.0, VK_LCONTROL.0, VK_RCONTROL.0].contains(&vk);
            if down && !modifier {
                self.first = None;
            }
            return Press::None;
        }
        let repeat = down && self.c_down; // held key
        self.c_down = down;
        if !down || repeat {
            return Press::None;
        }
        if !ctrl_only {
            self.first = None;
            return Press::None;
        }
        match self.first.take() {
            Some(t) if time.wrapping_sub(t) <= GAP_MS => Press::Double,
            _ => {
                self.first = Some(time);
                Press::First
            }
        }
    }
}

type Callback = Box<dyn Fn(Event) + Send>;
thread_local! {
    static STATE: RefCell<Option<(DoubleC, u32, Callback)>> = const { RefCell::new(None) };
}

/// Asks an already running copy to show itself. Returns false if there is none.
pub fn wake_running() -> bool {
    unsafe {
        match FindWindowExW(Some(HWND_MESSAGE), None, CLASS, None) {
            Ok(h) => {
                let mut pid = 0;
                GetWindowThreadProcessId(h, Some(&mut pid));
                let _ = AllowSetForegroundWindow(pid);
                PostMessageW(Some(h), WM_SHOW, WPARAM(0), LPARAM(0)).is_ok()
            }
            Err(_) => false,
        }
    }
}

pub fn start(callback: impl Fn(Event) + Send + 'static) {
    std::thread::spawn(move || {
        STATE.with(|s| *s.borrow_mut() = Some((DoubleC::default(), 0, Box::new(callback))));
        if let Err(e) = unsafe { run() } {
            eprintln!("Ctrl+C+C is unavailable: {e}");
        }
    });
}

unsafe fn run() -> windows::core::Result<()> {
    let instance = GetModuleHandleW(None)?.into();
    let class = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: instance, lpszClassName: CLASS, ..Default::default() };
    RegisterClassW(&class);
    let hwnd = CreateWindowExW(
        WINDOW_EX_STYLE(0), CLASS, None, WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, Some(instance), None,
    )?;
    let keyboard = RAWINPUTDEVICE { usUsagePage: 1, usUsage: 6, dwFlags: RIDEV_INPUTSINK, hwndTarget: hwnd };
    RegisterRawInputDevices(&[keyboard], size_of::<RAWINPUTDEVICE>() as u32)?;
    SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, None, Some(foreground), 0, 0, WINEVENT_OUTOFCONTEXT);
    let mut msg = MSG::default();
    while GetMessageW(&mut msg, None, 0, 0).as_bool() {
        DispatchMessageW(&msg);
    }
    Ok(())
}

extern "system" fn foreground(_: HWINEVENTHOOK, _: u32, _: HWND, _: i32, _: i32, _: u32, _: u32) {
    emit(Event::Foreground);
}

extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_INPUT => unsafe {
            let mut raw = RAWINPUT::default();
            let mut size = size_of::<RAWINPUT>() as u32;
            let n = GetRawInputData(
                HRAWINPUT(lp.0 as _), RID_INPUT, Some(&mut raw as *mut _ as _), &mut size, size_of::<RAWINPUTHEADER>() as u32,
            );
            if n != u32::MAX && raw.header.dwType == RIM_TYPEKEYBOARD.0 {
                let k = raw.data.keyboard;
                on_key(k.VKey, k.Flags as u32 & RI_KEY_BREAK == 0, GetMessageTime() as u32);
            }
        },
        WM_SHOW => emit(Event::Show),
        _ => {}
    }
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

fn on_key(vk: u16, down: bool, time: u32) {
    let held = |k: VIRTUAL_KEY| unsafe { GetAsyncKeyState(k.0 as i32) } < 0;
    let ctrl_only = held(VK_CONTROL) && !held(VK_SHIFT) && !held(VK_MENU) && !held(VK_LWIN) && !held(VK_RWIN);
    let before = STATE.with(|s| {
        let mut s = s.borrow_mut();
        let (keys, seq, _) = s.as_mut()?;
        match keys.key(vk, down, ctrl_only, time) {
            Press::First => {
                *seq = crate::clipboard::sequence();
                None
            }
            Press::Double => Some(*seq),
            Press::None => None,
        }
    });
    if let Some(before) = before {
        // Wait until the program in front has really copied something. If the
        // clipboard never changes, its old content is not what was asked for.
        let mut text = None;
        for _ in 0..20 {
            std::thread::sleep(Duration::from_millis(25));
            if crate::clipboard::sequence() != before {
                std::thread::sleep(Duration::from_millis(40));
                text = crate::clipboard::read();
                break;
            }
        }
        emit(Event::Translate(text));
    }
}

fn emit(e: Event) {
    STATE.with(|s| {
        if let Some((_, _, cb)) = s.borrow().as_ref() {
            cb(e)
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fires(events: &[(u16, bool, bool, u32)]) -> bool {
        let mut d = DoubleC::default();
        events.iter().any(|&(vk, down, ctrl, t)| matches!(d.key(vk, down, ctrl, t), Press::Double))
    }
    const C: u16 = VK_C.0;

    #[test]
    fn two_quick_presses_fire() {
        assert!(fires(&[(C, true, true, 0), (C, false, true, 60), (C, true, true, 200)]));
    }

    #[test]
    fn other_input_does_not_fire() {
        assert!(!fires(&[(C, true, true, 0), (C, false, true, 60), (C, true, true, 900)]), "too slow");
        assert!(!fires(&[(C, true, true, 0), (C, true, true, 30), (C, true, true, 60)]), "held key");
        assert!(!fires(&[(C, true, false, 0), (C, false, false, 50), (C, true, false, 100)]), "typing cc");
        assert!(!fires(&[(C, true, true, 0), (C, false, true, 50), (VK_V.0, true, true, 90), (C, true, true, 200)]), "Ctrl+C, V, C");
    }

    #[test]
    fn releasing_ctrl_between_presses_still_fires() {
        let ctrl = VK_CONTROL.0;
        assert!(fires(&[(C, true, true, 0), (C, false, true, 50), (ctrl, false, false, 80), (ctrl, true, true, 150), (C, true, true, 250)]));
    }
}
