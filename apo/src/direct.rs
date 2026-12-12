//! Standalone EFX: query only the installed machine class, never HKCR, a
//! user-selected path, or an endpoint PID. No handles cross into APOProcess.
use super::{Identity, Observation};
use windows::{
    Win32::{
        Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS},
        System::Registry::*,
    },
    core::{GUID, Owned, w},
};

const MAX_BYTES: usize = 16_384;
type Checked<T> = std::result::Result<T, Observation>;
type Value = Option<(REG_VALUE_TYPE, Vec<u8>)>;

enum Field {
    Endpoint,
    Version,
    Settings,
}

#[derive(Clone)]
pub(super) enum Source {
    Machine,
    #[cfg(test)]
    Fixture(windows::core::HSTRING),
}
impl Source {
    pub(super) fn read(&self, expected: &Identity) -> Observation {
        self.open()
            .and_then(|key| snapshot(expected, |field| query(*key, field)))
            .map(Observation::Stored)
            .unwrap_or_else(|e| e)
    }

    fn open(&self) -> Checked<Owned<HKEY>> {
        let (root, path) = match self {
            Self::Machine => (
                HKEY_LOCAL_MACHINE,
                w!(r"SOFTWARE\Classes\CLSID\{D22C0B6A-CBAA-4E95-AB97-1132A464B491}"),
            ),
            #[cfg(test)]
            Self::Fixture(name) => (HKEY_CURRENT_USER, windows::core::PCWSTR(name.as_ptr())),
        };
        let mut key = HKEY::default();
        let status = unsafe {
            RegOpenKeyExW(
                root,
                path,
                None,
                KEY_QUERY_VALUE | KEY_WOW64_64KEY,
                &mut key,
            )
        };
        if status != ERROR_SUCCESS {
            return Err(Observation::Unreadable);
        }
        // RegOpenKeyExW transferred one handle; close it on every return path.
        Ok(unsafe { Owned::new(key) })
    }
}

fn query(key: HKEY, field: Field) -> Checked<Value> {
    let (name, capacity) = match field {
        Field::Endpoint => (w!("G321DirectEndpoint"), 78), // braced GUID plus NUL
        Field::Version => (w!("G321DirectSettingsVersion"), 4),
        Field::Settings => (w!("G321DirectSettings"), MAX_BYTES),
    };
    let mut data = vec![0u8; capacity];
    let mut count = capacity as u32;
    let mut kind = REG_VALUE_TYPE::default();
    // A single bounded raw read avoids size races and synthetic terminators.
    let status = unsafe {
        RegQueryValueExW(
            key,
            name,
            None,
            Some(&mut kind),
            Some(data.as_mut_ptr()),
            Some(&mut count),
        )
    };
    match status {
        ERROR_SUCCESS if count as usize <= capacity => {
            data.truncate(count as usize);
            Ok(Some((kind, data)))
        }
        ERROR_FILE_NOT_FOUND => Ok(None),
        _ => Err(Observation::Unreadable),
    }
}

fn text(value: Value) -> Checked<Option<String>> {
    let Some((kind, data)) = value else {
        return Ok(None);
    };
    if kind != REG_SZ || data.len() > MAX_BYTES || !data.len().is_multiple_of(2) {
        return Err(Observation::Unreadable);
    }
    let mut words: Vec<_> = data
        .as_chunks::<2>()
        .0
        .iter()
        .copied()
        .map(u16::from_le_bytes)
        .collect();
    if words.pop() != Some(0) || words.contains(&0) {
        return Err(Observation::Unreadable);
    }
    String::from_utf16(&words)
        .map(Some)
        .map_err(|_| Observation::Unreadable)
}

