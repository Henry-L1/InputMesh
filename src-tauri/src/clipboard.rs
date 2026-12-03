//! Text clipboard access.
//!
//! The shared clipboard only carries plain text. Reading and writing uses the
//! system facilities directly, so no additional dependency is needed and the
//! behaviour stays the same on both supported platforms.

/// The largest amount of text that is shared with the other computer.
pub const MAX_SHARED_TEXT: usize = 64 * 1024;

/// Returns a value that changes whenever the clipboard content changes.
pub fn change_token() -> Option<u64> {
    imp::change_token()
}

/// Reads the plain text of the clipboard.
///
/// The result tells the two cases apart: `Ok(None)` means that the clipboard
/// holds no text at all, while `Err` means that the clipboard could not be
/// read at this moment and should be tried again later.
pub fn read_text() -> Result<Option<String>, String> {
    imp::read_text()
}

/// Writes plain text to the clipboard.
pub fn write_text(text: &str) -> Result<(), String> {
    imp::write_text(text)
}

#[cfg(target_os = "macos")]
#[allow(unexpected_cfgs)]
mod imp {
    use cocoa::base::{id, nil};
    use cocoa::foundation::{NSAutoreleasePool, NSString};
    use objc::{class, msg_send, sel, sel_impl};
    use std::ffi::CStr;

    /// The pasteboard type that carries plain text.
    const STRING_TYPE: &str = "public.utf8-plain-text";

    pub fn change_token() -> Option<u64> {
        // SAFETY: The pasteboard is a system wide object. The call only reads
        // its change counter.
        unsafe {
            let _pool = NSAutoreleasePool::new(nil);
            let pasteboard: id = msg_send![class!(NSPasteboard), generalPasteboard];
            let count: isize = msg_send![pasteboard, changeCount];
            Some(u64::try_from(count).unwrap_or_default())
        }
    }

    pub fn read_text() -> Result<Option<String>, String> {
        // SAFETY: The autorelease pool keeps the temporary string objects
        // alive until the value has been copied into a Rust string.
        unsafe {
            let _pool = NSAutoreleasePool::new(nil);
            let pasteboard: id = msg_send![class!(NSPasteboard), generalPasteboard];
            let kind = NSString::alloc(nil).init_str(STRING_TYPE);
            let text: id = msg_send![pasteboard, stringForType: kind];
            if text == nil {
                return Ok(None);
            }
            let value = text.UTF8String();
            if value.is_null() {
                return Ok(None);
            }
            Ok(Some(CStr::from_ptr(value).to_string_lossy().into_owned()))
        }
    }

    pub fn write_text(text: &str) -> Result<(), String> {
        // SAFETY: The autorelease pool keeps the temporary string objects
        // alive while the pasteboard is written.
        unsafe {
            let _pool = NSAutoreleasePool::new(nil);
            let pasteboard: id = msg_send![class!(NSPasteboard), generalPasteboard];
            // The pasteboard has to be emptied before new content is put into
            // it. Without that step the system refuses the write.
            let _: isize = msg_send![pasteboard, clearContents];
            let kind = NSString::alloc(nil).init_str(STRING_TYPE);
            let value = NSString::alloc(nil).init_str(text);
            let written: bool = msg_send![pasteboard, setString: value forType: kind];
            if written {
                Ok(())
            } else {
                Err("系统拒绝了剪贴板写入".into())
            }
        }
    }
}

#[cfg(target_os = "windows")]
mod imp {
    use std::{ptr, slice, thread, time::Duration};

    use winapi::um::winbase::{GMEM_MOVEABLE, GlobalAlloc, GlobalFree, GlobalLock, GlobalUnlock};
    use winapi::um::winuser::{
        CF_TEXT, CF_UNICODETEXT, CloseClipboard, EmptyClipboard, GetClipboardData,
        GetClipboardSequenceNumber, OpenClipboard, SetClipboardData,
    };

    /// How often the clipboard is opened before the attempt is given up.
    ///
    /// Only one program at a time may hold the clipboard, so a copy in
    /// another window can block the access for a moment.
    const OPEN_ATTEMPTS: usize = 5;

    /// The largest number of characters that is read from the clipboard.
    ///
    /// The data of the clipboard is not always terminated, so the scan needs
    /// a limit to stay inside the memory of the program that copied it.
    const MAX_CHARACTERS: usize = 1024 * 1024;

