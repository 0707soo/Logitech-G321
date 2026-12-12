//! Explicit, output-only UAC session. No service, user-writable handoff file,
//! elevated IPC, or automatic command at startup. The sole payload is a bounded
//! copy of the numeric v1 EQ and a fixed render ID + effect tag, never a path,
//! preset name, or serialized operation.
use super::endpoint::{Effect, Endpoint, valid_render};
use g321_settings::Settings;
use std::{
    fmt::Write,
    os::windows::{
        ffi::{OsStrExt, OsStringExt},
        fs::MetadataExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::{Path, PathBuf},
    ptr::null_mut,
    sync::mpsc::{self, Receiver},
};
use windows_sys::{
    Win32::{
        Foundation::*,
        Security::{Authorization::*, *},
        Storage::FileSystem::*,
        System::{
            Com::*,
            SystemServices::{ACCESS_ALLOWED_ACE_TYPE, ACCESS_DENIED_ACE_TYPE},
            Threading::*,
        },
        UI::{Shell::*, WindowsAndMessaging::SW_SHOWNORMAL},
    },
    core::w,
};

const MODE: &str = "--g321-output";
const INVALID: &str = "G321 출력 모드의 시작 정보가 올바르지 않습니다.";
const NOT_INSTALLED: &str = "출력 모드는 Program Files에 설치한 G321 Control에서만 열 수 있습니다.";
const MAX_BYTES: usize = 8192;

// Only this constructor can authorize the target of a write. In particular,
// merely running a portable copy as administrator cannot opt into this mode.
#[derive(Clone)]
pub struct Target {
    id: String,
    effect: Effect,
}

impl Target {
    pub fn matches(&self, ep: &Endpoint) -> bool {
        self.id.eq_ignore_ascii_case(ep.id()) && Some(self.effect) == ep.effect()
    }
}

impl Effect {
    fn tag(self) -> &'static str {
        match self {
            Self::Direct => "direct",
            Self::Legacy => "legacy",
            Self::Component => "component",
        }
    }

    fn parse(tag: &str) -> Result<Self, String> {
        [Self::Direct, Self::Legacy, Self::Component]
            .into_iter()
            .find(|effect| effect.tag() == tag)
            .ok_or_else(|| INVALID.into())
    }
}

pub fn testing() -> bool {
    std::env::var_os("G321_TEST_NO_PUBLISH").is_some_and(|v| v == "1")
}

fn parameters(id: &str, effect: Effect, initial: &Settings) -> Result<String, String> {
    if !valid_render(id) {
        return Err(INVALID.into());
    }
    initial.validate()?;
    let json = serde_json::to_vec(initial).map_err(|e| e.to_string())?;
    if json.len() > MAX_BYTES {
        return Err("출력 모드로 전달할 설정이 너무 큽니다.".into());
    }
    let mut args = format!("{MODE} {id} {} ", effect.tag());
    for byte in json {
        write!(&mut args, "{byte:02x}").expect("writing to String");
    }
    Ok(args)
}

fn decode(id: &str, payload: &str) -> Result<Settings, String> {
    if !valid_render(id)
        || payload.is_empty()
        || payload.len() > MAX_BYTES * 2
        || !payload.len().is_multiple_of(2)
        || !payload.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err(INVALID.into());
    }
    let data = (0..payload.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&payload[i..i + 2], 16).map_err(|_| INVALID))
        .collect::<Result<Vec<_>, _>>()?;
    Settings::decode(std::str::from_utf8(&data).map_err(|_| INVALID)?)
}

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

fn known_folder(id: &windows_sys::core::GUID) -> Option<PathBuf> {
    // Do not resolve a privileged binary from an environment variable.
    unsafe {
        let mut raw = null_mut();
        let result = SHGetKnownFolderPath(id, 0, null_mut(), &mut raw);
        if raw.is_null() {
            return None;
        }
        let mut len = 0;
        while *raw.add(len) != 0 {
            len += 1;
        }
        let path = std::ffi::OsString::from_wide(std::slice::from_raw_parts(raw, len));
        CoTaskMemFree(raw.cast());
        (result >= 0).then(|| PathBuf::from(path))
    }
}

fn changes_files(mask: u32) -> bool {
    mask & (GENERIC_WRITE
        | GENERIC_ALL
        | DELETE
        | WRITE_DAC
        | WRITE_OWNER
        | FILE_WRITE_DATA
        | FILE_APPEND_DATA
        | FILE_WRITE_ATTRIBUTES
        | FILE_WRITE_EA
        | FILE_DELETE_CHILD)
        != 0
}