fn snapshot(
    expected: &Identity,
    read: impl Fn(Field) -> Checked<Value>,
) -> Checked<Option<String>> {
    // Binding::capture already verified the G321 parent and render instance.
    // Compare the whole braced GUID, not a partial device name or default output.
    let endpoint = expected
        .instance
        .strip_prefix(r"SWD\MMDEVAPI\{0.0.0.00000000}.")
        .ok_or(Observation::Gone)?;
    endpoint
        .strip_prefix('{')
        .and_then(|s| s.strip_suffix('}'))
        .and_then(|s| GUID::try_from(s).ok())
        .ok_or(Observation::Gone)?;
    let check = || {
        let marker = text(read(Field::Endpoint)?)?.ok_or(Observation::Unreadable)?;
        if !marker.eq_ignore_ascii_case(endpoint) {
            return Err(Observation::Gone);
        }
        if !matches!(read(Field::Version)?, Some((REG_DWORD, v)) if v == 1u32.to_le_bytes()) {
            return Err(Observation::Unreadable);
        }
        Ok(())
    };
    // Recheck both guards on the same handle before accepting the payload.
    check()?;
    let profile = read(Field::Settings);
    check()?;
    text(profile?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::live::{Binding, tests::check_live_updates};
    use std::sync::atomic::{AtomicBool, Ordering};
    use windows::core::{HSTRING, PCWSTR};

    const ENDPOINT: &str = "{CCE51093-305C-4A65-8FE9-6760301D3414}";
    const OTHER: &str = "{CA3AE125-01AD-4BD3-A31E-7843052AA025}";
    const PROFILE: &str = r#"{"version":1,"bands":[],"preamp":{"Manual":-6},"bypass":false}"#;
    fn sz(text: &str) -> Value {
        Some((
            REG_SZ,
            text.encode_utf16()
                .chain(Some(0))
                .flat_map(u16::to_le_bytes)
                .collect(),
        ))
    }
    fn version(n: u32) -> Value {
        Some((REG_DWORD, n.to_le_bytes().to_vec()))
    }
    fn identity() -> Identity {
        Identity {
            instance: format!(r"SWD\MMDEVAPI\{{0.0.0.00000000}}.{ENDPOINT}"),
            parent: r"{1}.USB\VID_046D&PID_0B39&MI_00\private".into(),
        }
    }

    #[test]
    fn bounded_utf16_only() {
        assert!(matches!(
            text(sz(&"a".repeat(MAX_BYTES / 2 - 1))),
            Ok(Some(_))
        ));
        for bad in [
            sz(&"a".repeat(MAX_BYTES / 2)),
            sz("a\0b"),
            sz("a\0"),
            Some((REG_SZ, vec![])),
            Some((REG_SZ, vec![65, 0])),
            Some((REG_SZ, vec![0])),
            Some((REG_SZ, vec![0, 0xd8, 0, 0])),
            Some((REG_BINARY, vec![65, 0, 0, 0])),
        ] {
            assert!(matches!(text(bad), Err(Observation::Unreadable)));
        }
    }

    #[test]
    fn requires_exact_binding_and_version_on_both_sides_of_read() {
        let id = identity();
        for (endpoint, schema) in [
            (None, version(1)),
            (sz(OTHER), version(1)),
            (sz(&ENDPOINT[1..37]), version(1)),
            (sz(ENDPOINT), None),
            (sz(ENDPOINT), version(2)),
            (sz(ENDPOINT), sz("1")),
            (sz(ENDPOINT), Some((REG_DWORD, vec![1]))),
        ] {
            for change_during_read in [false, true] {
                let read_profile = AtomicBool::new(false);
                let result = snapshot(&id, |field| {
                    let before = change_during_read && !read_profile.load(Ordering::Relaxed);
                    Ok(match field {
                        Field::Endpoint if before => sz(ENDPOINT),
                        Field::Version if before => version(1),
                        Field::Endpoint => endpoint.clone(),
                        Field::Version => schema.clone(),
                        Field::Settings => {
                            read_profile.store(true, Ordering::Relaxed);
                            sz(PROFILE)
                        }
                    })
                });
                assert!(result.is_err());
                assert_eq!(read_profile.load(Ordering::Relaxed), change_during_read);
            }
        }
    }

    // Reuse the real open/query/decode path on an isolated, volatile test
    // key. Never write to the class key or change any endpoint properties.
    struct TempKey(HSTRING);
    impl Drop for TempKey {
        fn drop(&mut self) {
            let result =
                unsafe { RegDeleteKeyExW(HKEY_CURRENT_USER, &self.0, KEY_WOW64_64KEY.0, None) };
            if !std::thread::panicking() {
                assert_eq!(result, ERROR_SUCCESS);
            }
        }
    }

    #[test]
    fn live_updates_use_only_the_bound_volatile_key() {
        let name = HSTRING::from(format!(
            r"Software\G321-APO-Test-{:?}",
            GUID::new().unwrap()
        ));
        let mut key = HKEY::default();
        let mut created = REG_CREATE_KEY_DISPOSITION::default();
        unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                &name,
                None,
                PCWSTR::null(),
                REG_OPTION_VOLATILE,
                KEY_SET_VALUE | KEY_WOW64_64KEY,
                None,
                &mut key,
                Some(&mut created),
            )
            .ok()
            .unwrap();
        }
        let key = unsafe { Owned::new(key) };
        assert_eq!(created, REG_CREATED_NEW_KEY);
        let _cleanup = TempKey(name.clone());
        let source = Source::Fixture(name);
        let put = |field: PCWSTR, value: Value| {
            let (kind, bytes) = value.unwrap();
            unsafe {
                RegSetValueExW(*key, field, None, kind, Some(&bytes))
                    .ok()
                    .unwrap()
            };
        };
        put(w!("G321DirectEndpoint"), sz(ENDPOINT));
        put(w!("G321DirectSettingsVersion"), version(1));
        assert!(matches!(
            source.read(&identity()),
            Observation::Stored(None)
        ));
        put(w!("G321DirectSettings"), sz(&"a".repeat(MAX_BYTES / 2)));
        assert!(matches!(source.read(&identity()), Observation::Unreadable));
        put(w!("G321DirectSettings"), sz(PROFILE));
        assert!(
            matches!(source.read(&identity()), Observation::Stored(Some(json)) if json == PROFILE)
        );
        let binding = Binding {
            source: Some(source),
            initial: Observation::Unreadable,
            identity: identity(),
            legacy_bypass: false,
        };
        check_live_updates(
            binding,
            |json| put(w!("G321DirectSettings"), sz(json)),
            || put(w!("G321DirectEndpoint"), sz(OTHER)),
        );
    }
}
