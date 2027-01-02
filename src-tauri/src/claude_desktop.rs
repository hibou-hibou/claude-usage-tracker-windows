//! Finding the Claude Desktop app - is it running, is it the window in
//! front, and where is that window - and showing the pill over it without
//! taking focus away from it. One interface, implemented for Windows and
//! macOS.
//!
//! Coordinates are in whatever unit each platform positions windows in most
//! directly: physical pixels on Windows, points (logical pixels) on macOS.
//! Only the pill follower in lib.rs uses them, always within one platform.

/// A window's rectangle in screen coordinates (see the unit note above).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
}

/// What's in front right now.
pub enum Front {
    /// Claude Desktop, with its window frame.
    Claude(Frame),
    /// One of this app's own windows (e.g. the pill was just clicked).
    Own,
    Other,
}

// ---------------------------------------------------------------------------
// Windows
// ---------------------------------------------------------------------------
//
// Claude Desktop's process is `claude.exe` (classic installer and Microsoft
// Store build alike). The Claude Code CLI is also `claude.exe`, but it lives
// in a console/terminal window, filtered out by window class. Counting it as
// "running" for the polling rate is fine: its usage counts too.

#[cfg(windows)]
mod imp {
    use super::{Frame, Front};
    use tauri::WebviewWindow;
    use windows::core::PWSTR;
    use windows::Win32::Foundation::{CloseHandle, HWND, RECT};
    use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
    };
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows::core::BOOL;
    use windows::Win32::Foundation::{LPARAM, POINT};
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetClassNameW, GetCursorPos, GetForegroundWindow, GetWindowLongPtrW, GetWindowRect, GetWindowThreadProcessId, IsIconic,
        IsWindowVisible, SetWindowLongPtrW, SetWindowPos, ShowWindow, GWL_EXSTYLE, HWND_TOPMOST, SWP_NOACTIVATE,
        SWP_NOSIZE, SWP_SHOWWINDOW, SW_HIDE, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    };

    const CLAUDE_EXE: &str = "claude.exe";

    fn wide_to_string(buf: &[u16]) -> String {
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..end])
    }

    fn hwnd_of(w: &WebviewWindow) -> Option<HWND> {
        w.hwnd().ok().map(|h| HWND(h.0 as *mut core::ffi::c_void))
    }

    fn frame_of(r: RECT) -> Frame {
        Frame { left: r.left as f64, top: r.top as f64, right: r.right as f64, bottom: r.bottom as f64 }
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

    /// The visible frame (without the invisible resize borders Windows adds).
    fn visible_frame(hwnd: HWND) -> Option<Frame> {
        unsafe {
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
            Some(frame_of(r))
        }
    }

    /// The largest visible, non-minimised top-level window of a process.
    fn largest_window_of(pid: u32) -> Option<Frame> {
        struct Search {
            pid: u32,
            best: Option<(f64, Frame)>,
        }
        unsafe extern "system" fn visit(hwnd: HWND, data: LPARAM) -> BOOL {
            let search = &mut *(data.0 as *mut Search);
            let mut owner_pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut owner_pid));
            if owner_pid == search.pid && IsWindowVisible(hwnd).as_bool() && !IsIconic(hwnd).as_bool() {
                if let Some(f) = visible_frame(hwnd) {
                    let area = (f.right - f.left) * (f.bottom - f.top);
                    if area > 0.0 && search.best.map_or(true, |(a, _)| area > a) {
                        search.best = Some((area, f));
                    }
                }
            }
            BOOL(1) // keep going
        }
        let mut search = Search { pid, best: None };
        unsafe {
            let _ = EnumWindows(Some(visit), LPARAM(&mut search as *mut Search as isize));
        }
        search.best.map(|(_, f)| f)
    }

    /// Whether the left mouse button went down outside the pill since the
    /// last call - used to close the pill's panel when you click anywhere
    /// else (the pill never takes focus on Windows, so there's no "focus
    /// lost" to react to).
    pub fn clicked_outside_pill(w: &WebviewWindow, was_down: &mut bool) -> bool {
        let state = unsafe { GetAsyncKeyState(VK_LBUTTON.0 as i32) } as u16;
        // High bit: down now. Low bit: pressed since the previous check (so
        // a quick click between two checks isn't missed).
        let down = state & 0x8000 != 0;
        let new_press = (down && !*was_down) || state & 1 != 0;
        *was_down = down;
        if !new_press || !pill_visible(w) {
            return false;
        }
        let mut cursor = POINT::default();
        let Some(pill) = pill_frame(w) else { return false };
        if unsafe { GetCursorPos(&mut cursor) }.is_err() {
            return false;
        }
        let (x, y) = (cursor.x as f64, cursor.y as f64);
        x < pill.left || x >= pill.right || y < pill.top || y >= pill.bottom
    }

    pub fn front() -> Option<Front> {
        unsafe {
            let hwnd = GetForegroundWindow();
            if hwnd.0.is_null() {
                return None;
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if pid == std::process::id() {
                return Some(Front::Own);
            }
            let mut class = [0u16; 256];
            let n = GetClassNameW(hwnd, &mut class);
            let class = String::from_utf16_lossy(&class[..n.max(0) as usize]);
            let is_console = class == "ConsoleWindowClass" || class == "CASCADIA_HOSTING_WINDOW_CLASS";
            let is_claude = !is_console
                && process_exe_name(pid).map_or(false, |exe| exe.eq_ignore_ascii_case(CLAUDE_EXE));
            if !is_claude {
                return Some(Front::Other);
            }
            // Claude is in front - attach to its main window (its largest
            // visible one), not to whatever dialog of its is on top, such as
            // a Save or "Add folders" file picker. (Not every such dialog is
            // owned by the main window, so the owner can't be relied on.)
            Some(largest_window_of(pid).map_or(Front::Other, Front::Claude))
        }
    }

    /// A "tool window" that clicking doesn't activate: no taskbar button, and
    /// clicking the pill doesn't pull focus from Claude.
    pub fn prepare_pill(w: &WebviewWindow) {
        let Some(hwnd) = hwnd_of(w) else { return };
        unsafe {
            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex | (WS_EX_NOACTIVATE.0 | WS_EX_TOOLWINDOW.0) as isize);
        }
    }

    pub fn pill_frame(w: &WebviewWindow) -> Option<Frame> {
        let hwnd = hwnd_of(w)?;
        let mut r = RECT::default();
        unsafe { GetWindowRect(hwnd, &mut r).ok()? };
        Some(frame_of(r))
    }

    pub fn pill_visible(w: &WebviewWindow) -> bool {
        hwnd_of(w).map_or(false, |h| unsafe { IsWindowVisible(h).as_bool() })
    }

    /// Show/move on top without activating it.
    pub fn show_pill_at(w: &WebviewWindow, x: f64, y: f64) {
        let Some(hwnd) = hwnd_of(w) else { return };
        unsafe {
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                x.round() as i32,
                y.round() as i32,
                0,
                0,
                SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }
    }

    /// Resize and move in one step, keeping the bottom-right corner where it
    /// is - so the panel grows upward from the pill instead of the window
    /// first growing downward and then being moved back up. Leaves a hidden
    /// pill hidden.
    pub fn resize_pill(w: &WebviewWindow, width: f64, height: f64) {
        let (Some(hwnd), Some(current), Ok(scale)) = (hwnd_of(w), pill_frame(w), w.scale_factor()) else {
            let _ = w.set_size(tauri::LogicalSize::new(width, height));
            return;
        };
        let (pw, ph) = ((width * scale).round(), (height * scale).round());
        unsafe {
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                (current.right - pw) as i32,
                (current.bottom - ph) as i32,
                pw as i32,
                ph as i32,
                SWP_NOACTIVATE,
            );
        }
    }

    pub fn prevent_app_nap() {}

    pub fn hide_pill(w: &WebviewWindow) {
        if let Some(hwnd) = hwnd_of(w) {
            unsafe {
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// macOS
// ---------------------------------------------------------------------------
//
// Claude Desktop is the app named "Claude". The front window comes from the
// window server's on-screen list (front to back): the first normal-level
// window belongs to the app in front. Owner name, pid and bounds are readable
// without the Screen Recording permission (only window titles need that).

#[cfg(target_os = "macos")]
mod imp {
    use super::{Frame, Front};
    use core_foundation::base::{CFType, TCFType};
    use core_foundation::dictionary::{CFDictionary, CFDictionaryRef};
    use core_foundation::number::CFNumber;
    use core_foundation::string::CFString;
    use core_graphics::window::{
        copy_window_info, kCGNullWindowID, kCGWindowListExcludeDesktopElements, kCGWindowListOptionOnScreenOnly,
    };
    use tauri::{LogicalPosition, WebviewWindow};

    const CLAUDE_APP_NAME: &str = "Claude";

    pub fn claude_running() -> bool {
        // Claude Desktop ("Claude") or the Claude Code CLI ("claude").
        std::process::Command::new("/usr/bin/pgrep")
            .args(["-x", "-i", "-q", "claude"])
            .status()
            .map_or(false, |s| s.success())
    }

    fn number(dict: &CFDictionary<CFString, CFType>, key: &'static str) -> Option<f64> {
        dict.find(CFString::from_static_string(key))?.downcast::<CFNumber>()?.to_f64()
    }

    fn string(dict: &CFDictionary<CFString, CFType>, key: &'static str) -> Option<String> {
        Some(dict.find(CFString::from_static_string(key))?.downcast::<CFString>()?.to_string())
    }

    /// The active app's pid. Clicking the pill makes this app the active
    /// one without putting any of its normal windows on top (the pill floats
    /// above them), so the window list alone can't tell.
    fn active_app_pid() -> Option<i32> {
        use objc2::runtime::{AnyClass, AnyObject};
        objc2::rc::autoreleasepool(|_| unsafe {
            let workspace_class = AnyClass::get(c"NSWorkspace")?;
            let workspace: *mut AnyObject = objc2::msg_send![workspace_class, sharedWorkspace];
            let app: *mut AnyObject = objc2::msg_send![workspace.as_ref()?, frontmostApplication];
            let pid: i32 = objc2::msg_send![app.as_ref()?, processIdentifier];
            Some(pid)
        })
    }

    pub fn front() -> Option<Front> {
        if active_app_pid() == Some(std::process::id() as i32) {
            return Some(Front::Own);
        }
        let list = copy_window_info(kCGWindowListOptionOnScreenOnly | kCGWindowListExcludeDesktopElements, kCGNullWindowID)?;
        let own_pid = std::process::id() as f64;
        // Normal on-screen app windows, front to back: (owner pid, owner name, frame).
        let mut windows = Vec::new();
        for item in list.iter() {
            let dict: CFDictionary<CFString, CFType> =
                unsafe { CFDictionary::wrap_under_get_rule(*item as CFDictionaryRef) };
            // Layer 0 = normal app windows (menu bar, Dock, floating panels -
            // including our own pill and popup - are on higher layers).
            if number(&dict, "kCGWindowLayer") != Some(0.0) {
                continue;
            }
            if number(&dict, "kCGWindowAlpha").map_or(false, |a| a <= 0.0) {
                continue;
            }
            let Some(bounds) = dict.find(CFString::from_static_string("kCGWindowBounds")).and_then(|b| b.downcast::<CFDictionary>()) else {
                continue;
            };
            let bounds: CFDictionary<CFString, CFType> =
                unsafe { CFDictionary::wrap_under_get_rule(bounds.as_concrete_TypeRef()) };
            let (Some(x), Some(y), Some(w), Some(h)) =
                (number(&bounds, "X"), number(&bounds, "Y"), number(&bounds, "Width"), number(&bounds, "Height"))
            else {
                continue;
            };
            if w < 50.0 || h < 50.0 {
                continue; // stray tiny windows (status items, helpers)
            }
            let (Some(pid), Some(name)) = (number(&dict, "kCGWindowOwnerPID"), string(&dict, "kCGWindowOwnerName")) else {
                continue;
            };
            windows.push((pid, name, Frame { left: x, top: y, right: x + w, bottom: y + h }));
        }
        let (front_pid, front_name, _) = windows.first()?;
        if *front_pid == own_pid {
            return Some(Front::Own);
        }
        if front_name != CLAUDE_APP_NAME {
            return Some(Front::Other);
        }
        // Claude is in front - attach to its main window (its largest), not
        // to whatever dialog of its is on top (e.g. the "Add folders" file
        // picker), so the pill doesn't jump around.
        let area = |f: &Frame| (f.right - f.left) * (f.bottom - f.top);
        windows
            .iter()
            .filter(|(pid, _, _)| pid == front_pid)
            .map(|(_, _, f)| *f)
            .max_by(|a, b| area(a).total_cmp(&area(b)))
            .map(Front::Claude)
    }

    /// macOS "App Nap" slows down the timers of apps with no visible window
    /// (this app, most of the time), stretching "every minute" to several
    /// minutes. Declaring ongoing activity keeps checks on schedule; idle
    /// system sleep is still allowed.
    pub fn prevent_app_nap() {
        use objc2::runtime::{AnyClass, AnyObject};
        // NSActivityUserInitiatedAllowingIdleSystemSleep
        const OPTIONS: u64 = 0x00FF_FFFF & !(1u64 << 20);
        objc2::rc::autoreleasepool(|_| unsafe {
            let (Some(info_class), Some(string_class)) = (AnyClass::get(c"NSProcessInfo"), AnyClass::get(c"NSString")) else {
                return;
            };
            let info: *mut AnyObject = objc2::msg_send![info_class, processInfo];
            let reason: *mut AnyObject =
                objc2::msg_send![string_class, stringWithUTF8String: c"Checking Claude usage on schedule".as_ptr()];
            let (Some(info), Some(reason)) = (info.as_ref(), reason.as_ref()) else { return };
            let token: *mut AnyObject = objc2::msg_send![info, beginActivityWithOptions: OPTIONS, reason: reason];
            // Keep the activity for the app's whole life.
            if let Some(token) = token.as_ref() {
                let _: *mut AnyObject = objc2::msg_send![token, retain];
            }
        });
    }

    /// Runs `f` with the window's NSWindow on the main thread (AppKit
    /// requires it).
    fn with_ns_window(w: &WebviewWindow, f: impl FnOnce(&objc2::runtime::AnyObject) + Send + 'static) {
        let Ok(ptr) = w.ns_window() else { return };
        let ptr = ptr as usize;
        let _ = w.run_on_main_thread(move || {
            if let Some(obj) = unsafe { (ptr as *mut objc2::runtime::AnyObject).as_ref() } {
                f(obj);
            }
        });
    }

    /// Show on every Space and over full-screen apps (Claude may be full
    /// screen).
    pub fn prepare_pill(w: &WebviewWindow) {
        const CAN_JOIN_ALL_SPACES: usize = 1 << 0;
        const STATIONARY: usize = 1 << 4;
        const FULL_SCREEN_AUXILIARY: usize = 1 << 8;
        with_ns_window(w, |win| unsafe {
            let _: () = objc2::msg_send![win, setCollectionBehavior: CAN_JOIN_ALL_SPACES | STATIONARY | FULL_SCREEN_AUXILIARY];
        });
    }

    pub fn pill_frame(w: &WebviewWindow) -> Option<Frame> {
        let scale = w.scale_factor().ok()?;
        let pos = w.outer_position().ok()?.to_logical::<f64>(scale);
        let size = w.outer_size().ok()?.to_logical::<f64>(scale);
        Some(Frame { left: pos.x, top: pos.y, right: pos.x + size.width, bottom: pos.y + size.height })
    }

    pub fn pill_visible(w: &WebviewWindow) -> bool {
        w.is_visible().unwrap_or(false)
    }

    /// Move, and bring to front without activating this app (a plain
    /// show() would take keyboard focus away from Claude).
    pub fn show_pill_at(w: &WebviewWindow, x: f64, y: f64) {
        let _ = w.set_position(LogicalPosition::new(x, y));
        if !pill_visible(w) {
            with_ns_window(w, |win| unsafe {
                let _: () = objc2::msg_send![win, orderFrontRegardless];
            });
        }
    }

    // NSRect, declared here so it can be passed to AppKit directly.
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Point {
        x: f64,
        y: f64,
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Size {
        width: f64,
        height: f64,
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Rect {
        origin: Point,
        size: Size,
    }
    unsafe impl objc2::Encode for Point {
        const ENCODING: objc2::Encoding = objc2::Encoding::Struct("CGPoint", &[f64::ENCODING, f64::ENCODING]);
    }
    unsafe impl objc2::Encode for Size {
        const ENCODING: objc2::Encoding = objc2::Encoding::Struct("CGSize", &[f64::ENCODING, f64::ENCODING]);
    }
    unsafe impl objc2::Encode for Rect {
        const ENCODING: objc2::Encoding = objc2::Encoding::Struct("CGRect", &[Point::ENCODING, Size::ENCODING]);
    }
    use objc2::Encode;

    /// Resize and move in one step, keeping the bottom-right corner where it
    /// is - so the panel grows upward from the pill instead of the window
    /// first growing down and then jumping up. (AppKit's frame origin is the
    /// bottom-left corner, so keeping the bottom edge means keeping origin.y.)
    pub fn resize_pill(w: &WebviewWindow, width: f64, height: f64) {
        with_ns_window(w, move |win| unsafe {
            let frame: Rect = objc2::msg_send![win, frame];
            let new = Rect {
                origin: Point { x: frame.origin.x + frame.size.width - width, y: frame.origin.y },
                size: Size { width, height },
            };
            let _: () = objc2::msg_send![win, setFrame: new, display: true];
        });
    }

    pub fn hide_pill(w: &WebviewWindow) {
        let _ = w.hide();
    }

    /// Not needed on the Mac: clicking the pill makes this app active, and
    /// the panel closes when it stops being active.
    pub fn clicked_outside_pill(_: &WebviewWindow, _: &mut bool) -> bool {
        false
    }
}

// Other platforms (development builds only): no Claude Desktop detection.
#[cfg(not(any(windows, target_os = "macos")))]
mod imp {
    use super::{Frame, Front};
    use tauri::WebviewWindow;

    pub fn claude_running() -> bool {
        false
    }
    pub fn front() -> Option<Front> {
        None
    }
    pub fn prepare_pill(_: &WebviewWindow) {}
    pub fn pill_frame(_: &WebviewWindow) -> Option<Frame> {
        None
    }
    pub fn pill_visible(_: &WebviewWindow) -> bool {
        false
    }
    pub fn show_pill_at(_: &WebviewWindow, _: f64, _: f64) {}
    pub fn resize_pill(w: &WebviewWindow, width: f64, height: f64) {
        let _ = w.set_size(tauri::LogicalSize::new(width, height));
    }
    pub fn hide_pill(_: &WebviewWindow) {}
    pub fn prevent_app_nap() {}
    pub fn clicked_outside_pill(_: &WebviewWindow, _: &mut bool) -> bool {
        false
    }
}

pub use imp::*;
