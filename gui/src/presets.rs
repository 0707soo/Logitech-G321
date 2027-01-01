use g321_peq::{Filter, Kind, MAX_FILTERS, Preamp};
use g321_settings::Settings;
#[cfg(windows)]
use std::os::windows::{ffi::OsStrExt, fs::OpenOptionsExt};
use std::{
    collections::{BTreeMap, BTreeSet},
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

const AUTOEQ_MAX_BYTES: usize = 64 * 1024;
const DATABASE: &str = "presets.json";
pub const RECOVERY_MESSAGE: &str =
    "presets.json을 온전히 읽지 못해 PC 저장을 잠갔습니다. 필요한 설정은 JSON으로 내보내세요.";

#[derive(Default)]
struct Database {
    current: Settings,
    named: BTreeMap<String, Settings>,
    saved: bool,
    read_only: bool,
}

fn valid_settings(value: serde_json::Value) -> Option<Settings> {
    let settings: Settings = serde_json::from_value(value).ok()?;
    settings.validate().ok()?;
    Some(settings)
}

fn load_database(path: &Path) -> Database {
    // A missing database is a first run. Anything unreadable or incomplete
    // must never be replaced by a new, empty database on the next save.
    let mut db = Database {
        read_only: true,
        ..Default::default()
    };
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            // GUI first run only. Leave the shared Settings / APO defaults intact.
            return Database {
                current: Settings {
                    bands: Vec::new(),
                    preamp: Preamp::Manual(0.),
                    ..Settings::default()
                },
                ..Database::default()
            };
        }
        Err(_) => return db,
    };
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes);
    let Ok(mut value) = serde_json::from_slice::<serde_json::Value>(bytes) else {
        return db;
    };
    if !value.is_array() {
        // A single portable preset may have been exported here by an older
        // version. Let the user export it elsewhere, without migrating it.
        if let Some(s) = valid_settings(value) {
            db.current = s;
        }
        return db;
    }
    let exact_pair = value.as_array().is_some_and(|a| a.len() == 2);
    if let Some(s) = value.get_mut(0).and_then(|v| valid_settings(v.take())) {
        db.current = s;
        db.saved = true;
    }
    if let Some(named) = value.get_mut(1).and_then(|v| v.as_object_mut()) {
        db.read_only = !db.saved || !exact_pair;
        for (name, v) in named {
            if let Some(s) = valid_settings(v.take()) {
                db.named.insert(name.clone(), s);
            } else {
                db.read_only = true;
            }
        }
    }
    db
}

