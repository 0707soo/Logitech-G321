use super::output_session::{self, Target};
use g321_settings::{ENDPOINT_KEY, SETTINGS_PID, Settings};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver},
    },
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{E_ACCESSDENIED, E_INVALIDARG, PROPERTYKEY, STG_E_ACCESSDENIED},
        Media::Audio::*,
        System::{
            Com::{StructuredStorage::*, *},
            Variant::{VT_EMPTY, VT_LPWSTR},
        },
        UI::Shell::{PropertiesSystem::IPropertyStore, SHStrDupW},
    },
    core::*,
};
use windows_sys::Win32::System::Registry::*;

const USB_PARENT: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xb3f8fa53_0004_438e_9003_51a46e139bfc),
    pid: 2,
};
const SETTINGS: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(ENDPOINT_KEY),
    pid: SETTINGS_PID,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Access {
    Unregistered,
    ReadOnly,
    Unavailable,
    Writable,
}

#[derive(Clone, Debug)]
pub struct Endpoint {
    id: String,
    access: Access,
    // Keep even malformed JSON verbatim. Confirmation must only apply to the
    // exact value that was inspected, never to a later unrelated read error.
    snapshot: Option<String>,
    // None means no stored JSON. An unreadable setting is not a default, and
    // a successful read says nothing about what the audio engine has loaded.
    pub saved: std::result::Result<Option<Settings>, String>,
}

impl Endpoint {
    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn registered(&self) -> bool {
        matches!(self.access, Access::ReadOnly | Access::Writable)
    }

    pub fn writable(&self) -> bool {
        self.access == Access::Writable
    }

    pub fn status(&self) -> &'static str {
        match self.access {
            Access::Unregistered => "G321 재생 장치 · APO 미등록 · 이 PC에서만 편집할 수 있습니다.",
            Access::ReadOnly => {
                "G321 APO 등록됨 · 읽기 전용 · 출력 모드에서 프리셋을 적용할 수 있습니다."
            }
            Access::Unavailable => "G321 APO 등록됨 · 출력 설정 또는 쓰기 권한 확인 불가",
            Access::Writable => {
                "G321 APO 등록됨 · 출력 설정을 쓸 수 있습니다. 실제 소리는 확인할 수 없습니다."
            }
        }
    }

    fn compare_snapshot(
        &self,
        latest: Option<&str>,
        confirmed: bool,
    ) -> std::result::Result<(), String> {
        if !self.writable() {
            return Err(self.status().into());
        }
        if self.snapshot.as_deref() != latest {
            return Err("기존 출력 설정이 변경되었습니다. 값을 다시 확인한 뒤 저장하세요.".into());
        }
        if self.saved.is_err() && !confirmed {
            return Err("형식이 잘못된 기존 출력 설정을 덮어쓰려면 확인이 필요합니다.".into());
        }
        Ok(())
    }
}

fn access_error(e: &Error) -> Access {
    match e.code() {
        E_ACCESSDENIED | STG_E_ACCESSDENIED => Access::ReadOnly,
        _ => Access::Unavailable,
    }
}

// Opening and releasing a store without SetValue/Commit does not write settings.
// Probe only a registered endpoint and do not infer access from user/group names.
fn probe_access(device: &IMMDevice) -> Access {
    match unsafe { device.OpenPropertyStore(STGM_READWRITE) } {
        Ok(_) => Access::Writable,
        Err(e) => access_error(&e),
    }
}

fn string(store: &IPropertyStore, key: &PROPERTYKEY) -> Result<Option<String>> {
    unsafe {
        // GetValue returns an owning PROPVARIANT; windows-rs clears it on drop.
        let value = store.GetValue(key)?;
        let inner = &*value.Anonymous.Anonymous;
        match inner.vt {
            VT_EMPTY => Ok(None),
            VT_LPWSTR if !inner.Anonymous.pwszVal.is_null() => inner
                .Anonymous
                .pwszVal
                .to_string()
                .map(Some)
                .map_err(Into::into),
            _ => Err(E_INVALIDARG.into()),
        }
    }
}

fn set_text(store: &IPropertyStore, text: &str) -> Result<()> {
    // PROPVARIANT::drop calls PropVariantClear, which owns the VT_LPWSTR
    // allocation. SHStrDupW uses CoTaskMemAlloc, not the Rust Vec allocator.
    // PROPVARIANT::from(&str) would produce VT_BSTR, the wrong property type.
    let data = super::wide(text);
    unsafe {
        let mut value = PROPVARIANT::default();
        let inner = &mut *value.Anonymous.Anonymous;
        inner.Anonymous.pwszVal = SHStrDupW(PCWSTR(data.as_ptr()))?;
        inner.vt = VT_LPWSTR;
        store.SetValue(&SETTINGS, &value)
    }
}

