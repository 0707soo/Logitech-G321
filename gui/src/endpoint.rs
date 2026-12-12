use g321_settings::{ENDPOINT_KEY, SETTINGS_PID, Settings};
use windows::{
    Win32::{
        Foundation::PROPERTYKEY,
        Media::Audio::*,
        System::{
            Com::{StructuredStorage::*, *},
            Variant::VT_LPWSTR,
        },
        UI::Shell::PropertiesSystem::IPropertyStore,
    },
    core::*,
};
use windows_sys::Win32::System::Registry::*;

pub struct Endpoint {
    pub id: String,
    pub bound: bool,
}
fn string(store: &IPropertyStore, key: PROPERTYKEY) -> Result<String> {
    unsafe {
        let mut v = store.GetValue(&key)?;
        let s = PropVariantToStringAlloc(&v);
        PropVariantClear(&mut v)?;
        let s = s?;
        let r = s.to_string();
        CoTaskMemFree(Some(s.0.cast()));
        Ok(r?)
    }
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
pub fn inspect() -> std::result::Result<Endpoint, String> {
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
            let parent = string(
                &store,
                PROPERTYKEY {
                    fmtid: GUID::from_u128(0xb3f8fa53_0004_438e_9003_51a46e139bfc),
                    pid: 2,
                },
            )
            .map_err(|e| e.to_string())?
            .to_ascii_uppercase();
            if !parent
                .strip_prefix(r"{1}.USB\VID_046D&PID_0B39&MI_00\")
                .is_some_and(|s| !s.is_empty() && !s.contains('\\'))
            {
                continue;
            }
            if found.is_some() {
                return Err("G321 재생 장치가 여러 개입니다.".into());
            }
            let raw = d.GetId().map_err(|e| e.to_string())?;
            let id = raw.to_string();
            CoTaskMemFree(Some(raw.0.cast()));
            let id = id.map_err(|e| e.to_string())?;
            let guid = id
                .strip_prefix("{0.0.0.00000000}.")
                .ok_or("재생 장치 ID 오류")?;
            let bound = registry_binding(guid)?;
            found = Some(Endpoint { id, bound });
        }
        found.ok_or_else(|| "활성 G321 재생 장치 없음".into())
    }
}
pub fn publish(settings: &Settings) -> std::result::Result<(), String> {
    let target = inspect()?;
    if !target.bound {
        return Err("APO 미등록 · 실제 출력 EQ 미적용".into());
    }
    let text = serde_json::to_string(settings).map_err(|e| e.to_string())?;
    unsafe { write(&target.id, &text).map_err(|e| format!("장치 설정 저장 실패 ({e})")) }
}
unsafe fn write(id: &str, text: &str) -> Result<()> {
    unsafe {
        let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let d = en.GetDevice(&HSTRING::from(id))?;
        let store = d.OpenPropertyStore(STGM_READWRITE)?;
        let key = PROPERTYKEY {
            fmtid: GUID::from_u128(ENDPOINT_KEY),
            pid: SETTINGS_PID,
        };
        let mut data = super::wide(text);
        // SetValue copies the borrowed string; it remains live through the call.
        let mut v = PROPVARIANT::default();
        let inner = &mut *v.Anonymous.Anonymous;
        inner.vt = VT_LPWSTR;
        inner.Anonymous.pwszVal = PWSTR(data.as_mut_ptr());
        store.SetValue(&key, &v)?;
        store.Commit()?;
        let read = d.OpenPropertyStore(STGM_READ)?;
        if string(&read, key)? != text {
            return Err(windows::Win32::Foundation::E_FAIL.into());
        }
        Ok(())
    }
}
