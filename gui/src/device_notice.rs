//! Win32 device notifications are hints, never device identities. Re-enumerate
//! the exact receiver and active render endpoint after the event burst settles.
use windows_sys::Win32::{
    Devices::{HumanInterfaceDevice::GUID_DEVINTERFACE_HID, Usb::GUID_DEVINTERFACE_USB_DEVICE},
    Foundation::HWND,
    Media::Audio::DEVINTERFACE_AUDIO_RENDER,
    UI::WindowsAndMessaging::*,
};

pub struct Registration(Vec<HDEVNOTIFY>);

impl Registration {
    /// The dialog owns the registrations for its window lifetime.
    pub unsafe fn new(hwnd: HWND) -> Option<Self> {
        let mut handles = Vec::new();
        for class in [
            GUID_DEVINTERFACE_USB_DEVICE,
            GUID_DEVINTERFACE_HID,
            DEVINTERFACE_AUDIO_RENDER,
        ] {
            let filter = DEV_BROADCAST_DEVICEINTERFACE_W {
                dbcc_size: size_of::<DEV_BROADCAST_DEVICEINTERFACE_W>() as u32,
                dbcc_devicetype: DBT_DEVTYP_DEVICEINTERFACE,
                dbcc_classguid: class,
                ..Default::default()
            };
            let handle = unsafe {
                RegisterDeviceNotificationW(
                    hwnd,
                    (&raw const filter).cast(),
                    DEVICE_NOTIFY_WINDOW_HANDLE,
                )
            };
            if !handle.is_null() {
                handles.push(handle);
            }
        }
        // Basic top-level WM_DEVICECHANGE and periodic/manual checks still work.
        (!handles.is_empty()).then_some(Self(handles))
    }
}

impl Drop for Registration {
    fn drop(&mut self) {
        for handle in self.0.drain(..) {
            unsafe { UnregisterDeviceNotification(handle) };
        }
    }
}

pub fn should_refresh(event: usize, _data: isize) -> bool {
    // Do not dereference a borrowed or unsolicited lParam or perform I/O here.
    // Coalescing also covers interfaces arriving in different orders.
    matches!(
        event as u32,
        DBT_DEVNODES_CHANGED
            | DBT_DEVICEARRIVAL
            | DBT_DEVICEREMOVEPENDING
            | DBT_DEVICEREMOVECOMPLETE
            | DBT_DEVICEQUERYREMOVEFAILED
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_events_only_invalidate_the_cached_result() {
        for event in [
            DBT_DEVNODES_CHANGED,
            DBT_DEVICEARRIVAL,
            DBT_DEVICEREMOVEPENDING,
            DBT_DEVICEREMOVECOMPLETE,
            DBT_DEVICEQUERYREMOVEFAILED,
        ] {
            assert!(should_refresh(event as usize, 0));
        }
        assert!(!should_refresh(DBT_DEVICEQUERYREMOVE as usize, 0));
        assert!(!should_refresh(DBT_LOW_DISK_SPACE as usize, 0));
    }
}
