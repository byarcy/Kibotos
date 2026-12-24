//! Small windows built by hand (password, "Comprimir", progress): the parts
//! they share. Class, size and position for the monitor's DPI, message
//! font, controls, and the loop of a modal one.

use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{COLOR_BTNFACE, CreateFontIndirectW, DeleteObject, HBRUSH, HFONT, HGDIOBJ};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{GetDpiForSystem, GetDpiForWindow, SystemParametersInfoForDpi};
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, w};

/// Class names and styles of the controls used.
pub const LABEL: PCWSTR = w!("STATIC");
pub const EDIT: PCWSTR = w!("EDIT");
pub const BUTTON: PCWSTR = w!("BUTTON");
pub const COMBO: PCWSTR = w!("COMBOBOX");
pub const SS_ENDELLIPSIS: u32 = 0x4000;
pub const SS_PATHELLIPSIS: u32 = 0x8000;
pub const ES_PASSWORD: u32 = 0x20;
pub const ES_AUTOHSCROLL: u32 = 0x80;
pub const BS_DEFPUSHBUTTON: u32 = 1;
pub const BS_AUTOCHECKBOX: u32 = 3;
pub const CBS_DROPDOWNLIST: u32 = 3;
/// Reachable with the Tab key.
pub const TAB: u32 = WS_TABSTOP.0;

pub fn scale(v: i32, dpi: u32) -> i32 {
    v * dpi as i32 / 96
}

/// The font Windows uses in its own dialogs.
pub fn message_font(dpi: u32) -> HFONT {
    unsafe {
        let mut ncm = NONCLIENTMETRICSW { cbSize: std::mem::size_of::<NONCLIENTMETRICSW>() as u32, ..Default::default() };
        let _ = SystemParametersInfoForDpi(SPI_GETNONCLIENTMETRICS.0, ncm.cbSize, Some(&mut ncm as *mut _ as *mut _), 0, dpi);
        CreateFontIndirectW(&ncm.lfMessageFont)
    }
}

/// Where a window of size (w, h) goes to be centered over `owner`, or on
/// the screen.
fn centered(owner: Option<HWND>, w: i32, h: i32) -> (i32, i32) {
    let mut r = RECT::default();
    unsafe {
        if !owner.is_some_and(|o| GetWindowRect(o, &mut r).is_ok()) {
            r = RECT { left: 0, top: 0, right: GetSystemMetrics(SM_CXSCREEN), bottom: GetSystemMetrics(SM_CYSCREEN) };
        }
    }
    (r.left + (r.right - r.left - w) / 2, r.top + (r.bottom - r.top - h) / 2)
}

/// What sets one kind of window apart. The size is for 96 DPI.
pub struct Kind {
    pub class: PCWSTR,
    pub proc: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> windows::Win32::Foundation::LRESULT,
    pub width: i32,
    pub height: i32,
}

/// A window, destroyed with its font when this is dropped.
pub struct Popup {
    pub hwnd: HWND,
    owner: Option<HWND>,
    font: HFONT,
    dpi: u32,
    /// Width inside the borders, in pixels.
    pub inner_width: i32,
}

impl Popup {
    /// Creates the window, hidden. Without an owner it is a normal window
    /// with its own taskbar button (the Explorer menu commands).
    pub fn new(owner: HWND, kind: &Kind, title: &str) -> Option<Popup> {
        let owner = (!owner.is_invalid()).then_some(owner);
        unsafe {
            let hinst = GetModuleHandleW(None).unwrap_or_default();
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(kind.proc),
                hInstance: hinst.into(),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                hIcon: crate::app_icon(false),
                hIconSm: crate::app_icon(true),
                hbrBackground: HBRUSH((COLOR_BTNFACE.0 + 1) as _),
                lpszClassName: kind.class,
                ..Default::default()
            };
            RegisterClassExW(&wc); // fails harmlessly if already registered

            let dpi = owner.map_or_else(|| GetDpiForSystem(), |o| GetDpiForWindow(o)).max(96);
            let (w, h) = (scale(kind.width, dpi), scale(kind.height, dpi));
            let (x, y) = centered(owner, w, h);
            let taskbar = if owner.is_some() { WINDOW_EX_STYLE(0) } else { WS_EX_APPWINDOW };
            let hwnd = CreateWindowExW(
                WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT | taskbar,
                kind.class,
                &HSTRING::from(title),
                WS_POPUP | WS_CAPTION | WS_SYSMENU,
                x,
                y,
                w,
                h,
                owner,
                None,
                Some(hinst.into()),
                None,
            )
            .ok()?;
            let mut rc = RECT::default();
            let _ = GetClientRect(hwnd, &mut rc);
            Some(Popup { hwnd, owner, font: message_font(dpi), dpi, inner_width: rc.right })
        }
    }

    /// `v` pixels at 96 DPI, in this window's.
    pub fn px(&self, v: i32) -> i32 {
        scale(v, self.dpi)
    }

    /// Adds a control at (x, y, width, height), in this window's pixels.
    pub fn add(&self, class: PCWSTR, text: &str, style: u32, (x, y, w, h): (i32, i32, i32, i32), id: i32) -> HWND {
        unsafe {
            let border = if class.as_wide() == EDIT.as_wide() { WS_EX_CLIENTEDGE } else { WINDOW_EX_STYLE(0) };
            let hinst = GetModuleHandleW(None).unwrap_or_default();
            let control = CreateWindowExW(
                border,
                class,
                &HSTRING::from(text),
                WS_CHILD | WS_VISIBLE | WINDOW_STYLE(style),
                x,
                y,
                w,
                h,
                Some(self.hwnd),
                Some(HMENU(id as _)),
                Some(hinst.into()),
                None,
            )
            .unwrap_or_default();
            SendMessageW(control, WM_SETFONT, Some(WPARAM(self.font.0 as usize)), Some(LPARAM(1)));
            control
        }
    }

    /// Shows the window with the keyboard on `focus` and handles messages
    /// until `done`. The owner is disabled meanwhile.
    pub fn run_modal(&self, focus: HWND, done: impl Fn() -> bool) {
        unsafe {
            if let Some(o) = self.owner {
                let _ = EnableWindow(o, false);
            }
            let _ = ShowWindow(self.hwnd, SW_SHOW);
            let _ = SetForegroundWindow(self.hwnd);
            let _ = SetFocus(Some(focus));
            let mut msg = MSG::default();
            while !done() {
                if !GetMessageW(&mut msg, None, 0, 0).as_bool() {
                    PostQuitMessage(msg.wParam.0 as i32);
                    break;
                }
                // Tab, Enter (default button) and Esc (IDCANCEL) like a dialog.
                if !IsDialogMessageW(self.hwnd, &msg).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            // Before the window goes, or Windows would activate another
            // program's.
            if let Some(o) = self.owner {
                let _ = EnableWindow(o, true);
            }
        }
    }
}

impl Drop for Popup {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
            let _ = DeleteObject(HGDIOBJ(self.font.0));
        }
    }
}
