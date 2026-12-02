//! Administrator rights on Windows.
//!
//! Windows blocks input that an unelevated process sends to a window that
//! runs with administrator rights. A program that has to control such a
//! window therefore has to run elevated itself. The state is reported to the
//! user interface so that the limitation is visible instead of silently
//! swallowing the pointer.

/// Returns true when the process runs with administrator rights.
pub fn is_elevated() -> bool {
    #[cfg(target_os = "windows")]
    {
        windows::is_elevated()
    }
    #[cfg(not(target_os = "windows"))]
    {
        true
    }
}

/// Starts the application again with administrator rights.
///
/// Only Windows offers this operation. The system asks the user to confirm
/// the request, and the running instance is expected to stop afterwards.
pub fn relaunch_as_admin() -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        windows::relaunch_as_admin()
    }
    #[cfg(not(target_os = "windows"))]
    {
        Err("只有 Windows 需要管理员权限".into())
    }
}

#[cfg(target_os = "windows")]
mod windows {
    use std::{os::windows::ffi::OsStrExt, ptr};

    use winapi::ctypes::c_void;
    use winapi::um::handleapi::CloseHandle;
    use winapi::um::processthreadsapi::{GetCurrentProcess, OpenProcessToken};
    use winapi::um::securitybaseapi::GetTokenInformation;
    use winapi::um::shellapi::ShellExecuteW;
    use winapi::um::winnt::{TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};

    /// The command that asks Windows for administrator rights.
    const RUN_AS: &str = "runas";
    /// The window is shown in its normal state.
    const SW_SHOWNORMAL: i32 = 1;

    pub fn is_elevated() -> bool {
        // SAFETY: The token handle is closed before the function returns.
        unsafe {
            let mut token = ptr::null_mut();
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
                return false;
            }
            let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
            let mut size = std::mem::size_of::<TOKEN_ELEVATION>() as u32;
            let known = GetTokenInformation(
                token,
                TokenElevation,
                &mut elevation as *mut TOKEN_ELEVATION as *mut c_void,
                size,
                &mut size,
            );
            CloseHandle(token);
            known != 0 && elevation.TokenIsElevated != 0
        }
    }

    pub fn relaunch_as_admin() -> Result<(), String> {
        let executable = std::env::current_exe().map_err(|error| error.to_string())?;
        let path = wide(executable.as_os_str());
        let verb = wide(RUN_AS);
        // SAFETY: The command asks Windows for administrator rights. The
        // system shows its own confirmation dialog.
        let result = unsafe {
            ShellExecuteW(
                ptr::null_mut(),
                verb.as_ptr(),
                path.as_ptr(),
                ptr::null(),
                ptr::null(),
                SW_SHOWNORMAL,
            )
        };
        if result as isize > 32 {
            Ok(())
        } else {
            Err("无法以管理员身份重新启动".into())
        }
    }

    fn wide(text: impl AsRef<std::ffi::OsStr>) -> Vec<u16> {
        text.as_ref()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }
}
