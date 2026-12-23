//! Window material (frosted glass) on Windows: which materials this system can show, and the
//! window frame that Windows 10 acrylic needs.
//!
//! GPUI sets the material itself (`Window::set_background_appearance`). Do not also call
//! `DwmExtendFrameIntoClientArea`: the extended frame is drawn between the material and the
//! content, which hides the material and shows a second set of caption buttons.

use std::cell::RefCell;
use std::collections::HashMap;

/// Materials this system can show, the default first. Mica needs Windows 11 22H2; acrylic
/// ("blur") Windows 10 1809.
pub(crate) fn materials() -> &'static [&'static str] {
    match sys::build() {
        22621.. => &["mica", "blur", "mica_alt", "opaque"],
        17763.. => &["blur", "opaque"],
        _ => &["opaque"],
    }
}

/// The material to use for the saved choice: the default without one or when this system
/// cannot show it.
pub(crate) fn pick(choice: Option<&str>, supported: &[&'static str]) -> &'static str {
    supported
        .iter()
        .copied()
        .find(|m| Some(*m) == choice)
        .or(supported.first().copied())
        .unwrap_or("opaque")
}

/// The material on screen: `pick`, or opaque while "Transparency effects" is off in Windows
/// (acrylic would be a flat black there).
pub(crate) fn current(choice: Option<&str>) -> &'static str {
    if sys::transparency_on() {
        pick(choice, materials())
    } else {
        "opaque"
    }
}

/// Remembers `material` as the one of window `id`; false when the window already has it.
pub(crate) fn note_material(id: gpui_kit::WindowId, material: &'static str) -> bool {
    thread_local! {
        static SHOWN: RefCell<HashMap<gpui_kit::WindowId, &'static str>> = RefCell::default();
    }
    SHOWN.with_borrow_mut(|m| m.insert(id, material) != Some(material))
}

/// Fits the frame of the app's windows to `material`; call after GPUI set the material.
pub(crate) fn fit_frame(material: &str) {
    // Windows 11 clips its materials to the visible frame by itself.
    sys::set_tight_frame(material == "blur" && sys::build() < 22000);
}

/// Edge of a window without an outer resize border that the point (relative to the window,
/// physical pixels) is on: (-1, 0, 1) for left / none / right and top / none / bottom.
/// `grip` is the thickness; the right edge leaves the caption buttons (`caption` high) alone.
#[cfg_attr(not(windows), allow(dead_code))]
fn edge_at(x: i32, y: i32, w: i32, h: i32, grip: i32, caption: i32) -> (i32, i32) {
    let dy = if y < grip {
        -1
    } else if y >= h - grip {
        1
    } else {
        0
    };
    let dx = if x < grip {
        -1
    } else if x >= w - grip && (y >= caption || dy < 0) {
        1
    } else {
        0
    };
    (dx, dy)
}

#[cfg(windows)]
mod sys {
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicBool, Ordering};
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    use windows_sys::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
    use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumThreadWindows, GWL_STYLE, GetClientRect, GetWindowLongPtrW, GetWindowRect, HTBOTTOM,
        HTBOTTOMLEFT, HTBOTTOMRIGHT, HTLEFT, HTRIGHT, HTTOPLEFT, HTTOPRIGHT, IsIconic, IsZoomed,
        PostMessageW, SM_CXPADDEDBORDER, SM_CXSIZEFRAME, SWP_FRAMECHANGED, SWP_NOACTIVATE,
        SWP_NOZORDER, SetWindowPos, WM_APP, WM_ENTERSIZEMOVE, WM_EXITSIZEMOVE, WM_NCCALCSIZE,
        WM_NCDESTROY, WM_NCHITTEST, WS_THICKFRAME,
    };

    /// The windows have no invisible resize border now (Windows 10 acrylic).
    static TIGHT: AtomicBool = AtomicBool::new(false);
    const SUBCLASS: usize = 0x10C5;
    /// Posted to a window whose frame has to change.
    const REFRAME: u32 = WM_APP + 0x10C5;

    /// Windows build number (19045 = Windows 10 22H2).
    pub(super) fn build() -> u32 {
        static BUILD: OnceLock<u32> = OnceLock::new();
        *BUILD.get_or_init(|| {
            use windows_sys::Wdk::System::SystemServices::RtlGetVersion;
            use windows_sys::Win32::System::SystemInformation::OSVERSIONINFOW;
            // SAFETY: OSVERSIONINFOW is plain data; its size field is set as the call requires.
            unsafe {
                let mut v: OSVERSIONINFOW = std::mem::zeroed();
                v.dwOSVersionInfoSize = size_of::<OSVERSIONINFOW>() as u32;
                RtlGetVersion(&mut v);
                v.dwBuildNumber
            }
        })
    }

    /// "Transparency effects" in the Windows settings (on when it cannot be read).
    pub(super) fn transparency_on() -> bool {
        let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
        let key = wide(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
        let name = wide("EnableTransparency");
        let (mut value, mut size) = (1u32, 4u32);
        // SAFETY: both strings end in NUL; `value` has room for the DWORD that `size` states.
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                RRF_RT_REG_DWORD,
                std::ptr::null_mut(),
                (&raw mut value).cast(),
                &mut size,
            )
        };
        status != 0 || value != 0
    }

    /// Windows 10 acrylic fills the whole window rectangle, also the resize border that is
    /// invisible otherwise, and shows as a blurred band around the window. Without that border
    /// the material ends at the content; `frame_proc` then does the resizing at the edges.
    /// The frame changes a moment later, from the message loop: GPUI, which is updating the
    /// window now, would miss the new content size.
    pub(super) fn set_tight_frame(on: bool) {
        if !on && !TIGHT.load(Ordering::Relaxed) {
            return;
        }
        TIGHT.store(on, Ordering::Relaxed);
        // SAFETY: enumerates windows of the calling thread only; `each` matches WNDENUMPROC.
        unsafe { EnumThreadWindows(GetCurrentThreadId(), Some(each), 0) };
    }

    unsafe extern "system" fn each(hwnd: HWND, _: LPARAM) -> i32 {
        // SAFETY: `hwnd` is a live window of this thread, handed in by `EnumThreadWindows`.
        unsafe {
            if resizable(hwnd) {
                SetWindowSubclass(hwnd, Some(frame_proc), SUBCLASS, 0);
                PostMessageW(hwnd, REFRAME, 0, 0);
                if TIGHT.load(Ordering::Relaxed) {
                    accent(hwnd, ACCENT_ACRYLIC);
                }
            }
        }
        1
    }

    /// Puts the frame that `TIGHT` asks for around the content, which keeps its place and size.
    unsafe fn reframe(hwnd: HWND) {
        // SAFETY: reads and sets the position of a live window of this thread.
        unsafe {
            if IsIconic(hwnd) != 0 || IsZoomed(hwnd) != 0 || !resizable(hwnd) {
                // Windows asks for the frame again when it is restored.
                return;
            }
            let (mut r, mut client) = (RECT::default(), RECT::default());
            GetWindowRect(hwnd, &mut r);
            GetClientRect(hwnd, &mut client);
            let border = (r.right - r.left) - client.right;
            let tight = TIGHT.load(Ordering::Relaxed);
            if tight == (border == 0) {
                return;
            }
            // The border is left, right and below; GPUI has none on top.
            let by = if tight {
                -(border / 2)
            } else {
                let dpi = GetDpiForWindow(hwnd);
                GetSystemMetricsForDpi(SM_CXSIZEFRAME, dpi)
                    + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi)
            };
            SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                r.left - by,
                r.top,
                r.right - r.left + 2 * by,
                r.bottom - r.top + by,
                SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
        }
    }

    /// An app window that is not full screen (helper windows have no resize border).
    unsafe fn resizable(hwnd: HWND) -> bool {
        // SAFETY: only reads the style of a live window.
        unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) as u32 & WS_THICKFRAME != 0 }
    }

    unsafe extern "system" fn frame_proc(
        hwnd: HWND,
        msg: u32,
        w: WPARAM,
        l: LPARAM,
        _: usize,
        _: usize,
    ) -> LRESULT {
        // SAFETY: called by Windows on the window's thread with a live `hwnd`; everything not
        // handled here goes on to GPUI's window procedure.
        unsafe {
            if msg == WM_NCDESTROY {
                RemoveWindowSubclass(hwnd, Some(frame_proc), SUBCLASS);
                return DefSubclassProc(hwnd, msg, w, l);
            }
            if msg == REFRAME {
                reframe(hwnd);
                return 0;
            }
            if !TIGHT.load(Ordering::Relaxed) {
                return DefSubclassProc(hwnd, msg, w, l);
            }
            match msg {
                // The client area is the whole window. A maximised one keeps GPUI's insets.
                WM_NCCALCSIZE if w != 0 && resizable(hwnd) && IsZoomed(hwnd) == 0 => 0,
                WM_NCHITTEST if resizable(hwnd) && IsZoomed(hwnd) == 0 => {
                    edge(hwnd, l).unwrap_or_else(|| DefSubclassProc(hwnd, msg, w, l))
                }
                // Acrylic makes a dragged window trail behind the pointer on Windows 10; the
                // plain blur does not.
                WM_ENTERSIZEMOVE => {
                    accent(hwnd, ACCENT_BLUR);
                    DefSubclassProc(hwnd, msg, w, l)
                }
                WM_EXITSIZEMOVE => {
                    accent(hwnd, ACCENT_ACRYLIC);
                    DefSubclassProc(hwnd, msg, w, l)
                }
                _ => DefSubclassProc(hwnd, msg, w, l),
            }
        }
    }

    /// Hit-test code of the window edge under the screen point in `l`, if any.
    unsafe fn edge(hwnd: HWND, l: LPARAM) -> Option<LRESULT> {
        let (sx, sy) = (l as i16 as i32, (l >> 16) as i16 as i32);
        let mut r = RECT::default();
        // SAFETY: reads the rectangle and DPI of a live window.
        let dpi = unsafe {
            GetWindowRect(hwnd, &mut r);
            GetDpiForWindow(hwnd) as i32
        };
        let px = |v: f32| (v * dpi as f32 / 96.0).round() as i32;
        let caption = px(crate::ui::scale::H_TITLEBAR);
        let size = (r.right - r.left, r.bottom - r.top);
        let at = super::edge_at(sx - r.left, sy - r.top, size.0, size.1, px(5.0), caption);
        Some(match at {
            (-1, -1) => HTTOPLEFT,
            (1, -1) => HTTOPRIGHT,
            (-1, 1) => HTBOTTOMLEFT,
            (1, 1) => HTBOTTOMRIGHT,
            (-1, _) => HTLEFT,
            (1, _) => HTRIGHT,
            (_, 1) => HTBOTTOM,
            // The top edge is GPUI's: it knows the caption buttons.
            _ => return None,
        } as LRESULT)
    }

    const ACCENT_BLUR: u32 = 3;
    const ACCENT_ACRYLIC: u32 = 4;

    /// The accent GPUI sets for `Blurred` (state 4, no tint), or its cheaper blur, with the
    /// thin border and the shadow that a window without a resize border lacks.
    unsafe fn accent(hwnd: HWND, state: u32) {
        #[repr(C)]
        struct Policy {
            state: u32,
            flags: u32,
            color: u32,
            animation: u32,
        }
        #[repr(C)]
        struct Data {
            attribute: u32,
            policy: *mut Policy,
            size: usize,
        }
        type SetAttribute = unsafe extern "system" fn(HWND, *mut Data) -> i32;
        // SAFETY: the undocumented user32 function with the signature GPUI also uses; the
        // policy outlives the call.
        unsafe {
            let user32 = GetModuleHandleA(c"user32.dll".as_ptr().cast());
            let name = c"SetWindowCompositionAttribute";
            let Some(f) = GetProcAddress(user32, name.as_ptr().cast()) else {
                return;
            };
            let set = std::mem::transmute::<unsafe extern "system" fn() -> isize, SetAttribute>(f);
            let mut policy = Policy {
                state,
                flags: 0x1E0,
                color: 0x0100_0000,
                animation: 0,
            };
            let mut data = Data {
                attribute: 19,
                policy: &mut policy,
                size: size_of::<Policy>(),
            };
            if state == ACCENT_ACRYLIC {
                // Acrylic comes out weak or not at all over another accent: clear that first.
                policy.state = 0;
                data.policy = &mut policy;
                set(hwnd, &mut data);
                policy.state = state;
                data.policy = &mut policy;
            }
            set(hwnd, &mut data);
        }
    }
}

#[cfg(not(windows))]
mod sys {
    pub(super) fn build() -> u32 {
        0
    }
    pub(super) fn transparency_on() -> bool {
        true
    }
    pub(super) fn set_tight_frame(_: bool) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsupported_or_missing_choice_uses_the_default() {
        let win10 = ["blur", "opaque"];
        assert_eq!(pick(None, &win10), "blur");
        assert_eq!(pick(Some("mica"), &win10), "blur");
        assert_eq!(pick(Some("opaque"), &win10), "opaque");
        assert_eq!(pick(Some("blur"), &["opaque"]), "opaque");
        assert_eq!(pick(None, &["mica", "blur"]), "mica");
    }

    #[test]
    fn edges_resize_but_spare_the_caption_buttons() {
        let at = |x, y| edge_at(x, y, 800, 600, 5, 36);
        assert_eq!(at(2, 300), (-1, 0));
        assert_eq!(at(797, 300), (1, 0));
        assert_eq!(at(400, 598), (0, 1));
        assert_eq!(at(2, 598), (-1, 1));
        assert_eq!(at(797, 2), (1, -1), "corner");
        assert_eq!(at(797, 20), (0, 0), "close button");
        assert_eq!(at(400, 300), (0, 0));
    }
}
