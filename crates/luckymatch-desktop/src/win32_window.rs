const MIN_WINDOW_OPACITY: f32 = 0.30;
const MAX_WINDOW_OPACITY: f32 = 1.0;

pub(crate) fn clamp_window_opacity(opacity: f32) -> f32 {
    if !opacity.is_finite() {
        return MAX_WINDOW_OPACITY;
    }
    opacity.clamp(MIN_WINDOW_OPACITY, MAX_WINDOW_OPACITY)
}

pub(crate) fn opacity_to_alpha(opacity: f32) -> u8 {
    (clamp_window_opacity(opacity) * 255.0).round() as u8
}

#[cfg(windows)]
mod imp {
    use core::ffi::c_void;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, WPARAM};
    use windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture;
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowLongW, PostMessageW, SetLayeredWindowAttributes, SetWindowLongW, SetWindowPos,
        GWL_EXSTYLE, HWND_NOTOPMOST, HWND_TOPMOST, LWA_ALPHA, SC_MOVE, SWP_NOACTIVATE, SWP_NOMOVE,
        SWP_NOSIZE, WM_SYSCOMMAND, WS_EX_LAYERED,
    };

    use super::opacity_to_alpha;

    fn extract_hwnd(window: &gpui::Window) -> Option<HWND> {
        let handle = HasWindowHandle::window_handle(window).ok()?;
        match handle.as_raw() {
            RawWindowHandle::Win32(win32) => Some(HWND(win32.hwnd.get() as *mut c_void)),
            _ => None,
        }
    }

    pub fn set_always_on_top(window: &gpui::Window, topmost: bool) {
        let Some(hwnd) = extract_hwnd(window) else {
            return;
        };
        let insert_after = if topmost { HWND_TOPMOST } else { HWND_NOTOPMOST };
        unsafe {
            let _ = SetWindowPos(
                hwnd,
                Some(insert_after),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    }

    pub fn set_window_opacity(window: &gpui::Window, opacity: f32) {
        let Some(hwnd) = extract_hwnd(window) else {
            return;
        };
        let alpha_u8 = opacity_to_alpha(opacity);
        unsafe {
            let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE);
            let layered_bit = WS_EX_LAYERED.0 as i32;
            if (ex_style & layered_bit) == 0 {
                let _ = SetWindowLongW(hwnd, GWL_EXSTYLE, ex_style | layered_bit);
            }
            let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), alpha_u8, LWA_ALPHA);
        }
    }

    pub fn start_window_drag(window: &gpui::Window) {
        let Some(hwnd) = extract_hwnd(window) else {
            return;
        };
        unsafe {
            let _ = ReleaseCapture();
            // PostMessageW lets GPUI finish its mouse handler and release RefCell borrows
            // before Windows enters the modal move loop.
            let _ = PostMessageW(
                Some(hwnd),
                WM_SYSCOMMAND,
                WPARAM((SC_MOVE | 0x0002) as usize),
                LPARAM(0),
            );
        }
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn set_always_on_top(_window: &gpui::Window, _topmost: bool) {}

    pub fn set_window_opacity(_window: &gpui::Window, _opacity: f32) {}

    pub fn start_window_drag(window: &gpui::Window) {
        window.start_window_move();
    }
}

pub use imp::{set_always_on_top, set_window_opacity, start_window_drag};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamps_opacity_to_visible_range_and_maps_alpha() {
        assert!((clamp_window_opacity(0.0) - 0.30).abs() < 1e-6);
        assert!((clamp_window_opacity(-1.0) - 0.30).abs() < 1e-6);
        assert!((clamp_window_opacity(1.5) - 1.0).abs() < 1e-6);
        assert!((clamp_window_opacity(f32::NAN) - 1.0).abs() < 1e-6);
        assert!((clamp_window_opacity(0.85) - 0.85).abs() < 1e-6);

        assert_eq!(opacity_to_alpha(0.0), 77); // 0.30 * 255 = 76.5 -> 77
        assert_eq!(opacity_to_alpha(0.30), 77);
        assert_eq!(opacity_to_alpha(1.0), 255);
        assert_eq!(opacity_to_alpha(0.50), 128);
    }
}