fn decode_saved(text: Option<&str>) -> std::result::Result<Option<Settings>, String> {
    text.map(Settings::decode).transpose()
}

fn g321_parent(parent: &str) -> bool {
    parent
        .to_ascii_uppercase()
        .strip_prefix(r"{1}.USB\VID_046D&PID_0B39&MI_00\")
        .is_some_and(|s| !s.is_empty() && !s.contains('\\'))
}

fn matches_output(store: &IPropertyStore) -> std::result::Result<bool, String> {
    Ok(string(store, &USB_PARENT)
        .map_err(|e| e.to_string())?
        .as_deref()
        .is_some_and(g321_parent))
}

fn render_guid(id: &str) -> std::result::Result<&str, String> {
    let guid = id
        .strip_prefix("{0.0.0.00000000}.")
        .ok_or("재생 장치 ID 오류")?;
    guid.strip_prefix('{')
        .and_then(|s| s.strip_suffix('}'))
        .and_then(|s| GUID::try_from(s).ok())
        .ok_or("재생 장치 GUID 오류")?;
    Ok(guid)
}

pub fn valid_render(id: &str) -> bool {
    render_guid(id).is_ok()
}

fn own_effect(clsid: &str) -> bool {
    clsid.eq_ignore_ascii_case("{D22C0B6A-CBAA-4E95-AB97-1132A464B491}")
        || clsid.eq_ignore_ascii_case("{397317F1-6AF3-4D20-86E7-D52903C60B1A}")
}

fn registry_binding(guid: &str) -> std::result::Result<bool, String> {
    let path = super::wide(&format!(
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio\Render\{guid}\FxProperties"
    ));
    let name = super::wide("{D04E05A6-594B-4FB6-A80D-01AF5EED7D1D},7");
    let mut buf = [0u16; 64];
    let mut size = (buf.len() * 2) as u32;
    let rc = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            path.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buf.as_mut_ptr().cast(),
            &mut size,
        )
    };
    match rc {
        0 => Ok(own_effect(&String::from_utf16_lossy(
            &buf[..buf.iter().position(|v| *v == 0).unwrap_or(buf.len())],
        ))),
        2 | 3 => Ok(false),
        _ => Err(format!("효과 등록값 조회 오류 {rc}")),
    }
}

// Keep the same IMMDevice from the unique active-render scan through writes.
// Never redirect a user action to a newly selected or replacement endpoint.
fn active_output() -> std::result::Result<(IMMDevice, Endpoint), String> {
    unsafe {
        let en: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).map_err(|e| e.to_string())?;
        let devices = en
            .EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)
            .map_err(|e| e.to_string())?;
        let mut found = None;
        for i in 0..devices.GetCount().map_err(|e| e.to_string())? {
            let d = devices.Item(i).map_err(|e| e.to_string())?;
            let store = d.OpenPropertyStore(STGM_READ).map_err(|e| e.to_string())?;
            if !matches_output(&store)? {
                continue;
            }
            if found.is_some() {
                return Err("G321 재생 장치가 여러 개입니다.".into());
            }
            let raw = d.GetId().map_err(|e| e.to_string())?;
            let id = raw.to_string();
            CoTaskMemFree(Some(raw.0.cast()));
            let id = id.map_err(|e| e.to_string())?;
            let bound = registry_binding(render_guid(&id)?)?;
            let raw = string(&store, &SETTINGS);
            drop(store);
            let access = if !bound {
                Access::Unregistered
            } else if raw.is_err() {
                // A failed read cannot be compared later, even after confirmation.
                Access::Unavailable
            } else {
                probe_access(&d)
            };
            let (snapshot, saved) = match raw {
                Ok(text) => {
                    let decoded = decode_saved(text.as_deref());
                    (text, decoded)
                }
                Err(e) => (None, Err(e.to_string())),
            };
            found = Some((
                d,
                Endpoint {
                    id,
                    access,
                    snapshot,
                    saved,
                },
            ));
        }
        found.ok_or_else(|| "활성 G321 재생 장치 없음".into())
    }
}

pub fn inspect() -> std::result::Result<Endpoint, String> {
    active_output().map(|(_, endpoint)| endpoint)
}

fn check_target(
    expected: &Endpoint,
    target: &Endpoint,
    confirmed: bool,
) -> std::result::Result<(), String> {
    if target.id != expected.id {
        return Err("재생 장치가 변경되었습니다. 상태를 새로 고친 후 다시 시도하세요.".into());
    }
    if !target.writable() {
        return Err(target.status().into());
    }
    expected.compare_snapshot(target.snapshot.as_deref(), confirmed)
}

