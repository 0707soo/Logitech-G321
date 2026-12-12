use g321_peq::{Filter, Kind, Preamp};
use g321_settings::Settings;
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::Write,
    os::windows::{ffi::OsStrExt, fs::OpenOptionsExt},
    path::PathBuf,
};
use windows_sys::Win32::Storage::FileSystem::{
    MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
};

pub struct Library {
    pub current: Settings,
    pub named: BTreeMap<String, Settings>,
    dir: PathBuf,
    _lock: File,
}
impl Library {
    pub fn open() -> Result<Self, String> {
        let dir = PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or("LocalAppData 없음")?)
            .join("G321 Control");
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .share_mode(0)
            .open(dir.join("editor.lock"))
            .map_err(|e| format!("편집기를 열 수 없습니다. 다른 창을 확인하세요. {e}"))?;
        let (current, named): (Settings, BTreeMap<String, Settings>) =
            match fs::read(dir.join("presets.json")) {
                Ok(b) => {
                    serde_json::from_slice(&b).map_err(|e| format!("프리셋 파일 오류: {e}"))?
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    (Settings::default(), BTreeMap::new())
                }
                Err(e) => return Err(e.to_string()),
            };
        current.validate()?;
        for s in named.values() {
            s.validate()?;
        }
        Ok(Self {
            current,
            named,
            dir,
            _lock: lock,
        })
    }
    pub fn save(&self) -> Result<(), String> {
        let bytes =
            serde_json::to_vec_pretty(&(&self.current, &self.named)).map_err(|e| e.to_string())?;
        let temp = self.dir.join("presets.tmp");
        let to = self.dir.join("presets.json");
        let mut f = File::create(&temp).map_err(|e| e.to_string())?;
        f.write_all(&bytes)
            .and_then(|_| f.sync_all())
            .map_err(|e| e.to_string())?;
        drop(f);
        let w = |p: &std::path::Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
        if unsafe {
            MoveFileExW(
                w(&temp).as_ptr(),
                w(&to).as_ptr(),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        } == 0
        {
            return Err(std::io::Error::last_os_error().to_string());
        }
        Ok(())
    }
}
pub fn import(text: &str) -> Result<Settings, String> {
    let mut s = Settings {
        bands: Vec::new(),
        preamp: Preamp::Manual(0.),
        ..Default::default()
    };
    for (i, line) in text.lines().enumerate() {
        let line = line
            .trim_start_matches('\u{feff}')
            .split('#')
            .next()
            .unwrap_or("")
            .trim();
        if line.is_empty() {
            continue;
        }
        let words: Vec<_> = line.split_whitespace().collect();
        let err = || {
            format!(
                "{}행: 지원하는 AutoEQ ParametricEQ 형식을 확인하세요.",
                i + 1
            )
        };
        if let ["Preamp:", db, "dB"] = words.as_slice() {
            s.preamp = Preamp::Manual(db.parse().map_err(|_| err())?);
            continue;
        }
        if words.len() < 9
            || words[0] != "Filter"
            || !words[1].ends_with(':')
            || words[4] != "Fc"
            || words[6] != "Hz"
        {
            return Err(err());
        }
        let enabled = match words[2] {
            "ON" => true,
            "OFF" => false,
            _ => return Err(err()),
        };
        let kind = match words[3] {
            "PK" => Kind::Peak,
            "LS" | "LSC" => Kind::LowShelf,
            "HS" | "HSC" => Kind::HighShelf,
            "LP" | "LPQ" => Kind::LowPass,
            "HP" | "HPQ" => Kind::HighPass,
            _ => return Err(err()),
        };
        let (gain, q) = match &words[7..] {
            ["Gain", g, "dB", "Q", q] => (*g, *q),
            ["Q", q] if matches!(kind, Kind::LowPass | Kind::HighPass) => ("0", *q),
            _ => return Err(err()),
        };
        s.bands.push(Filter {
            kind,
            enabled,
            hz: words[5].parse().map_err(|_| err())?,
            gain_db: gain.parse().map_err(|_| err())?,
            q: q.parse().map_err(|_| err())?,
        });
    }
    if s.bands.is_empty() {
        return Err("가져올 필터가 없습니다.".into());
    }
    s.validate()?;
    Ok(s)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn autoeq() {
        let s = import("Preamp: -5 dB\nFilter 1: ON PK Fc 250 Hz Gain -3 dB Q 0.9").unwrap();
        assert_eq!(s.bands[0].hz, 250.);
        assert!(import("GraphicEQ: 20 0").is_err());
        assert!(import(&"Filter 1: ON PK Fc 250 Hz Gain -3 dB Q 0.9\n".repeat(11)).is_err());
    }
}
