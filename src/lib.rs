use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::{
    error::Error,
    fmt,
    time::{Duration, Instant},
};

const VENDOR: u16 = 0x046d;
const PRODUCT: u16 = 0x0b39;
pub type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn target_path(path: &[u8]) -> bool {
    path.split(|&b| b == b'#')
        .nth(1)
        .is_some_and(|id| id.eq_ignore_ascii_case(b"vid_046d&pid_0b39&mi_03&col02"))
}

pub fn target(info: &DeviceInfo) -> bool {
    (
        info.vendor_id(),
        info.product_id(),
        info.interface_number(),
        info.usage_page(),
        info.usage(),
    ) == (VENDOR, PRODUCT, 3, 0xff00, 0x0212)
        && target_path(info.path().to_bytes())
}

fn percent(report: &[u8]) -> Option<u8> {
    (report.len() == 61 && report.starts_with(&[0x27, 0x2b, 0, 0x0b]))
        .then(|| report[14])
        .filter(|p| *p <= 100)
}

fn query(device: &HidDevice) -> Result<Option<u8>> {
    let mut request = [0; 67];
    request[..2].copy_from_slice(&[0x24, 0x2b]);
    device.send_feature_report(&request)?;
    let deadline = Instant::now() + Duration::from_millis(1000);
    let mut input = [0; 128];
    while Instant::now() < deadline {
        let remaining = deadline.saturating_duration_since(Instant::now());
        let n = device.read_timeout(&mut input, remaining.as_millis() as i32)?;
        if n == 0 {
            break;
        }
        if let Some(p) = percent(&input[..n]) {
            return Ok(Some(p));
        }
    }
    Ok(None)
}

pub fn battery(device: &HidDevice) -> Result<u8> {
    query(device)?.ok_or_else(|| {
        "수신기 연결됨. 유효한 응답이 없어 헤드셋 전원 및 배터리 상태를 확인할 수 없습니다.".into()
    })
}

fn find_target(api: &HidApi) -> Result<Option<HidDevice>> {
    let mut matches = api.device_list().filter(|i| target(i));
    let Some(info) = matches.next() else {
        // A visible receiver without its designated collection is not a disconnect.
        if api
            .device_list()
            .any(|i| (i.vendor_id(), i.product_id()) == (VENDOR, PRODUCT))
        {
            return Err("G321 배터리 인터페이스를 찾지 못했습니다.".into());
        }
        return Ok(None);
    };
    if matches.next().is_some() {
        return Err("G321 수신기가 여러 개입니다.".into());
    }
    let device = api.open_path(info.path())?;
    if !target(&device.get_device_info()?) {
        return Err("열린 장치의 식별 정보가 변경되었습니다.".into());
    }
    Ok(Some(device))
}

pub fn open_target(api: &HidApi) -> Result<HidDevice> {
    find_target(api)?.ok_or_else(|| "조건에 맞는 G321 수신기를 찾지 못했습니다.".into())
}

/// Only a validated reply carries a level. A timeout says nothing about power
/// or charging, and must never be rendered as 0% or as the previous reading.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Battery {
    Level(u8),
    Missing,
    NoResponse,
    Unavailable(String),
}

impl Battery {
    pub fn percent(&self) -> Option<u8> {
        match self {
            Self::Level(p) if *p <= 100 => Some(*p),
            _ => None,
        }
    }
}

impl fmt::Display for Battery {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Level(p) if *p <= 100 => write!(f, "헤드셋 연결됨 · 배터리 {p}%"),
            Self::Missing => f.write_str("수신기 연결 안 됨"),
            Self::NoResponse => f.write_str("수신기 연결됨 · 헤드셋 응답 없음"),
            _ => f.write_str("배터리 확인 불가"),
        }
    }
}

pub fn read_battery() -> Battery {
    let result = HidApi::new()
        .map_err(Into::into)
        .and_then(|api| find_target(&api));
    match result {
        Ok(None) => Battery::Missing,
        Ok(Some(device)) => match query(&device) {
            Ok(Some(p)) => Battery::Level(p),
            Ok(None) => Battery::NoResponse,
            Err(e) => Battery::Unavailable(e.to_string()),
        },
        Err(e) => Battery::Unavailable(e.to_string()),
    }
}

pub fn battery_status() -> String {
    read_battery().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn collection_is_exact() {
        assert!(target_path(b"hid#VID_046D&PID_0B39&MI_03&COL02#instance"));
        for wrong in [
            "vid_046d&pid_ffff&mi_03&col02",
            "vid_046d&pid_0b39&mi_03&col03",
            "vid_046d&pid_0b39&mi_00&col02",
            "vid_046d&pid_0b39&mi_03&col020",
        ] {
            assert!(!target_path(format!("hid#{wrong}#instance").as_bytes()));
        }
    }
    #[test]
    fn validate_input_before_using_percentage() {
        let mut report = [0; 61];
        report[..4].copy_from_slice(&[0x27, 0x2b, 0, 0x0b]);
        for p in [0, 63, 100, 101, 255] {
            report[14] = p;
            assert_eq!(percent(&report), (p <= 100).then_some(p));
        }
        report[14] = 10;
        assert_eq!(percent(&report[..14]), None);
        report[3] = 0;
        assert_eq!(percent(&report), None);
    }

    #[test]
    fn zero_is_distinct_from_unconfirmed_states() {
        assert_eq!(Battery::Level(0).percent(), Some(0));
        assert_eq!(Battery::Level(100).percent(), Some(100));
        assert!(Battery::Level(0).to_string().contains("0%"));
        for state in [
            Battery::Missing,
            Battery::NoResponse,
            Battery::Unavailable("조회 오류".into()),
            Battery::Level(101),
        ] {
            assert_eq!(state.percent(), None);
            assert!(!state.to_string().contains('%'));
        }
        assert_ne!(
            Battery::NoResponse.to_string(),
            Battery::Missing.to_string()
        );
    }
}
