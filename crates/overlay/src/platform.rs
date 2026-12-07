//! Window tweaks that only exist on Windows: never take focus, stay out of
//! the taskbar and Alt+Tab, stay out of screen captures, and show/hide from
//! any thread.

use raw_window_handle::{HasWindowHandle, RawWindowHandle};

/// How the see-through background is made. Which one works can depend on
/// the PC, so it is selectable with `--transparency`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Transparency {
    /// Pure black is treated as see-through (hard edges; most dependable).
    ColorKey,
    /// The window is fully opaque as a layer and relies on per-pixel alpha.
    Alpha,
    /// Leave it entirely to the windowing library.
    Untouched,
}

impl Transparency {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "colorkey" => Some(Transparency::ColorKey),
            "alpha" => Some(Transparency::Alpha),
            "none" => Some(Transparency::Untouched),
            _ => None,
        }
    }
}

static MODE: std::sync::OnceLock<Transparency> = std::sync::OnceLock::new();

pub fn set_mode(mode: Transparency) {
    let _ = MODE.set(mode);
}

#[cfg_attr(not(windows), allow(dead_code))]
fn mode() -> Transparency {
    *MODE.get().unwrap_or(&Transparency::ColorKey)
}

/// The overlay's native window handle (0 if unavailable).
#[derive(Clone, Copy)]
pub struct Window(isize);

impl Window {
    pub fn from_creation(cc: &eframe::CreationContext<'_>) -> Self {
        let hwnd = match cc.window_handle().map(|h| h.as_raw()) {
            Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
            _ => 0,
        };
        Window(hwnd)
    }

    pub fn is_valid(&self) -> bool {
        self.0 != 0
    }

    #[cfg(windows)]
    pub fn make_overlay(&self) {
        use windows::Win32::Foundation::{COLORREF, HWND};
        use windows::Win32::UI::WindowsAndMessaging::{
            GetWindowLongPtrW, SetLayeredWindowAttributes, SetWindowDisplayAffinity, SetWindowLongPtrW, GWL_EXSTYLE,
            LWA_ALPHA, LWA_COLORKEY, WDA_EXCLUDEFROMCAPTURE, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
        };
        if self.0 == 0 {
            return;
        }
        let hwnd = HWND(self.0 as *mut core::ffi::c_void);
        unsafe {
            // Never take focus, stay out of the taskbar and Alt+Tab. Click-through
            // is left to the windowing library. Layered is what makes the
            // colour key (or alpha) work; the library sets it with
            // click-through but drops it when the window takes the mouse (the
            // in-game page), which showed the black background, so it is
            // always set here.
            let layered = if mode() == Transparency::Untouched { 0 } else { WS_EX_LAYERED.0 };
            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex | (WS_EX_NOACTIVATE.0 | WS_EX_TOOLWINDOW.0 | layered) as isize);
            // A layered window draws nothing until its transparency has been set.
            if GetWindowLongPtrW(hwnd, GWL_EXSTYLE) & WS_EX_LAYERED.0 as isize != 0 {
                match mode() {
                    Transparency::ColorKey => {
                        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 0, LWA_COLORKEY);
                    }
                    Transparency::Alpha => {
                        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA);
                    }
                    Transparency::Untouched => {}
                }
            }
            let _ = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
        }
    }

    /// Put the overlay's window styles back if something changed them (the
    /// windowing library rewrites them when the mouse is taken or released).
    /// Cheap enough to call every frame. Returns true when it had to.
    #[cfg(windows)]
    pub fn keep_overlay(&self) -> bool {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::{GetWindowLongPtrW, GWL_EXSTYLE, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW};
        if self.0 == 0 {
            return false;
        }
        let hwnd = HWND(self.0 as *mut core::ffi::c_void);
        let layered = if mode() == Transparency::Untouched { 0 } else { WS_EX_LAYERED.0 };
        let want = (WS_EX_NOACTIVATE.0 | WS_EX_TOOLWINDOW.0 | layered) as isize;
        let ex = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) };
        if ex & want == want {
            return false;
        }
        self.make_overlay();
        true
    }

    #[cfg(not(windows))]
    pub fn keep_overlay(&self) -> bool {
        false
    }

    /// Window facts for the diagnostic log.
    #[cfg(windows)]
    pub fn describe(&self) -> String {
        use windows::Win32::Foundation::{HWND, RECT};
        use windows::Win32::UI::WindowsAndMessaging::{
            GetForegroundWindow, GetWindowLongPtrW, GetWindowRect, IsWindowVisible, GWL_EXSTYLE, GWL_STYLE,
        };
        if self.0 == 0 {
            return "no native window handle".into();
        }
        let hwnd = HWND(self.0 as *mut core::ffi::c_void);
        unsafe {
            let mut r = RECT::default();
            let _ = GetWindowRect(hwnd, &mut r);
            format!(
                "visible {}, rect ({}, {}) to ({}, {}), style {:#x}, ex-style {:#x}, is foreground {}",
                IsWindowVisible(hwnd).as_bool(),
                r.left,
                r.top,
                r.right,
                r.bottom,
                GetWindowLongPtrW(hwnd, GWL_STYLE),
                GetWindowLongPtrW(hwnd, GWL_EXSTYLE),
                GetForegroundWindow() == hwnd
            )
        }
    }

    #[cfg(not(windows))]
    pub fn describe(&self) -> String {
        "not on Windows".into()
    }

    #[cfg(windows)]
    pub fn set_visible(&self, visible: bool) {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::{ShowWindowAsync, SW_HIDE, SW_SHOWNOACTIVATE};
        if self.0 == 0 {
            return;
        }
        if visible {
            // Styles may have changed since creation; a layered window whose
            // opacity was never set would stay invisible.
            self.make_overlay();
        }
        let hwnd = HWND(self.0 as *mut core::ffi::c_void);
        unsafe {
            let _ = ShowWindowAsync(hwnd, if visible { SW_SHOWNOACTIVATE } else { SW_HIDE });
        }
        crate::log(&format!("window visibility set to {visible}"));
    }

    #[cfg(not(windows))]
    pub fn make_overlay(&self) {}

    #[cfg(not(windows))]
    pub fn set_visible(&self, visible: bool) {
        crate::log(&format!("window visibility set to {visible} (no-op on this platform)"));
    }
}

/// Whether Tab is held while League is the active window. Only reads the
/// key state; the key still reaches the game.
#[cfg(windows)]
pub fn scoreboard_key_held() -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_TAB};
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowTextW};
    unsafe {
        if (GetAsyncKeyState(VK_TAB.0 as i32) as u16 & 0x8000) == 0 {
            return false;
        }
        let mut title = [0u16; 64];
        let n = GetWindowTextW(GetForegroundWindow(), &mut title).max(0) as usize;
        String::from_utf16_lossy(&title[..n]).starts_with("League of Legends (TM) Client")
    }
}

#[cfg(not(windows))]
pub fn scoreboard_key_held() -> bool {
    false
}
