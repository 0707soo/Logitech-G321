use g321_peq::{Filter, Kind, Preamp};
use g321_settings::Settings;
#[cfg(windows)]
use std::os::windows::{ffi::OsStrExt, fs::OpenOptionsExt};
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::Path,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};
#[cfg(windows)]
use windows_sys::Win32::Storage::FileSystem::{
    MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
};

pub struct Library {
    pub current: Settings,
    pub saved: bool,
    pub named: BTreeMap<String, Settings>,
    pub portable: BTreeMap<String, Settings>,
    pub warnings: Vec<String>,
    folders: Vec<PathBuf>,
    dir: PathBuf,
    _lock: File,
}
impl Library {
    pub fn open() -> Result<Self, String> {
        let dir = PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or("LocalAppData 없음")?)
            .join("G321 Control");
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let mut opts = OpenOptions::new();
        #[cfg(windows)]
        opts.share_mode(0);
        let lock = opts
            .create(true)
            .truncate(false)
            .write(true)
            .open(dir.join("editor.lock"))
            .map_err(|e| format!("편집기를 열 수 없습니다. 다른 창을 확인하세요. {e}"))?;
        let (current, named, saved): (Settings, BTreeMap<String, Settings>, bool) =
            match fs::read(dir.join("presets.json")) {
                Ok(b) => {
                    let (current, named) = serde_json::from_slice(&b)
                        .map_err(|e| format!("프리셋 파일 오류: {e}"))?;
                    (current, named, true)
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    (Settings::default(), BTreeMap::new(), false)
                }
                Err(e) => return Err(e.to_string()),
            };
        current.validate()?;
        for s in named.values() {
            s.validate()?;
        }
        let user = dir.join("preset");
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let bundled = exe
            .parent()
            .ok_or("실행 파일 경로를 확인할 수 없습니다.")?
            .join("preset");
        let folders = if bundled == user {
            vec![user]
        } else {
            vec![bundled, user]
        };
        let mut library = Self {
            portable: BTreeMap::new(),
            warnings: Vec::new(),
            folders,
            current,
            named,
            saved,
            dir,
            _lock: lock,
        };
        library.refresh_portable()?;
        Ok(library)
    }
    pub fn folders(&self) -> &[PathBuf] {
        &self.folders
    }
    pub fn refresh_portable(&mut self) -> Result<Vec<String>, String> {
        let (presets, mut warnings) = scan_folders(&self.folders);
        // Offer a writable drop folder even when installed in Program Files.
        if let Some(user) = self.folders.last()
            && let Err(e) = fs::create_dir_all(user)
        {
            warnings.push(format!("{}: {e}", user.display()));
        }
        self.portable = presets;
        self.warnings = warnings.clone();
        Ok(warnings)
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
        publish(&temp, &to, true).map_err(|e| e.to_string())
    }
}

#[cfg(windows)]
fn publish(temp: &Path, to: &Path, replace: bool) -> std::io::Result<()> {
    let w = |p: &Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
    let flags = MOVEFILE_WRITE_THROUGH
        | if replace {
            MOVEFILE_REPLACE_EXISTING
        } else {
            0
        };
    if unsafe { MoveFileExW(w(temp).as_ptr(), w(to).as_ptr(), flags) } == 0 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(())
    }
}
#[cfg(not(windows))]
fn publish(temp: &Path, to: &Path, replace: bool) -> std::io::Result<()> {
    if replace {
        fs::rename(temp, to)
    } else {
        fs::hard_link(temp, to)?;
        let _ = fs::remove_file(temp);
        Ok(())
    }
}

pub fn load_json(path: &Path) -> Result<Settings, String> {
    let mut text = String::new();
    File::open(path)
        .map_err(|e| e.to_string())?
        .take(16_388)
        .read_to_string(&mut text)
        .map_err(|e| e.to_string())?;
    Settings::decode(text.strip_prefix('\u{feff}').unwrap_or(&text))
}

