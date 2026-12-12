use g321_settings::{ENDPOINT_KEY, SETTINGS_PID, Settings};
use windows::{
    Win32::{
        Foundation::{E_INVALIDARG, PROPERTYKEY},
        Media::Audio::*,
        System::{
            Com::{StructuredStorage::*, *},
            Variant::{VT_EMPTY, VT_LPWSTR},
        },
        UI::Shell::PropertiesSystem::IPropertyStore,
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

#[derive(Clone, Debug)]
pub struct Endpoint {
    pub id: String,
    pub bound: bool,
    // None means no stored JSON. An unreadable setting is not a default, and
    // a successful read says nothing about what the audio engine has loaded.
    pub saved: std::result::Result<Option<Settings>, String>,
}

fn string(store: &IPropertyStore, key: &PROPERTYKEY) -> Result<Option<String>> {
    unsafe {
        let mut value = store.GetValue(key)?;
        let inner = &*value.Anonymous.Anonymous;
        let result = match inner.vt {
            VT_EMPTY => Ok(None),
            VT_LPWSTR if !inner.Anonymous.pwszVal.is_null() => inner
                .Anonymous
                .pwszVal
                .to_string()
                .map(Some)
                .map_err(Into::into),
            _ => Err(E_INVALIDARG.into()),
        };
        PropVariantClear(&mut value)?;
        result
    }
}

fn decode_saved(text: Option<&str>) -> std::result::Result<Option<Settings>, String> {
    text.filter(|s| !s.is_empty())
        .map(Settings::decode)
        .transpose()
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
        0 => Ok(String::from_utf16_lossy(
            &buf[..buf.iter().position(|v| *v == 0).unwrap_or(buf.len())],
        )
        .eq_ignore_ascii_case("{D22C0B6A-CBAA-4E95-AB97-1132A464B491}")),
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
            let saved = string(&store, &SETTINGS)
                .map_err(|e| e.to_string())
                .and_then(|s| decode_saved(s.as_deref()));
            found = Some((d, Endpoint { id, bound, saved }));
        }
        found.ok_or_else(|| "활성 G321 재생 장치 없음".into())
    }
}

pub fn inspect() -> std::result::Result<Endpoint, String> {
    active_output().map(|(_, endpoint)| endpoint)
}

fn check_target(expected_id: &str, target: &Endpoint) -> std::result::Result<(), String> {
    if target.id != expected_id {
        return Err("재생 장치가 변경되었습니다. 상태를 새로 고친 후 다시 시도하세요.".into());
    }
    if !target.bound {
        return Err("G321 출력에 Windows 오디오 효과(APO)가 등록되지 않았습니다.".into());
    }
    Ok(())
}

pub fn publish_to(expected_id: &str, settings: &Settings) -> std::result::Result<(), String> {
    settings.validate()?;
    let text = serde_json::to_string(settings).map_err(|e| e.to_string())?;
    // Reject anything the APO would not be able to reload.
    Settings::decode(&text)?;
    let (device, target) = active_output()?;
    check_target(expected_id, &target)?;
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
        let mut data = super::wide(&text);
        // SetValue copies the borrowed string; it remains live through the call.
        let mut v = PROPVARIANT::default();
        let inner = &mut *v.Anonymous.Anonymous;
        inner.vt = VT_LPWSTR;
        inner.Anonymous.pwszVal = PWSTR(data.as_mut_ptr());
        store
            .SetValue(&SETTINGS, &v)
            .and_then(|()| store.Commit())
            .map_err(|e| format!("출력 설정 저장 실패 ({e})"))?;
        drop(store);
        let read = device
            .OpenPropertyStore(STGM_READ)
            .and_then(|s| string(&s, &SETTINGS))
            .map_err(|e| format!("저장한 출력 설정을 확인할 수 없습니다. ({e})"))?;
        if read.as_deref() != Some(&text) {
            return Err("저장 후 다시 읽은 출력 설정이 일치하지 않습니다.".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert!(decode_saved(Some("")).unwrap().is_none());
        assert!(decode_saved(Some("{}")).is_err());
        let settings = Settings {
            bypass: true,
            ..Default::default()
        };
        let text = serde_json::to_string(&settings).unwrap();
        assert!(decode_saved(Some(&text)).unwrap().unwrap().bypass);
    }

    #[test]
    fn stale_or_unregistered_target_cannot_be_selected_by_save() {
        let mut target = Endpoint {
            id: "device-a".into(),
            bound: false,
            saved: Ok(None),
        };
        assert!(check_target("device-a", &target).is_err());
        target.bound = true;
        assert!(check_target("device-b", &target).is_err());
        assert!(check_target("device-a", &target).is_ok());
    }
}