fn publish_to(
    target_session: &Target,
    expected: &Endpoint,
    settings: &Settings,
    confirmed: bool,
    cancelled: &AtomicBool,
) -> std::result::Result<Endpoint, String> {
    let check_session = || {
        if output_session::testing()
            || !target_session.matches(&expected.id)
            || cancelled.load(Ordering::Acquire)
        {
            return Err("출력 모드의 대상 장치 또는 상태가 바뀌었습니다.");
        }
        Ok(())
    };
    check_session()?;
    settings.validate()?;
    let text = serde_json::to_string(settings).map_err(|e| e.to_string())?;
    // Reject anything the APO would not be able to reload.
    let decoded = Settings::decode(&text)?;
    let (device, mut target) = active_output()?;
    check_target(expected, &target, confirmed)?;
    unsafe {
        let store = device
            .OpenPropertyStore(STGM_READWRITE)
            .map_err(|e| format!("출력 설정을 쓰기용으로 열 수 없습니다. ({e})"))?;
        if !matches_output(&store)?
            || device.GetState().map_err(|e| e.to_string())? != DEVICE_STATE_ACTIVE
            || !registry_binding(render_guid(&target.id)?)?
        {
            return Err(
                "G321 출력 상태가 변경되었습니다. 상태를 새로 고친 후 다시 시도하세요.".into(),
            );
        }
        // Check again on the very store that will be written. A lost permission
        // or failed read is not equivalent to an absent setting.
        let latest = string(&store, &SETTINGS)
            .map_err(|e| format!("기존 출력 설정을 다시 읽지 못해 저장하지 않았습니다. ({e})"))?;
        expected.compare_snapshot(latest.as_deref(), confirmed)?;
        check_session()?;
        set_text(&store, &text).map_err(|e| format!("출력 설정 저장 실패 ({e})"))?;
        check_session()?;
        store
            .Commit()
            .map_err(|e| format!("출력 설정을 확인할 수 없습니다. ({e})"))?;
        drop(store);
        let read = device
            .OpenPropertyStore(STGM_READ)
            .and_then(|s| string(&s, &SETTINGS))
            .map_err(|e| format!("저장한 출력 설정을 확인할 수 없습니다. ({e})"))?;
        if read.as_deref() != Some(&text) {
            return Err("저장 후 다시 읽은 출력 설정이 일치하지 않습니다.".into());
        }
        target.snapshot = read;
        target.saved = Ok(Some(decoded));
        Ok(target)
    }
}

/// Single in-flight write with one optional newer user selection. No retry on
/// failure, timeout, changed device, or window close. The worker owns its COM apartment.
pub struct PendingWrite {
    rx: Receiver<std::result::Result<Endpoint, String>>,
    cancelled: Arc<AtomicBool>,
    started: Instant,
    pub next: Option<Settings>,
}

impl PendingWrite {
    pub fn start(
        session: Target,
        expected: Endpoint,
        settings: Settings,
        confirmed: bool,
    ) -> std::result::Result<Self, String> {
        let (tx, rx) = mpsc::channel();
        let cancelled = Arc::new(AtomicBool::new(false));
        let stop = cancelled.clone();
        std::thread::Builder::new()
            .spawn(move || {
                let init = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
                let result = if init.is_ok() {
                    let write = publish_to(&session, &expected, &settings, confirmed, &stop);
                    unsafe { CoUninitialize() };
                    write
                } else {
                    Err("출력 설정에 필요한 오디오 기능을 시작할 수 없습니다.".into())
                };
                let _ = tx.send(result);
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            rx,
            cancelled,
            started: Instant::now(),
            next: None,
        })
    }

    pub fn cancel(&mut self) {
        self.cancelled.store(true, Ordering::Release);
        self.next = None;
    }

    pub fn cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }

    pub fn poll(&mut self) -> Option<std::result::Result<Endpoint, String>> {
        match self.rx.try_recv() {
            Ok(result) => Some(result),
            Err(mpsc::TryRecvError::Disconnected) => {
                Some(Err("출력 설정 요청이 중단되었습니다.".into()))
            }
            Err(mpsc::TryRecvError::Empty) => None,
        }
    }

    pub fn expired(&self) -> bool {
        self.started.elapsed() >= Duration::from_secs(5)
    }
}