pub fn save_json(path: &Path, settings: &Settings) -> Result<(), String> {
    settings.validate()?;
    let bytes = serde_json::to_vec_pretty(settings).map_err(|e| e.to_string())?;
    static SERIAL: AtomicU64 = AtomicU64::new(0);
    let (temp, mut file) = loop {
        let path = path.with_file_name(format!(
            ".g321-preset-{}-{}.tmp",
            std::process::id(),
            SERIAL.fetch_add(1, Ordering::Relaxed)
        ));
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(f) => break (path, f),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.to_string()),
        }
    };
    let written = file.write_all(&bytes).and_then(|_| file.sync_all());
    drop(file);
    let result = written.and_then(|_| publish(&temp, path, false));
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result.map_err(|e| e.to_string())
}

// The canonical sources also ship as editable JSON. Stand-alone cargo builds do
// not have a package directory; use the same files as read-only defaults.
const SHIPPED: &[(&str, &str)] = &[
    ("Default", include_str!("../../preset/Default.json")),
    (
        "Presence + Treble",
        include_str!("../../preset/Presence + Treble.json"),
    ),
    ("Bass Boost", include_str!("../../preset/Bass Boost.json")),
    ("Talking", include_str!("../../preset/Talking.json")),
    ("Gaming", include_str!("../../preset/Gaming.json")),
];

