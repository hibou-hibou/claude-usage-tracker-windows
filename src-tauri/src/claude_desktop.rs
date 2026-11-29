//! Finding the Claude Desktop app on Windows: is it running, is it the window
//! in front, and where is that window - so the floating pill can sit on it
//! and only show while Claude is in front.
//!
//! Claude Desktop's process is `claude.exe` (both the classic installer and
//! the Microsoft Store/MSIX build). The Claude Code CLI is also `claude.exe`,
//! but it lives in a console/terminal window, which is filtered out by window
//! class below. Counting it as "running" for the polling rate is fine - its
//! usage counts against the same limits.

/// A window rectangle in physical screen pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

#[cfg(windows)]
mod imp {
    use super::Rect;
    use windows::core::PWSTR;
    use windows::Win32::Foundation::{CloseHandle, HWND, RECT};
    use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
    };
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetClassNameW, GetForegroundWindow, GetWindowLongPtrW, GetWindowRect, GetWindowThreadProcessId, IsIconic,
        IsWindowVisible, SetWindowLongPtrW, SetWindowPos, ShowWindow, GWL_EXSTYLE, HWND_TOPMOST, SWP_NOACTIVATE,
        SWP_NOSIZE, SWP_SHOWWINDOW, SW_HIDE, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    };

    const CLAUDE_EXE: &str = "claude.exe";

    fn wide_to_string(buf: &[u16]) -> String {
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..end])
    }

    pub fn hwnd_from_raw(raw: isize) -> HWND {
        HWND(raw as *mut core::ffi::c_void)
    }

    pub fn claude_running() -> bool {
        unsafe {
            let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return false };
            let mut entry = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
            let mut found = false;
            if Process32FirstW(snap, &mut entry).is_ok() {
                loop {
                    if wide_to_string(&entry.szExeFile).eq_ignore_ascii_case(CLAUDE_EXE) {
                        found = true;
                        break;
                    }
                    if Process32NextW(snap, &mut entry).is_err() {
                        break;
                    }
                }
            }
            let _ = CloseHandle(snap);
            found
        }
    }

    fn process_exe_name(pid: u32) -> Option<String> {
        unsafe {
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
            let mut buf = [0u16; 1024];
            let mut len = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).is_ok();
            let _ = CloseHandle(handle);
            if !ok {
                return None;
            }
            let path = String::from_utf16_lossy(&buf[..len as usize]);
            path.rsplit(['\\', '/']).next().map(str::to_string)
        }
    }

    pub struct Foreground {
        pub hwnd: isize,
        pub pid: u32,
        pub is_claude: bool,
    }

    pub fn foreground() -> Option<Foreground> {
        unsafe {
            let hwnd = GetForegroundWindow();
            if hwnd.0.is_null() {
                return None;
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            let mut class = [0u16; 256];
            let n = GetClassNameW(hwnd, &mut class);
            let class = String::from_utf16_lossy(&class[..n.max(0) as usize]);
            let is_console = class == "ConsoleWindowClass" || class == "CASCADIA_HOSTING_WINDOW_CLASS";
            let is_claude = !is_console
                && process_exe_name(pid).map_or(false, |exe| exe.eq_ignore_ascii_case(CLAUDE_EXE));
            Some(Foreground { hwnd: hwnd.0 as isize, pid, is_claude })
        }
    }

    pub fn is_minimized(hwnd: isize) -> bool {
        unsafe { IsIconic(hwnd_from_raw(hwnd)).as_bool() }
    }

    /// The visible frame (without the invisible resize borders Windows adds).
    pub fn window_rect(hwnd: isize) -> Option<Rect> {
        unsafe {
            let hwnd = hwnd_from_raw(hwnd);
            let mut r = RECT::default();
            let dwm_ok = DwmGetWindowAttribute(
                hwnd,
                DWMWA_EXTENDED_FRAME_BOUNDS,
                &mut r as *mut RECT as *mut core::ffi::c_void,
                std::mem::size_of::<RECT>() as u32,
            )
            .is_ok();
            if !dwm_ok && GetWindowRect(hwnd, &mut r).is_err() {
                return None;
            }
            Some(Rect { left: r.left, top: r.top, right: r.right, bottom: r.bottom })
        }
    }

    pub fn raw_window_rect(hwnd: isize) -> Option<Rect> {
        unsafe {
            let mut r = RECT::default();
            GetWindowRect(hwnd_from_raw(hwnd), &mut r).ok()?;
            Some(Rect { left: r.left, top: r.top, right: r.right, bottom: r.bottom })
        }
    }

    pub fn is_visible(hwnd: isize) -> bool {
        unsafe { IsWindowVisible(hwnd_from_raw(hwnd)).as_bool() }
    }

    /// Show (or move) a window on top without activating it - so the pill
    /// appearing never takes keyboard focus away from Claude.
    pub fn show_at_no_activate(hwnd: isize, x: i32, y: i32) {
        unsafe {
            let _ = SetWindowPos(
                hwnd_from_raw(hwnd),
                Some(HWND_TOPMOST),
                x,
                y,
                0,
                0,
                SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }
    }

    pub fn hide(hwnd: isize) {
        unsafe {
            let _ = ShowWindow(hwnd_from_raw(hwnd), SW_HIDE);
        }
    }

    /// Make a window a "tool window" that clicking doesn't activate: no
    /// taskbar button, and clicking the pill doesn't pull focus from Claude.
    pub fn make_no_activate(hwnd: isize) {
        unsafe {
            let hwnd = hwnd_from_raw(hwnd);
            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex | (WS_EX_NOACTIVATE.0 | WS_EX_TOOLWINDOW.0) as isize);
        }
    }
}

#[cfg(windows)]
pub use imp::*;

// Other platforms (development builds only): no Claude Desktop detection.
#[cfg(not(windows))]
mod imp {
    pub fn claude_running() -> bool {
        false
    }
}

#[cfg(not(windows))]
pub use imp::*;