impl Drop for PendingWrite {
    fn drop(&mut self) {
        self.cancel();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn owned_lpwstr_survives_repeated_memory_store_roundtrips() -> Result<()> {
        use windows::Win32::UI::Shell::PropertiesSystem::PSCreateMemoryPropertyStore;

        // No IMMDevice, registry binding or real audio endpoint is accessed.
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
            let result = (|| -> Result<()> {
                let mut raw = std::ptr::null_mut();
                PSCreateMemoryPropertyStore(&IPropertyStore::IID, &mut raw)?;
                let store = IPropertyStore::from_raw(raw);
                for index in 0..128 {
                    let text = format!("{{\"test\":\"출력 설정 {index}\"}}");
                    set_text(&store, &text)?;
                    // Setter's PROPVARIANT and original UTF-16 Vec have dropped.
                    store.Commit()?;
                    assert_eq!(string(&store, &SETTINGS)?.as_deref(), Some(text.as_str()));
                }
                Ok(())
            })();
            CoUninitialize();
            result
        }
    }

    #[test]
    fn recognizes_only_the_two_supported_effects() {
        assert!(own_effect("{d22c0b6a-cbaa-4e95-ab97-1132a464b491}"));
        assert!(own_effect("{397317F1-6AF3-4D20-86E7-D52903C60B1A}"));
        assert!(!own_effect("{397317F1-6AF3-4D20-86E7-D52903C60B1B}"));
    }

    #[test]
    fn parent_and_render_id_are_exact() {
        assert!(g321_parent(r"{1}.USB\vid_046D&pid_0B39&mi_00\instance"));
        for other in [
            r"{1}.USB\VID_046D&PID_FFFF&MI_00\instance",
            r"{1}.USB\VID_046D&PID_0B39&MI_03\instance",
            r"{1}.USB\VID_046D&PID_0B39&MI_00\",
            r"{1}.USB\VID_046D&PID_0B39&MI_00\instance\extra",
        ] {
            assert!(!g321_parent(other));
        }
        let guid = "{d22c0b6a-cbaa-4e95-ab97-1132a464b491}";
        assert_eq!(
            render_guid(&format!("{{0.0.0.00000000}}.{guid}")).unwrap(),
            guid
        );
        assert!(render_guid(&format!("{{0.0.1.00000000}}.{guid}")).is_err());
        assert!(render_guid(&format!("{{0.0.0.00000000}}.{guid}\\other")).is_err());
    }

    #[test]
    fn unknown_saved_config_is_not_treated_as_a_default() {
        assert!(decode_saved(None).unwrap().is_none());
        assert!(decode_saved(Some("")).is_err());
        assert!(decode_saved(Some("{}")).is_err());
        let settings = Settings {
            bypass: true,
            ..Default::default()
        };
        let text = serde_json::to_string(&settings).unwrap();
        assert!(decode_saved(Some(&text)).unwrap().unwrap().bypass);
    }

    fn snapshot(text: Option<&str>) -> Endpoint {
        Endpoint {
            id: "device-a".into(),
            access: Access::Writable,
            snapshot: text.map(str::to_string),
            saved: decode_saved(text),
        }
    }

    #[test]
    fn write_requires_the_same_registered_and_writable_device() {
        let expected = snapshot(None);
        let mut target = expected.clone();
        assert!(check_target(&expected, &target, false).is_ok());
        target.id = "device-b".into();
        assert!(check_target(&expected, &target, true).is_err());
        for access in [Access::Unregistered, Access::ReadOnly, Access::Unavailable] {
            let target = Endpoint {
                access,
                ..expected.clone()
            };
            assert!(!target.writable());
            assert!(check_target(&expected, &target, true).is_err());
            assert!(check_target(&target, &expected, true).is_err());
        }
        assert_eq!(access_error(&E_ACCESSDENIED.into()), Access::ReadOnly);
        assert_eq!(access_error(&STG_E_ACCESSDENIED.into()), Access::ReadOnly);
        assert_eq!(access_error(&E_INVALIDARG.into()), Access::Unavailable);
    }

    #[test]
    fn confirmation_applies_only_to_the_exact_snapshot() {
        let malformed = snapshot(Some("invalid"));
        assert!(check_target(&malformed, &malformed, false).is_err());
        assert!(check_target(&malformed, &malformed, true).is_ok());
        for changed in [snapshot(None), snapshot(Some("")), snapshot(Some("broken"))] {
            assert!(check_target(&malformed, &changed, true).is_err());
        }
        let old = serde_json::to_string(&Settings::default()).unwrap();
        let new = serde_json::to_string(&Settings {
            bypass: true,
            ..Default::default()
        })
        .unwrap();
        assert!(check_target(&snapshot(Some(&old)), &snapshot(Some(&new)), false).is_err());
        assert!(snapshot(None).compare_snapshot(Some(&old), false).is_err());
    }
}
