use crate::rdev::{Button, EventType, Key, SimulateError};
use crate::windows::common::INPUTMESH_EXTRA_INFO;
use crate::windows::keycodes::code_from_key;
use crate::windows::scancodes::scan_from_key;
use std::convert::TryFrom;
use std::mem::size_of;
use winapi::ctypes::{c_int, c_short};
use winapi::shared::minwindef::{DWORD, UINT, WORD};
use winapi::shared::ntdef::LONG;
use winapi::um::winuser::{
    GetSystemMetrics, INPUT_u, SendInput, INPUT, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT,
    KEYEVENTF_KEYUP, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_HWHEEL, MOUSEEVENTF_LEFTDOWN,
    MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_MOVE,
    MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_VIRTUALDESK, MOUSEEVENTF_WHEEL,
    MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, MOUSEINPUT, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN,
    SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, WHEEL_DELTA,
};
/// Not defined in win32 but define here for clarity
static KEYEVENTF_KEYDOWN: DWORD = 0;
/// Marks a key stroke that carries a hardware scan code instead of a virtual
/// key. The input method framework of Windows only sees such a key stroke as
/// a real key press.
static KEYEVENTF_EXTENDEDKEY: DWORD = 0x0001;
static KEYEVENTF_SCANCODE: DWORD = 0x0008;
/// Sends a character directly instead of a virtual key code. The character
/// reaches the focused window without the active input method seeing it.
static KEYEVENTF_UNICODE: DWORD = 0x0004;

fn sim_mouse_event(flags: DWORD, data: DWORD, dx: LONG, dy: LONG) -> Result<(), SimulateError> {
    let mut union: INPUT_u = unsafe { std::mem::zeroed() };
    let inner_union = unsafe { union.mi_mut() };
    *inner_union = MOUSEINPUT {
        dx,
        dy,
        mouseData: data,
        dwFlags: flags,
        time: 0,
        dwExtraInfo: INPUTMESH_EXTRA_INFO,
    };
    let mut input = [INPUT {
        type_: INPUT_MOUSE,
        u: union,
    }; 1];
    let value = unsafe {
        SendInput(
            input.len() as UINT,
            input.as_mut_ptr(),
            size_of::<INPUT>() as c_int,
        )
    };
    if value != 1 {
        Err(SimulateError)
    } else {
        Ok(())
    }
}

fn sim_keyboard_event(flags: DWORD, vk: WORD, scan: WORD) -> Result<(), SimulateError> {
    let mut union: INPUT_u = unsafe { std::mem::zeroed() };
    let inner_union = unsafe { union.ki_mut() };
    *inner_union = KEYBDINPUT {
        wVk: vk,
        wScan: scan,
        dwFlags: flags,
        time: 0,
        dwExtraInfo: INPUTMESH_EXTRA_INFO,
    };
    let mut input = [INPUT {
        type_: INPUT_KEYBOARD,
        u: union,
    }; 1];
    let value = unsafe {
        SendInput(
            input.len() as UINT,
            input.as_mut_ptr(),
            size_of::<INPUT>() as c_int,
        )
    };
    if value != 1 {
        Err(SimulateError)
    } else {
        Ok(())
    }
}