pub struct Library {
    pub current: Settings,
    pub saved: bool,
    pub read_only: bool,
    pub named: BTreeMap<String, Settings>,
    pub portable: BTreeMap<String, Settings>,
    pub warnings: Vec<String>,
    folders: Vec<PathBuf>,
    dir: PathBuf,
    lock: Option<File>,
}
impl Library {
    pub fn open() -> Result<Self, String> {
        let dir = PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or("LocalAppData 없음")?)
            .join("G321 Control");
        Self::open_at(dir, Self::bundle()?)
    }
    fn bundle() -> Result<PathBuf, String> {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        Ok(exe
            .parent()
            .ok_or("실행 파일 경로를 확인할 수 없습니다.")?
            .join("preset"))
    }
    // The output-only process never opens the caller's data directory or
    // loads the profile store. Scans are confined to the installed bundle.
    pub fn open_output(initial: Settings) -> Result<Self, String> {
        Self::output_at(initial, Self::bundle()?)
    }
    fn output_at(initial: Settings, bundled: PathBuf) -> Result<Self, String> {
        initial.validate()?;
        let mut lib = Self {
            current: initial,
            saved: false,
            read_only: true,
            named: BTreeMap::new(),
            portable: BTreeMap::new(),
            warnings: Vec::new(),
            folders: vec![bundled],
            dir: PathBuf::new(),
            lock: None,
        };
        lib.refresh_portable()?;
        Ok(lib)
    }
    pub fn is_output(&self) -> bool {
        self.lock.is_none()
    }
    fn open_at(dir: PathBuf, bundled: PathBuf) -> Result<Self, String> {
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
        let db = load_database(&dir.join(DATABASE));
        let user = dir.join("preset");
        let folders = if bundled == user {
            vec![user]
        } else {
            vec![bundled, user]
        };
        let mut library = Self {
            portable: BTreeMap::new(),
            warnings: Vec::new(),
            folders,
            current: db.current,
            named: db.named,
            saved: db.saved,
            read_only: db.read_only,
            dir,
            lock: Some(lock),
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
        if !self.is_output()
            && let Some(user) = self.folders.last()
            && let Err(e) = fs::create_dir_all(user)
        {
            warnings.push(format!("{}: {e}", user.display()));
        }
        self.portable = presets;
        self.warnings = warnings.clone();
        Ok(warnings)
    }
    pub fn check_import(&self, path: &Path) -> Result<(), String> {
        #[cfg(windows)]
        if self.is_output() {
            use std::path::{Component, Prefix};
            let disk = |p: &Path| {
                matches!(p.components().next(), Some(Component::Prefix(prefix))
                if matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
            };
            if !disk(path) || !disk(&fs::canonicalize(path).map_err(|e| e.to_string())?) {
                return Err("출력 적용 창에서는 로컬 파일만 가져올 수 있습니다.".into());
            }
        }
        let meta = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
        if !meta.is_file() {
            return Err("파일 바로 가기나 폴더 대신 프리셋 파일을 선택하세요.".into());
        }
        Ok(())
    }
    pub fn export(&self, path: &Path, settings: &Settings) -> Result<(), String> {
        if self.is_output() {
            return Err("출력 적용 창에서는 파일을 내보낼 수 없습니다.".into());
        }
        // Match only our directory. Resolve .., short directory names and
        // junctions even on first run when the target file doesn't exist yet.
        let name = path
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or("파일 이름을 확인하세요.")?;
        let base = name
            .split(':')
            .next()
            .unwrap_or_default()
            .trim_end_matches([' ', '.']);
        if [DATABASE, "presets.tmp", "editor.lock"]
            .iter()
            .any(|n| base.eq_ignore_ascii_case(n))
        {
            let parent = path.parent().ok_or("내보낼 폴더를 확인하세요.")?;
            let parent = fs::canonicalize(parent).map_err(|e| e.to_string())?;
            let local = fs::canonicalize(&self.dir).map_err(|e| e.to_string())?;
            if parent.as_os_str().eq_ignore_ascii_case(local.as_os_str()) {
                return Err(
                    "프로그램이 사용하는 파일입니다. 다른 이름이나 폴더를 선택하세요.".into(),
                );
            }
        }
        save_json(path, settings)
    }
    pub fn save(&self) -> Result<(), String> {
        if self.read_only || self.is_output() {
            return Err(RECOVERY_MESSAGE.into());
        }
        let bytes =
            serde_json::to_vec_pretty(&(&self.current, &self.named)).map_err(|e| e.to_string())?;
        let temp = self.dir.join("presets.tmp");
        let to = self.dir.join(DATABASE);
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

fn save_json(path: &Path, settings: &Settings) -> Result<(), String> {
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
    let mut overrides = BTreeSet::new();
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
            // Windows resolves packaged filenames without regard to case.
            // Keep user-supplied names untouched, including the second root.
            let name = if i == 0
                && let Some(&(canonical, _)) =
                    SHIPPED.iter().find(|(n, _)| n.eq_ignore_ascii_case(name))
            {
                overrides.insert(canonical);
                canonical
            } else {
                name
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
            if overrides.contains(name) {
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
pub fn load_autoeq(path: &Path) -> Result<Settings, String> {
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|f| {
            f.take((AUTOEQ_MAX_BYTES + 1) as u64)
                .read_to_end(&mut bytes)
        })
        .map_err(|e| e.to_string())?;
    if bytes.len() > AUTOEQ_MAX_BYTES {
        return Err("AutoEQ 파일은 64 KiB 이하만 가져올 수 있습니다.".into());
    }
    import(std::str::from_utf8(&bytes).map_err(|_| "UTF-8 텍스트가 필요합니다.")?)
}
fn import(text: &str) -> Result<Settings, String> {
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
        let words: Vec<_> = line.split_whitespace().take(13).collect();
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
        if s.bands.len() >= MAX_FILTERS {
            return Err(format!("{}행: 필터는 최대 {MAX_FILTERS}개입니다.", i + 1));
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
        assert!(
            !scan_folders(&dirs)
                .0
                .contains_key("사용자 폴더 / Presence + Treble")
        );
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
        assert!(
            import(&"Filter 1: ON PK Fc 250 Hz Gain -3 dB Q 0.9\n".repeat(MAX_FILTERS + 1))
                .is_err()
        );
    }

    #[test]
    fn first_export_does_not_take_over_the_database() {
        let t = Temp::new();
        let local = t.0.join("local");
        let lib = Library::open_at(local.clone(), t.0.join("bundle")).unwrap();
        assert!(!lib.saved && !lib.read_only);
        assert_eq!(
            serde_json::to_value(&lib.current).unwrap(),
            serde_json::to_value(Settings::decode(SHIPPED[0].1).unwrap()).unwrap()
        );
        for name in [
            "presets.json",
            "PRESETS.JSON",
            "presets.json. ",
            "presets.tmp",
            "editor.lock",
        ] {
            assert!(
                lib.export(&local.join("preset").join("..").join(name), &lib.current)
                    .is_err()
            );
        }
        assert!(!local.join(DATABASE).exists());
        let backup = t.0.join(DATABASE);
        lib.export(&backup, &lib.current).unwrap();
        lib.save().unwrap();
        assert!(load_json(&backup).is_ok());
        let db = load_database(&local.join(DATABASE));
        assert!(db.saved && !db.read_only);
    }
    #[test]
    fn recover_valid_rows_without_replacing_damaged_database() {
        let t = Temp::new();
        let file = t.0.join(DATABASE);
        let good = Settings {
            bypass: true,
            ..Default::default()
        };
        let damaged = serde_json::json!([good, {"ok": good, "broken": {}}]).to_string();
        fs::write(&file, &damaged).unwrap();
        let lib = Library::open_at(t.0.clone(), t.0.join("bundle")).unwrap();
        assert!(lib.read_only && lib.current.bypass && lib.named["ok"].bypass);
        assert_eq!(lib.named.len(), 1);
        assert!(lib.save().is_err());
        lib.export(&t.0.join("recovered.json"), &lib.named["ok"])
            .unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), damaged);
        drop(lib);
        for (text, bypass) in [
            ("[".to_string(), false),
            (serde_json::to_string(&good).unwrap(), true),
            (serde_json::json!([{}, {"ok": good}]).to_string(), false),
        ] {
            fs::write(&file, &text).unwrap();
            let lib = Library::open_at(t.0.clone(), t.0.join("bundle")).unwrap();
            assert!(lib.read_only && !lib.saved);
            assert_eq!(lib.current.bypass, bypass);
            assert!(lib.save().is_err());
            assert_eq!(fs::read_to_string(&file).unwrap(), text);
        }
    }
    #[test]
    fn automatic_name_correction_only_applies_to_bundled_files() {
        let t = Temp::new();
        let dirs = [t.0.join("bundle"), t.0.join("user")];
        for d in &dirs {
            fs::create_dir(d).unwrap();
            fs::write(d.join("dEfAuLt.JSON"), SHIPPED[1].1).unwrap();
        }
        let (list, warnings) = scan_folders(&dirs);
        assert!(warnings.is_empty());
        assert_eq!(list["실행 폴더 / Default"].bands.len(), 5);
        assert!(list.contains_key("사용자 폴더 / dEfAuLt"));
        fs::write(dirs[0].join("dEfAuLt.JSON"), "{}").unwrap();
        assert!(!scan_folders(&dirs).0.contains_key("실행 폴더 / Default"));
    }
    #[test]
    fn autoeq_enforces_size_and_count_while_reading() {
        let t = Temp::new();
        let file = t.0.join("test.txt");
        let filter = "Filter 1: ON PK Fc 250 Hz Gain -3 dB Q 0.9\n";
        let full = format!(
            "{filter}#{}",
            " ".repeat(AUTOEQ_MAX_BYTES - filter.len() - 1)
        );
        fs::write(&file, &full).unwrap();
        assert_eq!(load_autoeq(&file).unwrap().bands.len(), 1);
        fs::write(&file, full + " ").unwrap();
        assert!(load_autoeq(&file).unwrap_err().contains("64 KiB"));
        let input = filter.repeat(MAX_FILTERS + 1) + "invalid\n";
        assert_eq!(
            import(&filter.repeat(MAX_FILTERS)).unwrap().bands.len(),
            MAX_FILTERS
        );
        assert!(
            import(&input)
                .unwrap_err()
                .starts_with(&format!("{}행", MAX_FILTERS + 1))
        );
    }

    #[test]
    fn output_only_never_creates_a_profile_or_writes_to_disk() {
        let t = Temp::new();
        let initial = Settings {
            bypass: true,
            ..Settings::default()
        };
        let mut lib = Library::output_at(initial, t.0.join("missing")).unwrap();
        assert!(lib.is_output() && lib.read_only && !lib.saved);
        assert!(lib.current.bypass && lib.named.is_empty());
        assert_eq!(lib.folders.len(), 1);
        assert!(lib.check_import(&t.0).is_err());
        assert_eq!(lib.portable.len(), SHIPPED.len());
        lib.refresh_portable().unwrap();
        assert!(lib.save().is_err());
        assert!(lib.export(&t.0.join("backup.json"), &lib.current).is_err());
        assert_eq!(fs::read_dir(&t.0).unwrap().count(), 0);
    }
}
