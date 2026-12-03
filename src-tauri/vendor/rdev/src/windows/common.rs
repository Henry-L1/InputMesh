use crate::rdev::{Button, EventType};
use crate::windows::keyboard::Keyboard;
use crate::windows::keycodes::key_from_code;
use lazy_static::lazy_static;
use std::convert::TryInto;
use std::os::raw::{c_int, c_short};
use std::ptr::null_mut;
use std::sync::Mutex;
use winapi::shared::minwindef::{DWORD, HIWORD, LPARAM, LRESULT, WORD, WPARAM};
use winapi::shared::ntdef::LONG;
use winapi::shared::windef::HHOOK;
use winapi::um::errhandlingapi::GetLastError;
use winapi::um::winuser::{
    GetKeyboardLayout, GetKeyboardState, SetWindowsHookExA, ToUnicodeEx, KBDLLHOOKSTRUCT,
    MSLLHOOKSTRUCT, WHEEL_DELTA, WH_KEYBOARD_LL, WH_MOUSE_LL, WM_KEYDOWN, WM_KEYUP,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEHWHEEL, WM_MOUSEMOVE,
    WM_MOUSEWHEEL, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SYSKEYDOWN, WM_SYSKEYUP, WM_XBUTTONDOWN,
    WM_XBUTTONUP,
};
pub const TRUE: i32 = 1;
pub const FALSE: i32 = 0;

/// Private tag attached to InputMesh events sent through `SendInput`.
///
/// Windows exposes this value unchanged to the low-level mouse and keyboard
/// hooks.  Coordinate matching alone is not reliable on mixed-DPI desktops,
/// so the tag is the authoritative way to prevent injected events from being
/// treated as fresh physical input and sent back to the peer.
pub const INPUTMESH_EXTRA_INFO: usize = 0x494D_4553;

pub static mut HOOK: HHOOK = null_mut();
lazy_static! {
    pub(crate) static ref KEYBOARD: Mutex<Keyboard> = Mutex::new(Keyboard::new().unwrap());
}

pub unsafe fn get_code(lpdata: LPARAM) -> DWORD {
    let kb = *(lpdata as *const KBDLLHOOKSTRUCT);
    kb.vkCode
}
pub unsafe fn get_scan_code(lpdata: LPARAM) -> DWORD {
    let kb = *(lpdata as *const KBDLLHOOKSTRUCT);
    kb.scanCode
}
pub unsafe fn get_point(lpdata: LPARAM) -> (LONG, LONG) {
    let mouse = *(lpdata as *const MSLLHOOKSTRUCT);
    (mouse.pt.x, mouse.pt.y)
}
// https://docs.microsoft.com/en-us/previous-versions/windows/desktop/legacy/ms644986(v=vs.85)
/// confusingly, this function returns a WORD (unsigned), but may be
/// interpreted as either signed or unsigned depending on context
pub unsafe fn get_delta(lpdata: LPARAM) -> WORD {
    let mouse = *(lpdata as *const MSLLHOOKSTRUCT);
    HIWORD(mouse.mouseData)
}
pub unsafe fn get_button_code(lpdata: LPARAM) -> WORD {
    let mouse = *(lpdata as *const MSLLHOOKSTRUCT);
    HIWORD(mouse.mouseData)
}

pub unsafe fn is_inputmesh_mouse_event(lpdata: LPARAM) -> bool {
    let mouse = *(lpdata as *const MSLLHOOKSTRUCT);
    mouse.dwExtraInfo == INPUTMESH_EXTRA_INFO
}

pub unsafe fn is_inputmesh_keyboard_event(lpdata: LPARAM) -> bool {
    let keyboard = *(lpdata as *const KBDLLHOOKSTRUCT);
    keyboard.dwExtraInfo == INPUTMESH_EXTRA_INFO
}

pub unsafe fn is_inputmesh_event(param: WPARAM, lpdata: LPARAM) -> bool {
    match param.try_into() {
        Ok(WM_KEYDOWN) | Ok(WM_SYSKEYDOWN) | Ok(WM_KEYUP) | Ok(WM_SYSKEYUP) => {
            is_inputmesh_keyboard_event(lpdata)
        }
        Ok(WM_LBUTTONDOWN) | Ok(WM_LBUTTONUP) | Ok(WM_MBUTTONDOWN) | Ok(WM_MBUTTONUP)
        | Ok(WM_RBUTTONDOWN) | Ok(WM_RBUTTONUP) | Ok(WM_XBUTTONDOWN) | Ok(WM_XBUTTONUP)
        | Ok(WM_MOUSEMOVE) | Ok(WM_MOUSEWHEEL) | Ok(WM_MOUSEHWHEEL) => {
            is_inputmesh_mouse_event(lpdata)
        }
        _ => false,
    }
}