/// Sends a key stroke that carries the hardware scan code of the key.
///
/// The virtual key is left empty on purpose: Windows derives the virtual key
/// from the scan code and the active keyboard layout, exactly as it does for
/// a real keyboard. The input method framework only reacts to a key stroke
/// that arrives in this form, so a shortcut such as Ctrl+Space reaches the
/// Microsoft IME.
fn sim_scancode_event(scan: WORD, extended: bool, up: bool) -> Result<(), SimulateError> {
    let mut flags = KEYEVENTF_SCANCODE;
    if extended {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    if up {
        flags |= KEYEVENTF_KEYUP;
    }
    sim_keyboard_event(flags, 0, scan)
}

pub fn simulate(event_type: &EventType) -> Result<(), SimulateError> {
    match event_type {
        EventType::KeyPress(key) => {
            match scan_from_key(*key) {
                Some((scan, extended)) => sim_scancode_event(scan, extended, false),
                None => {
                    let code = code_from_key(*key).ok_or(SimulateError)?;
                    sim_keyboard_event(KEYEVENTF_KEYDOWN, code, 0)
                }
            }
        }
        EventType::KeyRelease(key) => {
            match scan_from_key(*key) {
                Some((scan, extended)) => sim_scancode_event(scan, extended, true),
                None => {
                    let code = code_from_key(*key).ok_or(SimulateError)?;
                    sim_keyboard_event(KEYEVENTF_KEYUP, code, 0)
                }
            }
        }
        EventType::ButtonPress(button) => match button {
            Button::Left => sim_mouse_event(MOUSEEVENTF_LEFTDOWN, 0, 0, 0),
            Button::Middle => sim_mouse_event(MOUSEEVENTF_MIDDLEDOWN, 0, 0, 0),
            Button::Right => sim_mouse_event(MOUSEEVENTF_RIGHTDOWN, 0, 0, 0),
            Button::Unknown(code) => sim_mouse_event(MOUSEEVENTF_XDOWN, (*code).into(), 0, 0),
        },
        EventType::ButtonRelease(button) => match button {
            Button::Left => sim_mouse_event(MOUSEEVENTF_LEFTUP, 0, 0, 0),
            Button::Middle => sim_mouse_event(MOUSEEVENTF_MIDDLEUP, 0, 0, 0),
            Button::Right => sim_mouse_event(MOUSEEVENTF_RIGHTUP, 0, 0, 0),
            Button::Unknown(code) => sim_mouse_event(MOUSEEVENTF_XUP, (*code).into(), 0, 0),
        },
        EventType::Wheel { delta_x, delta_y } => {
            if *delta_x != 0 {
                sim_mouse_event(
                    MOUSEEVENTF_HWHEEL,
                    (c_short::try_from(*delta_x).map_err(|_| SimulateError)? * WHEEL_DELTA) as u32,
                    0,
                    0,
                )?;
            }

            if *delta_y != 0 {
                sim_mouse_event(
                    MOUSEEVENTF_WHEEL,
                    (c_short::try_from(*delta_y).map_err(|_| SimulateError)? * WHEEL_DELTA) as u32,
                    0,
                    0,
                )?;
            }
            Ok(())
        }
        EventType::MouseMove { x, y } => {
            let left = unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) };
            let top = unsafe { GetSystemMetrics(SM_YVIRTUALSCREEN) };
            let width = unsafe { GetSystemMetrics(SM_CXVIRTUALSCREEN) };
            let height = unsafe { GetSystemMetrics(SM_CYVIRTUALSCREEN) };
            if width <= 1 || height <= 1 || !x.is_finite() || !y.is_finite() {
                return Err(SimulateError);
            }

            let normalized_x = (((*x).round() as i64 - i64::from(left)) * 65_535
                / i64::from(width - 1))
            .clamp(0, 65_535) as LONG;
            let normalized_y = (((*y).round() as i64 - i64::from(top)) * 65_535
                / i64::from(height - 1))
            .clamp(0, 65_535) as LONG;

            sim_mouse_event(
                MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
                0,
                normalized_x,
                normalized_y,
            )
        }
    }
}

/// Posts a key press that carries an explicit character.
///
/// The character is delivered as a Unicode message, so the input method of
/// the receiving window cannot reinterpret the key stroke as a composition.
pub fn simulate_key_with_text(key: Key, text: &str) -> Result<(), SimulateError> {
    let _ = key;
    let units: Vec<u16> = text.encode_utf16().collect();
    if units.is_empty() {
        return Err(SimulateError);
    }
    for unit in units {
        sim_unicode_event(unit, false)?;
        sim_unicode_event(unit, true)?;
    }
    Ok(())
}

fn sim_unicode_event(unit: u16, up: bool) -> Result<(), SimulateError> {
    let mut union: INPUT_u = unsafe { std::mem::zeroed() };
    let inner_union = unsafe { union.ki_mut() };
    *inner_union = KEYBDINPUT {
        wVk: 0,
        wScan: unit,
        dwFlags: KEYEVENTF_UNICODE | if up { KEYEVENTF_KEYUP } else { 0 },
        time: 0,
        dwExtraInfo: INPUTMESH_EXTRA_INFO,
    };
    let mut input = [INPUT {
        type_: INPUT_KEYBOARD,
        u: union,
    }; 1];
    let value = unsafe {
        SendInput(
            input.len() as UINT,
            input.as_mut_ptr(),
            size_of::<INPUT>() as c_int,
        )
    };
    if value != 1 {
        Err(SimulateError)
    } else {
        Ok(())
    }
}
