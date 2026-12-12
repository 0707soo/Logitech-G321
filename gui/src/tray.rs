//! The dialog owns the icon. Device I/O stays in the existing refresh worker.
use std::ptr::{null, null_mut};
use windows_sys::{
    Win32::{
        Foundation::{HWND, POINT},
        Graphics::Gdi::*,
        UI::{Input::KeyboardAndMouse::IsWindowEnabled, Shell::*, WindowsAndMessaging::*},
    },
    core::w,
};

const CALLBACK: u32 = WM_APP + 32;
const ICON_ID: u32 = 1;
// Shell defines NIN_KEYSELECT as (NIN_SELECT | NINF_KEY).
const KEY_SELECT: u32 = NIN_SELECT | NINF_KEY;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Battery {
    #[default]
    Unknown,
    Disconnected,
    Percent(u8),
}

impl From<&g321_control::Battery> for Battery {
    fn from(value: &g321_control::Battery) -> Self {
        use g321_control::Battery::*;
        match value {
            Level(n @ 0..=100) => Self::Percent(*n),
            Missing => Self::Disconnected,
            _ => Self::Unknown,
        }
    }
}

impl Battery {
    fn tooltip(self) -> String {
        match self {
            Self::Percent(n) => format!("G321 · 배터리 {n}%"),
            Self::Disconnected => "G321 · 연결 안 됨".into(),
            Self::Unknown => "G321 · 배터리 확인 불가".into(),
        }
    }

    // Render at the native small-icon size. The solid backing keeps the digits
    // legible in both taskbar themes. No dependency on installed fonts.
    fn pixels(self) -> [u32; 256] {
        const DIGITS: [[u8; 5]; 10] = [
            [7, 5, 5, 5, 7],
            [2, 6, 2, 2, 7],
            [7, 1, 7, 4, 7],
            [7, 1, 7, 1, 7],
            [5, 5, 7, 1, 1],
            [7, 4, 7, 1, 7],
            [7, 4, 7, 5, 7],
            [7, 1, 1, 1, 1],
            [7, 5, 7, 5, 7],
            [7, 5, 7, 1, 7],
        ];
        let mut pixels = [0xff18212e; 256];
        let mut draw = |x: usize, width: usize, glyph: [u8; 5]| {
            for (y, row) in glyph.into_iter().enumerate() {
                for dx in 0..width {
                    // 4-pixel zeroes for 100%, 6-pixel glyphs otherwise.
                    if row & (4 >> ((dx * 3 + 1) / width)) != 0 {
                        let i = (1 + 2 * y) * 16 + x + dx;
                        pixels[i] = 0xffffffff;
                        pixels[i + 16] = 0xffffffff;
                    }
                }
            }
        };
        match self {
            Self::Percent(100) => {
                draw(1, 4, DIGITS[1]);
                draw(6, 4, DIGITS[0]);
                draw(11, 4, DIGITS[0]);
            }
            Self::Percent(n) => {
                if n >= 10 {
                    draw(1, 6, DIGITS[(n / 10 % 10) as usize]);
                }
                draw(if n >= 10 { 9 } else { 5 }, 6, DIGITS[(n % 10) as usize]);
            }
            Self::Disconnected => draw(5, 6, [0, 5, 2, 5, 0]),
            Self::Unknown => draw(5, 6, [7, 1, 2, 0, 2]),
        }
        if let Self::Percent(n) = self {
            let fill = (14 * usize::from(n)).div_ceil(100);
            let color = if n <= 20 { 0xffffa357 } else { 0xff4de3b5 };
            for row in [13, 14] {
                for x in 0..14 {
                    pixels[row * 16 + x + 1] = if x < fill { color } else { 0xff525f71 };
                }
            }
        }
        pixels
    }

