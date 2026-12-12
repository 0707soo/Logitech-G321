use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::{
    error::Error,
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

pub fn battery(device: &HidDevice) -> Result<u8> {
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
            return Ok(p);
        }
    }
    Err("수신기 연결됨. 유효한 응답이 없어 헤드셋 전원 및 배터리 상태를 확인할 수 없습니다.".into())
}

pub fn open_target(api: &HidApi) -> Result<HidDevice> {
    let mut matches = api.device_list().filter(|i| target(i));
    let info = matches
        .next()
        .ok_or("조건에 맞는 G321 수신기를 찾지 못했습니다.")?;
    if matches.next().is_some() {
        return Err("G321 수신기가 여러 개입니다.".into());
    }
    let device = api.open_path(info.path())?;
    if !target(&device.get_device_info()?) {
        return Err("열린 장치의 식별 정보가 변경되었습니다.".into());
    }
    Ok(device)
}
pub fn battery_status() -> String {
    let result = HidApi::new()
        .map_err(Into::into)
        .and_then(|api| open_target(&api))
        .and_then(|d| battery(&d));
    match result {
        Ok(p) => format!("헤드셋 연결됨   ·   배터리 {p}%"),
        Err(e) => format!("배터리 조회: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn collection_is_exact() {
        assert!(target_path(b"hid#VID_046D&PID_0B39&MI_03&COL02#instance"));
        for wrong in [
            "vid_046d&pid_c539&mi_03&col02",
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
}