    /// Opens the clipboard and keeps it open for the given action.
    fn with_clipboard<T>(action: impl FnOnce() -> T) -> Option<T> {
        for attempt in 0..OPEN_ATTEMPTS {
            // SAFETY: The clipboard is closed again before the next attempt.
            if unsafe { OpenClipboard(ptr::null_mut()) } == 0 {
                thread::sleep(Duration::from_millis(20 * (attempt as u64 + 1)));
                continue;
            }
            let value = action();
            // SAFETY: The clipboard was opened by this thread.
            unsafe {
                CloseClipboard();
            }
            return Some(value);
        }
        None
    }

    pub fn change_token() -> Option<u64> {
        // SAFETY: The call has no arguments and cannot fail.
        let sequence = unsafe { GetClipboardSequenceNumber() };
        (sequence != 0).then_some(u64::from(sequence))
    }

    pub fn read_text() -> Result<Option<String>, String> {
        let text = with_clipboard(|| {
            // SAFETY: The clipboard is open, so the data of the clipboard is
            // valid until it is closed again.
            unsafe {
                for format in [CF_UNICODETEXT, CF_TEXT] {
                    let handle = GetClipboardData(format);
                    if handle.is_null() {
                        continue;
                    }
                    let pointer = GlobalLock(handle);
                    if pointer.is_null() {
                        continue;
                    }
                    let text = if format == CF_UNICODETEXT {
                        let mut length = 0usize;
                        while length < MAX_CHARACTERS && *pointer.cast::<u16>().add(length) != 0 {
                            length += 1;
                        }
                        String::from_utf16_lossy(slice::from_raw_parts(
                            pointer.cast::<u16>(),
                            length,
                        ))
                    } else {
                        let mut length = 0usize;
                        while length < MAX_CHARACTERS && *pointer.cast::<u8>().add(length) != 0 {
                            length += 1;
                        }
                        String::from_utf8_lossy(slice::from_raw_parts(pointer.cast::<u8>(), length))
                            .to_string()
                    };
                    GlobalUnlock(handle);
                    return Some(text);
                }
                None
            }
        });
        match text {
            // The clipboard was opened: it either holds text or nothing that
            // can be shared.
            Some(text) => Ok(text),
            // The clipboard could not be opened, another program holds it.
            None => Err("无法访问系统剪贴板".into()),
        }
    }

    pub fn write_text(text: &str) -> Result<(), String> {
        with_clipboard(|| {
            // SAFETY: The clipboard is opened, filled and closed again. The
            // memory is handed over to the system, which releases it.
            unsafe {
                let mut wide: Vec<u16> = text.encode_utf16().collect();
                wide.push(0);
                let handle = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2);
                if handle.is_null() {
                    return Err("无法分配剪贴板内存".into());
                }
                let pointer = GlobalLock(handle);
                if pointer.is_null() {
                    GlobalFree(handle);
                    return Err("无法锁定剪贴板内存".into());
                }
                ptr::copy_nonoverlapping(wide.as_ptr(), pointer.cast::<u16>(), wide.len());
                GlobalUnlock(handle);
                EmptyClipboard();
                SetClipboardData(CF_UNICODETEXT, handle);
                Ok(())
            }
        })
        .unwrap_or_else(|| Err("无法访问系统剪贴板".into()))
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
mod imp {
    pub fn change_token() -> Option<u64> {
        None
    }

    pub fn read_text() -> Result<Option<String>, String> {
        Ok(None)
    }

    pub fn write_text(_text: &str) -> Result<(), String> {
        Err("当前平台尚未实现剪贴板共享".into())
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    /// Writes a text into the pasteboard and reads it back.
    ///
    /// The clipboard of the user is restored afterwards, so that the test does
    /// not disturb anything that was copied before.
    #[test]
    fn writes_and_reads_text() {
        let before = super::read_text();
        let text = "inputmesh-clipboard-test";
        super::write_text(text).expect("the pasteboard accepts the text");
        let read = super::read_text()
            .expect("the pasteboard can be read")
            .expect("the pasteboard returns the text");
        assert_eq!(read, text);
        if let Ok(Some(before)) = before {
            let _ = super::write_text(&before);
        }
    }
}