    unsafe fn icon(self) -> HICON {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: 16,
                biHeight: -16, // top-down BGRA
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = null_mut();
        let color = CreateDIBSection(null_mut(), &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        if color.is_null() {
            return null_mut();
        }
        let mask = CreateBitmap(16, 16, 1, 1, [0u8; 32].as_ptr().cast());
        let mut icon = null_mut();
        if !mask.is_null() {
            bits.cast::<u32>()
                .copy_from_nonoverlapping(self.pixels().as_ptr(), 256);
            icon = CreateIconIndirect(&ICONINFO {
                fIcon: 1,
                hbmColor: color,
                hbmMask: mask,
                ..Default::default()
            });
            DeleteObject(mask);
        }
        DeleteObject(color);
        icon
    }
}

// Decode shell callbacks and menu results without a running Explorer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Action {
    Restore,
    Menu,
    Exit,
    Dismiss,
    Ignore,
}

fn callback(w: usize, l: isize) -> Action {
    let id = (l as u32) >> 16;
    let event = l as u32 & 0xffff;
    let legacy = id == 0 && w == ICON_ID as usize;
    if id != ICON_ID && !legacy {
        return Action::Ignore;
    }
    match event {
        WM_LBUTTONUP | NIN_SELECT | KEY_SELECT => Action::Restore,
        WM_CONTEXTMENU => Action::Menu,
        WM_RBUTTONUP if legacy => Action::Menu,
        _ => Action::Ignore,
    }
}

const MENU_OPEN: usize = 1;
const MENU_EXIT: usize = 2;

fn menu_choice(command: i32) -> Action {
    match command as usize {
        MENU_OPEN => Action::Restore,
        MENU_EXIT => Action::Exit,
        _ => Action::Dismiss,
    }
}

#[derive(Default)]
pub struct Tray {
    hwnd: HWND,
    installed: bool,
    taskbar_created: u32,
    battery: Battery,
}

impl Tray {
    fn data(&self) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: ICON_ID,
            ..Default::default()
        }
    }

    /// # Safety
    /// Call on the UI thread with the live dialog that owns this tray icon.
    pub unsafe fn update(&mut self, h: HWND, battery: Battery) {
        // When hidden, also retry on each refresh: Explorer may have restarted
        // during a nested popup menu loop, before its broadcast could be handled.
        if self.installed && self.battery == battery && IsWindowVisible(h) != 0 {
            return;
        }
        self.hwnd = h;
        self.battery = battery;
        if self.taskbar_created == 0 {
            self.taskbar_created = RegisterWindowMessageW(w!("TaskbarCreated"));
        }
        let mut tip = [0; 128];
        for (slot, ch) in tip
            .iter_mut()
            .take(127)
            .zip(battery.tooltip().encode_utf16())
        {
            *slot = ch;
        }
        let icon = battery.icon();
        let data = NOTIFYICONDATAW {
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP,
            uCallbackMessage: CALLBACK,
            hIcon: icon,
            szTip: tip,
            ..self.data()
        };
        // Explorer may have restarted, or only recreated the taskbar on a DPI change.
        self.installed = false;
        if !icon.is_null() {
            if Shell_NotifyIconW(NIM_MODIFY, &data) != 0 {
                self.installed = true;
            } else if Shell_NotifyIconW(NIM_ADD, &data) != 0 {
                self.installed = true;
                let mut version = self.data();
                version.Anonymous.uVersion = NOTIFYICON_VERSION_4;
                Shell_NotifyIconW(NIM_SETVERSION, &version);
            }
            DestroyIcon(icon);
        }
        if !self.installed {
            self.remove();
            if IsWindowVisible(h) == 0 && IsIconic(h) != 0 {
                ShowWindow(h, SW_RESTORE);
            }
        }
    }

    /// # Safety
    /// Forward messages from the owning dialog on its UI thread, including WM_DESTROY.
    pub unsafe fn handle(&mut self, h: HWND, msg: u32, w: usize, l: isize) -> bool {
        match msg {
            WM_DESTROY => {
                self.remove();
                false
            }
            WM_SIZE
                if w == SIZE_MINIMIZED as usize && self.installed && self.taskbar_created != 0 =>
            {
                ShowWindow(h, SW_HIDE);
                true
            }
            CALLBACK if self.installed => {
                if IsWindowEnabled(h) != 0 {
                    let mut action = callback(w, l);
                    if action == Action::Menu {
                        action = self.menu(h);
                    }
                    match action {
                        Action::Restore => restore(h),
                        Action::Exit => {
                            // Go through the same unsaved-edit check as the close button.
                            PostMessageW(h, WM_CLOSE, 0, 0);
                        }
                        Action::Dismiss => {
                            Shell_NotifyIconW(NIM_SETFOCUS, &self.data());
                        }
                        _ => {}
                    }
                }
                true
            }
            _ if msg != 0 && msg == self.taskbar_created => {
                self.installed = false;
                self.update(h, self.battery);
                true
            }
            _ => false,
        }
    }

    unsafe fn menu(&self, h: HWND) -> Action {
        let mut pos = POINT::default();
        if GetCursorPos(&mut pos) == 0 {
            return Action::Dismiss;
        }
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return Action::Dismiss;
        }
        AppendMenuW(menu, MF_STRING, MENU_OPEN, w!("열기"));
        AppendMenuW(menu, MF_STRING, MENU_EXIT, w!("종료"));
        SetForegroundWindow(h);
        let choice = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
            pos.x,
            pos.y,
            0,
            h,
            null(),
        );
        PostMessageW(h, WM_NULL, 0, 0);
        DestroyMenu(menu);
        menu_choice(choice)
    }

    fn remove(&mut self) {
        if !self.hwnd.is_null() {
            unsafe {
                Shell_NotifyIconW(NIM_DELETE, &self.data());
            }
            self.hwnd = null_mut();
            self.installed = false;
        }
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        self.remove();
    }
}

