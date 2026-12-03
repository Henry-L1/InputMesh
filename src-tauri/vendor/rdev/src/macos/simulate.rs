use crate::rdev::{Button, EventType, SimulateError};
use core_graphics::event::{
    CGEvent, CGEventFlags, CGEventTapLocation, CGEventType, CGMouseButton, ScrollEventUnit,
};
use core_graphics::event_source::{CGEventSource, CGEventSourceStateID};
use core_graphics::geometry::CGPoint;
use lazy_static::lazy_static;
use std::collections::HashSet;
use std::convert::TryInto;
use std::sync::Mutex;

use crate::macos::keycodes::code_from_key;
use crate::macos::SYNTHETIC_EVENT_MARKER;
use crate::rdev::Key;

lazy_static! {
    static ref PRESSED_MOUSE_BUTTONS: Mutex<HashSet<Button>> = Mutex::new(HashSet::new());
    /// The modifier keys that this process has injected and that are still
    /// held down.
    ///
    /// macOS reads the modifier state of an event from its flags and not
    /// from the state of the event source. A source that is created for the
    /// HID system only knows the modifiers of the real keyboard, so an
    /// injected control key would never reach the following key stroke.
    static ref PRESSED_MODIFIERS: Mutex<HashSet<Key>> = Mutex::new(HashSet::new());
}

/// The flag that a modifier key adds to the events that follow it.
fn modifier_flag(key: Key) -> Option<CGEventFlags> {
    Some(match key {
        Key::ControlLeft | Key::ControlRight => CGEventFlags::CGEventFlagControl,
        Key::ShiftLeft | Key::ShiftRight => CGEventFlags::CGEventFlagShift,
        Key::Alt | Key::AltGr => CGEventFlags::CGEventFlagAlternate,
        Key::MetaLeft | Key::MetaRight => CGEventFlags::CGEventFlagCommand,
        _ => return None,
    })
}

/// Collects the flags of all modifier keys that are currently held down.
fn modifier_flags(modifiers: &HashSet<Key>) -> CGEventFlags {
    modifiers
        .iter()
        .filter_map(|key| modifier_flag(*key))
        .fold(CGEventFlags::CGEventFlagNull, |flags, flag| flags | flag)
}

fn mouse_move_event_type(pressed: &HashSet<Button>) -> (CGEventType, CGMouseButton) {
    if pressed.contains(&Button::Left) {
        (CGEventType::LeftMouseDragged, CGMouseButton::Left)
    } else if pressed.contains(&Button::Right) {
        (CGEventType::RightMouseDragged, CGMouseButton::Right)
    } else if pressed.contains(&Button::Middle) {
        (CGEventType::OtherMouseDragged, CGMouseButton::Center)
    } else {
        (CGEventType::MouseMoved, CGMouseButton::Left)
    }
}

unsafe fn convert_native_with_source(
    event_type: &EventType,
    source: CGEventSource,
    pressed_buttons: &HashSet<Button>,
    flags: CGEventFlags,
) -> Option<CGEvent> {
    match event_type {
        EventType::KeyPress(key) => {
            let code = code_from_key(*key)?;
            let event = CGEvent::new_keyboard_event(source, code, true).ok()?;
            event.set_flags(flags);
            Some(event)
        }
        EventType::KeyRelease(key) => {
            let code = code_from_key(*key)?;
            let event = CGEvent::new_keyboard_event(source, code, false).ok()?;
            event.set_flags(flags);
            Some(event)
        }
        EventType::ButtonPress(button) => {
            let point = get_current_mouse_location()?;
            let (event, native_button) = match button {
                Button::Left => (CGEventType::LeftMouseDown, CGMouseButton::Left),
                Button::Right => (CGEventType::RightMouseDown, CGMouseButton::Right),
                Button::Middle => (CGEventType::OtherMouseDown, CGMouseButton::Center),
                _ => return None,
            };
            CGEvent::new_mouse_event(source, event, point, native_button).ok()
        }
        EventType::ButtonRelease(button) => {
            let point = get_current_mouse_location()?;
            let (event, native_button) = match button {
                Button::Left => (CGEventType::LeftMouseUp, CGMouseButton::Left),
                Button::Right => (CGEventType::RightMouseUp, CGMouseButton::Right),
                Button::Middle => (CGEventType::OtherMouseUp, CGMouseButton::Center),
                _ => return None,
            };
            CGEvent::new_mouse_event(source, event, point, native_button).ok()
        }
        EventType::MouseMove { x, y } => {
            let point = CGPoint { x: (*x), y: (*y) };
            let (event, button) = mouse_move_event_type(pressed_buttons);
            CGEvent::new_mouse_event(source, event, point, button).ok()
        }
        EventType::Wheel { delta_x, delta_y } => {
            let wheel_count = 2;
            CGEvent::new_scroll_event(
                source,
                ScrollEventUnit::PIXEL,
                wheel_count,
                (*delta_y).try_into().ok()?,
                (*delta_x).try_into().ok()?,
                0,
            )
            .ok()
        }
    }
}