unsafe fn trusted_acl(owner: PSID, acl: *mut ACL, installer: PSID) -> bool {
    let trusted = |sid: PSID| {
        !sid.is_null()
            && IsValidSid(sid) != 0
            && (IsWellKnownSid(sid, WinBuiltinAdministratorsSid) != 0
                || IsWellKnownSid(sid, WinLocalSystemSid) != 0
                || EqualSid(sid, installer) != 0)
    };
    if !trusted(owner) || acl.is_null() || IsValidAcl(acl) == 0 {
        return false;
    }
    for i in 0..u32::from((*acl).AceCount) {
        let mut ptr = null_mut();
        if GetAce(acl, i, &mut ptr) == 0 || ptr.is_null() {
            return false;
        }
        let header = &*ptr.cast::<ACE_HEADER>();
        if u32::from(header.AceFlags) & INHERIT_ONLY_ACE != 0
            || u32::from(header.AceType) == ACCESS_DENIED_ACE_TYPE
        {
            continue;
        }
        // Unsupported ACE layouts are not silently assumed safe.
        if u32::from(header.AceType) != ACCESS_ALLOWED_ACE_TYPE
            || usize::from(header.AceSize) < size_of::<ACCESS_ALLOWED_ACE>()
        {
            return false;
        }
        let ace = ptr.cast::<ACCESS_ALLOWED_ACE>();
        if changes_files((*ace).Mask) && !trusted((&raw mut (*ace).SidStart).cast()) {
            return false;
        }
    }
    true
}

fn protected(path: &Path) -> bool {
    if !std::fs::symlink_metadata(path)
        .is_ok_and(|meta| meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0)
    {
        return false;
    }
    unsafe {
        let mut owner = null_mut();
        let mut acl = null_mut();
        let mut descriptor = null_mut();
        let mut installer = null_mut();
        // Windows Modules Installer owns Program Files on standard installations.
        if ConvertStringSidToSidW(
            w!("S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464"),
            &mut installer,
        ) == 0
        {
            return false;
        }
        let result = GetNamedSecurityInfoW(
            wide(path).as_ptr(),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            &mut owner,
            null_mut(),
            &mut acl,
            null_mut(),
            &mut descriptor,
        );
        let ok = result == ERROR_SUCCESS && trusted_acl(owner, acl, installer);
        LocalFree(installer);
        if !descriptor.is_null() {
            LocalFree(descriptor);
        }
        ok
    }
}

// Registry data is compared, never followed. Only the independently resolved
// fixed tree is inspected, including all parent ACLs and reparse points.
pub fn direct_server(registered: &str) -> bool {
    let Some(root) = known_folder(&FOLDERID_ProgramFiles) else {
        return false;
    };
    let base = root.join("G321 Control");
    let dir = base.join("Direct");
    let dll = dir.join("g321_apo.dll");
    dll.as_os_str()
        .eq_ignore_ascii_case(std::ffi::OsStr::new(registered))
        && [&root, &base, &dir, &dll].into_iter().all(|p| protected(p))
        && dll.is_file()
}

// The existing Win10 INF uses DIRID 13, not the direct installation folder.
// Check the expected driver package layout without expanding untrusted input.
fn in_package(system: &Path, registered: &str) -> bool {
    let path = Path::new(registered);
    let Some(dir) = path.parent() else {
        return false;
    };
    let Some(name) = dir.file_name().and_then(|s| s.to_str()) else {
        return false;
    };
    let name = name.to_ascii_lowercase();
    let Some(hash) = name.strip_prefix("g321peq.inf_amd64_") else {
        return false;
    };
    if hash.is_empty() || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        return false;
    }
    let expected = system
        .join(r"DriverStore\FileRepository")
        .join(name)
        .join("g321_apo.dll");
    path.as_os_str().eq_ignore_ascii_case(expected.as_os_str())
}

pub fn packaged_server(registered: &str) -> bool {
    known_folder(&FOLDERID_System).is_some_and(|system| in_package(&system, registered))
}

fn installed_exe() -> Result<PathBuf, String> {
    let root = known_folder(&FOLDERID_ProgramFiles).ok_or(NOT_INSTALLED)?;
    let base = root.join("G321 Control");
    let app = base.join("App");
    let exe = app.join("g321-control-gui.exe");
    let running = std::env::current_exe().map_err(|_| NOT_INSTALLED)?;
    if !running.as_os_str().eq_ignore_ascii_case(exe.as_os_str())
        || ![root, base, app].iter().all(|p| protected(p))
        || !protected(&exe)
    {
        return Err(NOT_INSTALLED.into());
    }
    Ok(exe)
}

pub fn startup() -> Result<Option<(Target, Settings)>, String> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.is_empty() {
        return Ok(None);
    }
    let [flag, id, tag, payload] = args.as_slice() else {
        return Err(INVALID.into());
    };
    if flag != MODE || testing() {
        return Err(INVALID.into());
    }
    let id = id.to_str().ok_or(INVALID)?;
    let effect = Effect::parse(tag.to_str().ok_or(INVALID)?)?;
    let initial = decode(id, payload.to_str().ok_or(INVALID)?)?;
    installed_exe()?;
    if unsafe { IsUserAnAdmin() } == 0 {
        return Err("G321 출력 모드의 관리자 승인이 필요합니다.".into());
    }
    Ok(Some((
        Target {
            id: id.into(),
            effect,
        },
        initial,
    )))
}