unsafe fn restore(h: HWND) {
    ShowWindow(h, SW_RESTORE);
    SetForegroundWindow(h);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn v4_packed_callbacks_and_menu_choices() {
        let packed = |event| ((ICON_ID << 16) | event) as isize;
        // v4 wParam carries coordinates, not the icon ID.
        for event in [NIN_SELECT, KEY_SELECT, WM_LBUTTONUP] {
            assert_eq!(callback(0x0345_0234, packed(event)), Action::Restore);
        }
        assert_eq!(callback(0, packed(WM_CONTEXTMENU)), Action::Menu);
        assert_eq!(callback(0, packed(WM_RBUTTONUP)), Action::Ignore);
        assert_eq!(callback(1, WM_RBUTTONUP as isize), Action::Menu);
        assert_eq!(
            callback(1, ((2 << 16) | NIN_SELECT) as isize),
            Action::Ignore
        );
        assert_eq!(menu_choice(1), Action::Restore);
        assert_eq!(menu_choice(2), Action::Exit);
        assert_eq!(menu_choice(0), Action::Dismiss);
    }

    #[test]
    fn unknown_and_disconnected_are_not_zero() {
        assert_eq!(
            Battery::from(&g321_control::Battery::Missing),
            Battery::Disconnected
        );
        assert_eq!(
            Battery::from(&g321_control::Battery::NoResponse),
            Battery::Unknown
        );
        assert_ne!(Battery::Unknown.pixels(), Battery::Disconnected.pixels());
        for state in [Battery::Unknown, Battery::Disconnected] {
            assert_ne!(state.pixels(), Battery::Percent(0).pixels());
            assert!(!state.tooltip().contains('%'));
        }
        assert_eq!(
            Battery::from(&g321_control::Battery::Level(255)),
            Battery::Unknown
        );
    }

    #[test]
    fn every_percentage_has_distinct_digits_and_an_exact_tooltip() {
        let mut seen = std::collections::HashSet::new();
        for n in 0..=100 {
            let battery = Battery::from(&g321_control::Battery::Level(n));
            assert!(seen.insert(battery.pixels()[..12 * 16].to_vec()));
            assert_eq!(battery.tooltip(), format!("G321 · 배터리 {n}%"));
        }
    }
}
