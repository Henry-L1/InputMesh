use crate::rdev::Key;

/// Returns the hardware scan code of a key and whether the key needs the
/// extended flag.
///
/// Only keys whose physical position is the same on every keyboard layout
/// are listed here. Letters, digits and punctuation are left out on purpose:
/// their scan code follows the position on the keyboard, so a fixed value
/// would type the wrong character on a layout that does not use the US
/// positions.
///
/// The scan code matters for the input method. The Microsoft IME reads the
/// keyboard on the hardware level and only reacts to a key stroke that
/// carries a scan code. A key stroke that only carries a virtual key is
/// invisible to it, so a shortcut such as Ctrl+Space does not switch the
/// input method.
pub fn scan_from_key(key: Key) -> Option<(u16, bool)> {
    Some(match key {
        Key::Escape => (0x01, false),
        Key::Backspace => (0x0E, false),
        Key::Tab => (0x0F, false),
        Key::Return => (0x1C, false),
        Key::KpReturn => (0x1C, true),
        Key::ControlLeft => (0x1D, false),
        Key::ControlRight => (0x1D, true),
        Key::ShiftLeft => (0x2A, false),
        Key::ShiftRight => (0x36, false),
        Key::Alt => (0x38, false),
        Key::AltGr => (0x38, true),
        Key::Space => (0x39, false),
        Key::CapsLock => (0x3A, false),
        Key::F1 => (0x3B, false),
        Key::F2 => (0x3C, false),
        Key::F3 => (0x3D, false),
        Key::F4 => (0x3E, false),
        Key::F5 => (0x3F, false),
        Key::F6 => (0x40, false),
        Key::F7 => (0x41, false),
        Key::F8 => (0x42, false),
        Key::F9 => (0x43, false),
        Key::F10 => (0x44, false),
        Key::NumLock => (0x45, false),
        Key::ScrollLock => (0x46, false),
        Key::Home => (0x47, true),
        Key::UpArrow => (0x48, true),
        Key::PageUp => (0x49, true),
        Key::LeftArrow => (0x4B, true),
        Key::RightArrow => (0x4D, true),
        Key::End => (0x4F, true),
        Key::DownArrow => (0x50, true),
        Key::PageDown => (0x51, true),
        Key::Insert => (0x52, true),
        Key::Delete => (0x53, true),
        Key::PrintScreen => (0x37, true),
        Key::KpDivide => (0x35, true),
        Key::KpMultiply => (0x37, true),
        Key::KpMinus => (0x4A, false),
        Key::KpPlus => (0x4E, false),
        Key::KpDelete => (0x53, true),
        Key::F11 => (0x57, false),
        Key::F12 => (0x58, false),
        Key::MetaLeft => (0x5B, true),
        Key::MetaRight => (0x5C, true),
        _ => return None,
    })
}
