use g321_peq::{CLARITY, CLARITY_PREAMP, Filter, Plan, Preamp};
use serde::{Deserialize, Serialize};

pub const ENDPOINT_KEY: u128 = 0xd22c0b6a_cbaa_4e95_ab97_1132a464b491;
pub const SETTINGS_PID: u32 = 3;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Settings {
    pub version: u32,
    pub bands: Vec<Filter>,
    pub preamp: Preamp,
    pub bypass: bool,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            version: 1,
            bands: CLARITY.to_vec(),
            preamp: CLARITY_PREAMP,
            bypass: false,
        }
    }
}
impl Settings {
    pub fn validate(&self) -> Result<(), String> {
        if self.version != 1 {
            return Err("지원하지 않는 설정 버전입니다.".into());
        }
        Plan::new(48000, &self.bands, self.preamp)
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
    pub fn plan(&self, rate: u32) -> Result<Plan, g321_peq::Error> {
        let mut bands = self.bands.clone();
        for f in &mut bands {
            if f.hz >= rate as f64 / 2. {
                f.enabled = false;
            }
        }
        Plan::new(rate, &bands, self.preamp)
    }
    pub fn decode(text: &str) -> Result<Self, String> {
        if text.len() > 16384 {
            return Err("설정 데이터가 너무 큽니다.".into());
        }
        let data: Self = serde_json::from_str(text).map_err(|e| e.to_string())?;
        data.validate()?;
        Ok(data)
    }
}