unsafe fn get_current_mouse_location() -> Option<CGPoint> {
    let source = CGEventSource::new(CGEventSourceStateID::HIDSystemState).ok()?;
    let event = CGEvent::new(source).ok()?;
    Some(event.location())
}

#[link(name = "Cocoa", kind = "framework")]
extern "C" {}

pub fn simulate(event_type: &EventType) -> Result<(), SimulateError> {
    unsafe {
        let mut pressed = PRESSED_MOUSE_BUTTONS
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let mut modifiers = PRESSED_MODIFIERS
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        // The flags of an event carry the modifiers that are held down. A
        // key that is injected while a modifier is pressed therefore has to
        // carry that modifier, otherwise the receiving application sees a
        // plain key stroke. This is what makes shortcuts such as
        // control+space or command+c work on the other computer.
        if let EventType::KeyPress(key) = event_type {
            if modifier_flag(*key).is_some() {
                modifiers.insert(*key);
            }
        }
        let flags = modifier_flags(&modifiers);
        let source = CGEventSource::new(CGEventSourceStateID::HIDSystemState)
            .map_err(|_| SimulateError)?;
        if let Some(cg_event) = convert_native_with_source(event_type, source, &pressed, flags) {
            cg_event.set_integer_value_field(
                core_graphics::event::EventField::EVENT_SOURCE_USER_DATA,
                SYNTHETIC_EVENT_MARKER,
            );
            cg_event.post(CGEventTapLocation::HID);
            match event_type {
                EventType::KeyRelease(key) => {
                    // The release still carries the flag of the key that is
                    // released, so the set is cleaned up afterwards.
                    modifiers.remove(key);
                }
                EventType::ButtonPress(button) => {
                    pressed.insert(*button);
                }
                EventType::ButtonRelease(button) => {
                    pressed.remove(button);
                }
                _ => {}
            }
            Ok(())
        } else {
            Err(SimulateError)
        }
    }
}

/// Posts a key press that carries an explicit character.
///
/// The character travels with the event, so the receiving application
/// inserts it directly. A key press without a character is interpreted by the
/// active input method, which can turn a plain sequence of letters into a
/// pinyin composition instead of the text that was typed.
pub fn simulate_key_with_text(key: Key, text: &str) -> Result<(), SimulateError> {
    if text.is_empty() {
        return Err(SimulateError);
    }
    let modifiers = PRESSED_MODIFIERS
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let flags = modifier_flags(&modifiers);
    let source =
        CGEventSource::new(CGEventSourceStateID::HIDSystemState).map_err(|_| SimulateError)?;
    let code = code_from_key(key).ok_or(SimulateError)?;
    for is_down in [true, false] {
        let event = CGEvent::new_keyboard_event(source.clone(), code, is_down)
            .map_err(|_| SimulateError)?;
        event.set_flags(flags);
        event.set_integer_value_field(
            core_graphics::event::EventField::EVENT_SOURCE_USER_DATA,
            SYNTHETIC_EVENT_MARKER,
        );
        event.set_string(text);
        event.post(CGEventTapLocation::HID);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pointer_motion_uses_drag_event_while_a_button_is_held() {
        let none = HashSet::new();
        assert_eq!(mouse_move_event_type(&none).0 as u32, CGEventType::MouseMoved as u32);

        let left = HashSet::from([Button::Left]);
        assert_eq!(
            mouse_move_event_type(&left).0 as u32,
            CGEventType::LeftMouseDragged as u32
        );

        let right = HashSet::from([Button::Right]);
        assert_eq!(
            mouse_move_event_type(&right).0 as u32,
            CGEventType::RightMouseDragged as u32
        );
    }
}