pub unsafe fn convert(param: WPARAM, lpdata: LPARAM) -> Option<EventType> {
    match param.try_into() {
        Ok(WM_KEYDOWN) | Ok(WM_SYSKEYDOWN) => {
            let code = get_code(lpdata);
            let key = key_from_code(code as u16);
            Some(EventType::KeyPress(key))
        }
        Ok(WM_KEYUP) | Ok(WM_SYSKEYUP) => {
            let code = get_code(lpdata);
            let key = key_from_code(code as u16);
            Some(EventType::KeyRelease(key))
        }
        Ok(WM_LBUTTONDOWN) => Some(EventType::ButtonPress(Button::Left)),
        Ok(WM_LBUTTONUP) => Some(EventType::ButtonRelease(Button::Left)),
        Ok(WM_MBUTTONDOWN) => Some(EventType::ButtonPress(Button::Middle)),
        Ok(WM_MBUTTONUP) => Some(EventType::ButtonRelease(Button::Middle)),
        Ok(WM_RBUTTONDOWN) => Some(EventType::ButtonPress(Button::Right)),
        Ok(WM_RBUTTONUP) => Some(EventType::ButtonRelease(Button::Right)),
        Ok(WM_XBUTTONDOWN) => {
            let code = get_button_code(lpdata) as u8;
            Some(EventType::ButtonPress(Button::Unknown(code)))
        }
        Ok(WM_XBUTTONUP) => {
            let code = get_button_code(lpdata) as u8;
            Some(EventType::ButtonRelease(Button::Unknown(code)))
        }
        Ok(WM_MOUSEMOVE) => {
            let (x, y) = get_point(lpdata);
            Some(EventType::MouseMove {
                x: x as f64,
                y: y as f64,
            })
        }
        Ok(WM_MOUSEWHEEL) => {
            let delta = get_delta(lpdata) as c_short;
            Some(EventType::Wheel {
                delta_x: 0,
                delta_y: (delta / WHEEL_DELTA) as i64,
            })
        }
        Ok(WM_MOUSEHWHEEL) => {
            let delta = get_delta(lpdata) as c_short;
            Some(EventType::Wheel {
                delta_x: (delta / WHEEL_DELTA) as i64,
                delta_y: 0,
            })
        }
        _ => None,
    }
}

/// Translates a physical key press into the character it produces on the
/// active keyboard layout. Modifier keys and keys without a character return
/// `None`.
pub unsafe fn to_unicode(vk: DWORD, scan: DWORD) -> Option<String> {
    let mut state = [0u8; 256];
    if GetKeyboardState(state.as_mut_ptr()) == 0 {
        return None;
    }
    let layout = GetKeyboardLayout(0);
    let mut buffer = [0u16; 8];
    let count = ToUnicodeEx(
        vk,
        scan,
        state.as_ptr(),
        buffer.as_mut_ptr(),
        buffer.len() as i32,
        0,
        layout,
    );
    if count > 0 {
        return Some(String::from_utf16_lossy(&buffer[..count as usize]));
    }
    if count < 0 {
        // A dead key is pending in the layout. Repeating the lookup consumes
        // it so that the next key is translated on its own.
        let mut discard = [0u16; 8];
        ToUnicodeEx(
            vk,
            scan,
            state.as_ptr(),
            discard.as_mut_ptr(),
            discard.len() as i32,
            0,
            layout,
        );
    }
    None
}

type RawCallback = unsafe extern "system" fn(code: c_int, param: WPARAM, lpdata: LPARAM) -> LRESULT;
pub enum HookError {
    Mouse(DWORD),
    Key(DWORD),
}

pub unsafe fn set_key_hook(callback: RawCallback) -> Result<(), HookError> {
    let hook = SetWindowsHookExA(WH_KEYBOARD_LL, Some(callback), null_mut(), 0);

    if hook.is_null() {
        let error = GetLastError();
        return Err(HookError::Key(error));
    }
    HOOK = hook;
    Ok(())
}

pub unsafe fn set_mouse_hook(callback: RawCallback) -> Result<(), HookError> {
    let hook = SetWindowsHookExA(WH_MOUSE_LL, Some(callback), null_mut(), 0);
    if hook.is_null() {
        let error = GetLastError();
        return Err(HookError::Mouse(error));
    }
    HOOK = hook;
    Ok(())
}
