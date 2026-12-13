//! Use the local Windows Sound control-panel icon. The editor owns both
//! sizes until DialogBoxParamW returns; the live battery tray is independent.
use windows_sys::Win32::{
    Foundation::HWND,
    System::SystemInformation::GetSystemDirectoryW,
    UI::{Shell::ExtractIconExW, WindowsAndMessaging::*},
};

#[derive(Default)]
pub struct WindowIcons {
    large: HICON,
    small: HICON,
}

impl WindowIcons {
    pub fn load() -> Self {
        let mut system = [0u16; 260];
        let n = unsafe { GetSystemDirectoryW(system.as_mut_ptr(), system.len() as u32) } as usize;
        if n > 0 && n < system.len() {
            // Prefer Sound, then Windows' headphones resource. No search
            // through the working directory, PATH, or user-supplied files.
            for (name, index) in [(r"\mmsys.cpl", 0), (r"\mmres.dll", -3011)] {
                let mut path = system[..n].to_vec();
                path.extend(super::wide(name));
                let mut icons = Self::default();
                unsafe {
                    ExtractIconExW(path.as_ptr(), index, &mut icons.large, &mut icons.small, 1);
                }
                if !icons.large.is_null() && !icons.small.is_null() {
                    return icons;
                }
            }
        }
        Self::default()
    }

    pub unsafe fn attach(&self, h: HWND) {
        if !self.large.is_null() {
            unsafe {
                SendMessageW(h, WM_SETICON, ICON_BIG as usize, self.large as isize);
                SendMessageW(h, WM_SETICON, ICON_SMALL as usize, self.small as isize);
            }
        }
    }
}

impl Drop for WindowIcons {
    fn drop(&mut self) {
        for icon in [self.large, self.small] {
            if !icon.is_null() {
                unsafe { DestroyIcon(icon) };
            }
        }
    }
}
