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
    /// Resolve the output property only after the endpoint identity was checked.
    /// Only an absent property may inherit the legacy EQ. A failed read, wrong
    /// type, malformed JSON, or unsupported version must preserve original audio.
    pub fn for_endpoint<E>(
        raw: Result<Option<&str>, E>,
        legacy_bypass: impl FnOnce() -> bool,
    ) -> Self {
        match raw {
            Ok(None) => Self {
                bypass: legacy_bypass(),
                ..Self::default()
            },
            Ok(Some(text)) => Self::decode(text).unwrap_or_else(|_| Self::passthrough()),
            Err(_) => Self::passthrough(),
        }
    }
    fn passthrough() -> Self {
        Self {
            version: 1,
            bands: Vec::new(),
            preamp: Preamp::Manual(0.),
            bypass: true,
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_absent_property_uses_the_legacy_switch() {
        for bypass in [true, false] {
            let s = Settings::for_endpoint(Ok::<_, ()>(None), || bypass);
            assert_eq!(s.bypass, bypass);
            assert_eq!(s.bands.len(), CLARITY.len());
        }
        let custom = r#"{"version":1,"bands":[],"preamp":{"Manual":-12},"bypass":false}"#;
        let saved = Settings::for_endpoint(Ok::<_, ()>(Some(custom)), || panic!());
        assert!(!saved.bypass);
        assert_eq!(saved.plan(48000).unwrap().preamp_db(), -12.);
    }

    #[test]
    fn damaged_or_unreadable_output_preserves_original_audio() {
        let too_large = " ".repeat(16385);
        let wrong_version = r#"{"version":2,"bands":[],"preamp":"Auto","bypass":false}"#;
        for value in [
            Err(()),
            Ok(Some("")),
            Ok(Some("{")),
            Ok(Some(wrong_version)),
            Ok(Some(too_large.as_str())),
        ] {
            let s = Settings::for_endpoint(value, || panic!());
            assert!(s.bypass);
            assert!(s.bands.is_empty());
            assert_eq!(s.plan(48000).unwrap().preamp_db(), 0.);
        }
    }
}