fn scan_folders(folders: &[PathBuf]) -> (BTreeMap<String, Settings>, Vec<String>) {
    let mut found = BTreeMap::new();
    let mut warnings = Vec::new();
    for (i, dir) in folders.iter().enumerate() {
        let entries = match fs::read_dir(dir) {
            Ok(d) => d,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => {
                warnings.push(format!("{}: {e}", dir.display()));
                continue;
            }
        };
        let mut paths = Vec::new();
        for entry in entries {
            match entry {
                Ok(entry) => match entry.file_type() {
                    Ok(t) if t.is_file() => paths.push(entry.path()),
                    Ok(_) => (),
                    Err(e) => warnings.push(format!("{}: {e}", entry.path().display())),
                },
                Err(e) => warnings.push(format!("{}: {e}", dir.display())),
            }
        }
        paths.sort();
        for path in paths {
            if !path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
            {
                continue;
            }
            let Some(name) = path.file_stem().and_then(|s| s.to_str()) else {
                warnings.push(format!("{}: 파일 이름을 읽을 수 없습니다.", path.display()));
                continue;
            };
            // Namespace both roots: adding/removing a duplicate never renames another item.
            let key = format!(
                "{} / {name}",
                if i == 0 {
                    "실행 폴더"
                } else {
                    "사용자 폴더"
                }
            );
            if found.contains_key(&key) {
                warnings.push(format!("{}: 이름이 중복되어 건너뜁니다.", path.display()));
                continue;
            }
            match load_json(&path) {
                Ok(s) => {
                    found.insert(key, s);
                }
                Err(e) => warnings.push(format!("{}: {e}", path.display())),
            }
        }
    }
    if let Some(bundle_dir) = folders.first() {
        for &(name, json) in SHIPPED {
            let key = format!("실행 폴더 / {name}");
            if found.contains_key(&key) {
                continue;
            }
            // Do not silently replace a broken or inaccessible edited file.
            if fs::symlink_metadata(bundle_dir.join(format!("{name}.json")))
                .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
            {
                match Settings::decode(json) {
                    Ok(s) => {
                        found.insert(key, s);
                    }
                    Err(e) => warnings.push(format!("{name}: {e}")),
                }
            }
        }
    }
    (found, warnings)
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
    struct Temp(PathBuf);
    impl Temp {
        fn new() -> Self {
            static ID: AtomicU64 = AtomicU64::new(0);
            loop {
                let p = std::env::temp_dir().join(format!(
                    "g321-presets-test-{}-{}",
                    std::process::id(),
                    ID.fetch_add(1, Ordering::Relaxed)
                ));
                match fs::create_dir(&p) {
                    Ok(()) => return Self(p),
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                    Err(e) => panic!("{e}"),
                }
            }
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    #[test]
    fn shipped_files_validate_and_match_legacy_clarity() {
        let mut presets = BTreeMap::new();
        for &(name, json) in SHIPPED {
            let s = Settings::decode(json).unwrap();
            assert!(!s.bypass, "{name}");
            for rate in [44100, 48000, 96000] {
                s.plan(rate).unwrap();
            }
            assert!(presets.insert(name, s).is_none(), "{name}");
        }
        let basic = &presets["Default"];
        assert!(basic.bands.is_empty());
        assert!(matches!(basic.preamp, Preamp::Manual(db) if db == 0.0));
        for name in ["Bass Boost", "Talking", "Gaming"] {
            let s = &presets[name];
            assert_eq!(s.bands.len(), 5, "{name}");
            assert!(matches!(s.preamp, Preamp::Auto), "{name}");
        }
        assert_eq!(
            serde_json::to_value(&presets["Presence + Treble"]).unwrap(),
            serde_json::to_value(Settings::default()).unwrap()
        );
    }
    #[test]
    fn export_preserves_existing_and_roundtrips() {
        let t = Temp::new();
        let p = t.0.join("사용자.json");
        let settings = Settings {
            bypass: true,
            ..Settings::default()
        };
        save_json(&p, &settings).unwrap();
        assert!(save_json(&p, &Settings::default()).is_err());
        assert!(load_json(&p).unwrap().bypass);
        assert_eq!(fs::read_dir(&t.0).unwrap().count(), 1);
    }
    #[test]
    fn scan_is_stable_uses_valid_files_and_never_applies_them() {
        let t = Temp::new();
        let dirs = [t.0.join("bundle"), t.0.join("user")];
        for d in &dirs {
            fs::create_dir(d).unwrap();
        }
        let (defaults, warnings) = scan_folders(&dirs);
        assert_eq!(defaults.len(), SHIPPED.len());
        assert!(warnings.is_empty());
        fs::write(dirs[0].join("Presence + Treble.json"), "{}").unwrap();
        fs::write(dirs[1].join("Presence + Treble.JSON"), SHIPPED[1].1).unwrap();
        let (after, warnings) = scan_folders(&dirs);
        assert!(!after.contains_key("실행 폴더 / Presence + Treble"));
        assert!(after.contains_key("사용자 폴더 / Presence + Treble"));
        assert_eq!(warnings.len(), 1);
        fs::write(dirs[0].join("Presence + Treble.json"), SHIPPED[0].1).unwrap();
        let (after, _) = scan_folders(&dirs);
        assert!(after["실행 폴더 / Presence + Treble"].bands.is_empty());
        assert_eq!(after["사용자 폴더 / Presence + Treble"].bands.len(), 5);
        fs::remove_file(dirs[1].join("Presence + Treble.JSON")).unwrap();
        assert!(!scan_folders(&dirs).0.contains_key("사용자 폴더 / Presence + Treble"));
    }
    #[test]
    fn reads_powershell_utf8_bom_for_each_shipped_file() {
        let t = Temp::new();
        for &(name, json) in SHIPPED {
            let file = t.0.join(format!("{name}.json"));
            fs::write(&file, format!("\u{feff}{json}")).unwrap();
            let actual = serde_json::to_value(load_json(&file).unwrap()).unwrap();
            let expected = serde_json::to_value(Settings::decode(json).unwrap()).unwrap();
            assert_eq!(actual, expected, "{name}");
        }
    }
    #[test]
    fn import_rejects_invalid_versions_and_oversize_json() {
        let t = Temp::new();
        let p = t.0.join("invalid.json");
        fs::write(&p, SHIPPED[0].1.replace("\"version\": 1", "\"version\": 2")).unwrap();
        assert!(load_json(&p).is_err());
        fs::write(&p, format!("{}{}", " ".repeat(17_000), SHIPPED[0].1)).unwrap();
        assert!(load_json(&p).is_err());
    }
    #[test]
    fn autoeq() {
        let s = import("Preamp: -5 dB\nFilter 1: ON PK Fc 250 Hz Gain -3 dB Q 0.9").unwrap();
        assert_eq!(s.bands[0].hz, 250.);
        assert!(import("GraphicEQ: 20 0").is_err());
        assert!(import(&"Filter 1: ON PK Fc 250 Hz Gain -3 dB Q 0.9\n".repeat(11)).is_err());
    }
}