fn launch(args: &str) -> Result<OwnedHandle, String> {
    let exe = installed_exe()?;
    let dir = wide(exe.parent().ok_or(NOT_INSTALLED)?);
    let file = wide(&exe);
    let args = super::wide(args);
    unsafe {
        let mut info = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
            lpVerb: w!("runas"),
            lpFile: file.as_ptr(),
            lpParameters: args.as_ptr(),
            lpDirectory: dir.as_ptr(),
            nShow: SW_SHOWNORMAL,
            ..Default::default()
        };
        if ShellExecuteExW(&mut info) == 0 || info.hProcess.is_null() {
            return Err(
                "출력 모드를 열지 못했거나 승인을 취소했습니다. 편집값은 유지됩니다.".into(),
            );
        }
        Ok(OwnedHandle::from_raw_handle(info.hProcess))
    }
}

pub enum Launch {
    Request(Receiver<Result<OwnedHandle, String>>),
    Active(OwnedHandle),
}

impl Launch {
    pub fn request(endpoint: &Endpoint, settings: &Settings) -> Result<Self, String> {
        if testing() || !endpoint.registered() {
            return Err(INVALID.into());
        }
        let args = parameters(endpoint.id(), endpoint.effect().ok_or(INVALID)?, settings)?;
        let expected = endpoint.clone();
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .spawn(move || unsafe {
                let init = CoInitializeEx(null_mut(), COINIT_APARTMENTTHREADED as u32);
                let result = if init >= 0 {
                    // Hotplug or unregistration during consent must not trigger UAC.
                    let result = super::endpoint::inspect().and_then(|now| {
                        if now.same_output(&expected) && now.registered() {
                            launch(&args)
                        } else {
                            Err("장치 연결이 변경되었습니다. 출력 모드를 열지 않았습니다.".into())
                        }
                    });
                    CoUninitialize();
                    result
                } else {
                    Err("출력 모드를 시작하지 못했습니다.".into())
                };
                let _ = tx.send(result);
            })
            .map_err(|e| e.to_string())?;
        Ok(Self::Request(rx))
    }

    // Nonblocking. Returning true means the independent output window closed.
    pub fn finished(&mut self) -> Result<bool, String> {
        if let Self::Request(rx) = self {
            match rx.try_recv() {
                Ok(result) => *self = Self::Active(result?),
                Err(mpsc::TryRecvError::Empty) => return Ok(false),
                Err(_) => return Err("출력 모드 시작에 실패했습니다.".into()),
            }
        }
        Ok(matches!(self, Self::Active(child) if unsafe {
            WaitForSingleObject(child.as_raw_handle(), 0) != WAIT_TIMEOUT
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_validated_eq_and_a_render_target_cross_the_boundary() {
        let id = "{0.0.0.00000000}.{d22c0b6a-cbaa-4e95-ab97-1132a464b491}";
        let settings = Settings::default();
        let args = parameters(id, Effect::Direct, &settings).unwrap();
        let tokens = args.split(' ').collect::<Vec<_>>();
        assert_eq!(tokens.len(), 4);
        assert_eq!(tokens[0], MODE);
        assert_eq!(tokens[1], id);
        assert_eq!(Effect::parse(tokens[2]).unwrap(), Effect::Direct);
        for effect in [Effect::Direct, Effect::Legacy, Effect::Component] {
            assert_eq!(Effect::parse(effect.tag()).unwrap(), effect);
        }
        for invalid in ["", "other", "direct ", "../direct", "--g321-output"] {
            assert!(Effect::parse(invalid).is_err());
        }
        let result = decode(id, tokens[3]).unwrap();
        assert_eq!(
            serde_json::to_value(result).unwrap(),
            serde_json::to_value(&settings).unwrap()
        );
        assert!(parameters("other", Effect::Direct, &settings).is_err());
        for invalid in ["", "f", "zz", "2f", "7b7d", "00", "../x"] {
            assert!(decode(id, invalid).is_err());
        }
        assert!(decode(id, &"00".repeat(MAX_BYTES + 1)).is_err());
    }

    #[test]
    fn direct_server_without_marker_cannot_pass_for_a_packaged_install() {
        let system = Path::new(r"C:\Windows\System32");
        let inf = r"C:\Windows\System32\DriverStore\FileRepository\g321peq.inf_amd64_1234ABcd\g321_apo.dll";
        assert!(in_package(system, inf));
        assert!(!in_package(
            system,
            r"C:\Program Files\G321 Control\Direct\g321_apo.dll"
        ));
        for wrong in [
            inf.replace("System32", "Other"),
            inf.replace("1234ABcd", ""),
            inf.replace("1234ABcd", "other"),
            inf.replace("g321peq", "another"),
            inf.replace("g321_apo.dll", r"..\g321_apo.dll"),
            inf.replace("g321_apo.dll", "other.dll"),
        ] {
            assert!(!in_package(system, &wrong));
        }
    }

    #[test]
    fn read_permissions_do_not_grant_install_write_access() {
        assert!(!changes_files(FILE_GENERIC_READ | FILE_GENERIC_EXECUTE));
        for mask in [
            WRITE_DAC,
            DELETE,
            FILE_DELETE_CHILD,
            FILE_ADD_FILE,
            GENERIC_ALL,
            GENERIC_WRITE,
        ] {
            assert!(changes_files(mask));
        }
    }
}
