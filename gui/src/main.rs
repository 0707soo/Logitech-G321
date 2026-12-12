#![windows_subsystem = "windows"]
// Win32 delivers all dialog/control calls on the owning UI thread.
#![allow(unsafe_op_in_unsafe_fn)]
mod endpoint;
mod graph;
mod presets;
use g321_peq::{Filter, Kind, MAX_FILTERS, Plan, Preamp};
use g321_settings::Settings;
use presets::Library;
use std::{
    cell::RefCell,
    path::PathBuf,
    ptr::{null, null_mut},
    sync::mpsc::{self, Receiver},
};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::InvalidateRect,
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        Controls::{DRAWITEMSTRUCT, Dialogs::*},
        HiDpi::*,
        WindowsAndMessaging::*,
    },
};
const READY: u32 = WM_APP + 1;
const KINDS: [Kind; 5] = [
    Kind::Peak,
    Kind::LowShelf,
    Kind::HighShelf,
    Kind::LowPass,
    Kind::HighPass,
];
const LABELS: [&str; 5] = [
    "피크 (Peak)",
    "로우 셸프",
    "하이 셸프",
    "로우 패스",
    "하이 패스",
];
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
unsafe fn text(h: HWND, id: i32, s: &str) {
    SetDlgItemTextW(h, id, wide(s).as_ptr());
}
unsafe fn read(h: HWND, id: i32) -> String {
    let n = GetWindowTextLengthW(GetDlgItem(h, id));
    let mut buf = vec![0; (n + 1) as usize];
    let n = GetDlgItemTextW(h, id, buf.as_mut_ptr(), buf.len() as i32);
    String::from_utf16_lossy(&buf[..n as usize])
}
unsafe fn send(h: HWND, id: i32, msg: u32, w: usize, l: isize) -> isize {
    SendDlgItemMessageW(h, id, msg, w, l)
}
unsafe fn check(h: HWND, id: i32, b: bool) {
    send(h, id, BM_SETCHECK, b as usize, 0);
}
unsafe fn checked(h: HWND, id: i32) -> bool {
    send(h, id, BM_GETCHECK, 0, 0) == 1
}
unsafe fn enable(h: HWND, id: i32, b: bool) {
    windows_sys::Win32::UI::Input::KeyboardAndMouse::EnableWindow(GetDlgItem(h, id), b as i32);
}
unsafe fn entries(h: HWND, id: i32, names: impl Iterator<Item = String>, sel: usize) {
    send(h, id, CB_RESETCONTENT, 0, 0);
    for n in names {
        send(h, id, CB_ADDSTRING, 0, wide(&n).as_ptr() as isize);
    }
    send(h, id, CB_SETCURSEL, sel, 0);
}
unsafe fn confirm(h: HWND, msg: &str) -> bool {
    MessageBoxW(
        h,
        wide(msg).as_ptr(),
        wide("G321 Control").as_ptr(),
        MB_YESNO | MB_DEFBUTTON2 | MB_ICONQUESTION,
    ) == IDYES
}

struct Health {
    battery: String,
    endpoint: Result<endpoint::Endpoint, String>,
}
struct Editor {
    lib: Library,
    selected: usize,
    plan: Plan,
    pending: Option<Receiver<Health>>,
}
impl Editor {
    unsafe fn render(&self, h: HWND) {
        let s = &self.lib.current;
        check(h, 207, s.bypass);
        check(h, 206, matches!(s.preamp, Preamp::Auto));
        let preamp_label = match s.preamp {
            Preamp::Auto => format!("{:.2}", self.plan.preamp_db()),
            Preamp::Manual(db) => db.to_string(),
        };
        text(h, 205, &preamp_label);
        enable(h, 205, matches!(s.preamp, Preamp::Manual(_)));
        entries(
            h,
            209,
            s.bands.iter().enumerate().map(|(i, f)| {
                format!(
                    "{}  ·  {} Hz{}",
                    i + 1,
                    f.hz,
                    if f.enabled { "" } else { "  (꺼짐)" }
                )
            }),
            self.selected,
        );
        for id in [209, 211, 212, 213, 214, 215, 216] {
            enable(h, id, !s.bands.is_empty());
        }
        enable(h, 210, s.bands.len() < MAX_FILTERS);
        if let Some(f) = s.bands.get(self.selected) {
            let k = KINDS
                .iter()
                .position(|x| std::mem::discriminant(x) == std::mem::discriminant(&f.kind))
                .unwrap_or(0);
            send(h, 213, CB_SETCURSEL, k, 0);
            check(h, 212, f.enabled);
            for (id, v) in [(214, f.hz), (215, f.gain_db), (216, f.q)] {
                text(h, id, &v.to_string());
            }
            enable(h, 215, k < 3);
        } else {
            for id in [214, 215, 216] {
                text(h, id, "");
            }
            check(h, 212, false);
        }
        InvalidateRect(GetDlgItem(h, 204), null(), 0);
    }
    unsafe fn draft(&self, h: HWND) -> Result<Settings, String> {
        let mut s = self.lib.current.clone();
        let num = |id| {
            read(h, id)
                .trim()
                .parse::<f64>()
                .map_err(|_| "숫자를 입력하세요.".to_owned())
        };
        s.preamp = if checked(h, 206) {
            Preamp::Auto
        } else {
            Preamp::Manual(num(205)?)
        };
        s.bypass = checked(h, 207);
        if let Some(f) = s.bands.get_mut(self.selected) {
            f.kind = *KINDS
                .get(send(h, 213, CB_GETCURSEL, 0, 0) as usize)
                .ok_or("필터 종류를 선택하세요.")?;
            f.enabled = checked(h, 212);
            f.hz = num(214)?;
            f.gain_db = num(215)?;
            f.q = num(216)?;
        }
        s.validate()?;
        Ok(s)
    }
    unsafe fn accept(&mut self, h: HWND, s: Settings) -> Result<(), String> {
        let plan = s.plan(48000).map_err(|e| e.to_string())?;
        let old = std::mem::replace(&mut self.lib.current, s);
        if let Err(e) = self.lib.save() {
            self.lib.current = old;
            return Err(e);
        }
        self.plan = plan;
        self.selected = self
            .selected
            .min(self.lib.current.bands.len().saturating_sub(1));
        self.render(h);
        text(h, 224, "편집 설정을 이 PC에 저장했습니다.");
        Ok(())
    }
    unsafe fn refresh(&mut self, h: HWND) {
        self.health(h);
        if self.pending.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        let hwnd = h as usize;
        std::thread::spawn(move || {
            let init = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            let endpoint = if init.is_ok() {
                let r = endpoint::inspect();
                unsafe { CoUninitialize() };
                r
            } else {
                Err("Core Audio 초기화 오류".into())
            };
            let _ = tx.send(Health {
                endpoint,
                battery: g321_control::battery_status(),
            });
            unsafe {
                PostMessageW(hwnd as HWND, READY, 0, 0);
            }
        });
    }
    unsafe fn health(&mut self, h: HWND) {
        if let Some(rx) = self.pending.as_ref()
            && let Ok(v) = rx.try_recv()
        {
            self.pending = None;
            text(h, 201, &v.battery);
            let bound = v.endpoint.as_ref().is_ok_and(|e| e.bound);
            enable(h, 225, bound);
            text(
                h,
                203,
                &match v.endpoint {
                    Ok(_) if bound => {
                        "G321 APO 등록됨 · 오디오 엔진 로드 및 실제 출력 미검증".into()
                    }
                    Ok(_) => "G321 재생 장치 · APO 미등록 · 실제 출력 EQ 미적용".into(),
                    Err(e) => format!("APO 상태 확인 불가 · {e}"),
                },
            );
        }
    }
    unsafe fn command(&mut self, h: HWND, id: i32, code: u32) -> Result<(), String> {
        match (id, code) {
            (202, 0) => self.refresh(h),
            (209, CBN_SELCHANGE) => {
                let next = send(h, 209, CB_GETCURSEL, 0, 0) as usize;
                match self.draft(h) {
                    Ok(s) => {
                        self.accept(h, s)?;
                        self.selected = next;
                        self.render(h);
                    }
                    Err(e) => {
                        send(h, 209, CB_SETCURSEL, self.selected, 0);
                        return Err(e);
                    }
                }
            }
            (213, CBN_SELCHANGE) => {
                enable(h, 215, send(h, 213, CB_GETCURSEL, 0, 0) < 3);
            }
            (206 | 207 | 208 | 212, 0) => {
                let s = self.draft(h)?;
                self.accept(h, s)?;
            }
            (210, 0) => {
                let mut s = self.draft(h)?;
                if s.bands.len() >= MAX_FILTERS {
                    return Err("필터는 최대 10개입니다.".into());
                }
                s.bands.push(Filter {
                    kind: Kind::Peak,
                    hz: 1000.,
                    gain_db: 0.,
                    q: 1.,
                    enabled: true,
                });
                self.accept(h, s)?;
                self.selected = self.lib.current.bands.len() - 1;
                self.render(h);
            }
            (211, 0) => {
                let mut s = self.draft(h)?;
                if self.selected < s.bands.len() {
                    s.bands.remove(self.selected);
                    self.accept(h, s)?;
                }
            }
            (218, 0) => {
                let name = read(h, 217);
                let s = self
                    .lib
                    .named
                    .get(name.trim())
                    .ok_or("저장된 프리셋을 선택하세요.")?
                    .clone();
                self.accept(h, s)?;
            }
            (219 | 220, 0) => {
                let name = read(h, 217).trim().to_owned();
                if name.is_empty() || name.chars().count() > 64 {
                    return Err("프리셋 이름은 1~64자로 입력하세요.".into());
                }
                if id == 219 {
                    let s = self.draft(h)?;
                    if self.lib.named.contains_key(&name)
                        && !confirm(h, "같은 이름의 프리셋을 덮어쓸까요?")
                    {
                        return Ok(());
                    }
                    let old = self.lib.named.insert(name.clone(), s.clone());
                    if let Err(e) = self.accept(h, s) {
                        self.lib.named.remove(&name);
                        if let Some(p) = old {
                            self.lib.named.insert(name, p);
                        }
                        return Err(e);
                    }
                } else {
                    if !self.lib.named.contains_key(&name) {
                        return Err("삭제할 프리셋을 선택하세요.".into());
                    }
                    if !confirm(h, "선택한 프리셋을 삭제할까요?") {
                        return Ok(());
                    }
                    let old = self.lib.named.remove(&name).unwrap();
                    if let Err(e) = self.lib.save() {
                        self.lib.named.insert(name, old);
                        return Err(e);
                    }
                }
                let sel = self.lib.named.keys().position(|s| s == &name).unwrap_or(0);
                entries(h, 217, self.lib.named.keys().cloned(), sel);
                text(
                    h,
                    224,
                    if id == 219 {
                        "프리셋 저장 완료"
                    } else {
                        "프리셋 삭제 완료"
                    },
                );
            }
            (221, 0) => {
                if let Some(path) = pick(h) {
                    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
                    let s = presets::import(
                        std::str::from_utf8(&bytes).map_err(|_| "UTF-8 텍스트가 필요합니다.")?,
                    )?;
                    self.accept(h, s)?;
                }
            }
            (222 | 223, 0) => {
                let mut s = Settings::default();
                if id == 223 {
                    s.bands.clear();
                    s.preamp = Preamp::Manual(0.);
                }
                self.accept(h, s)?;
            }
            (225, 0) => {
                let s = self.draft(h)?;
                self.accept(h, s)?;
                endpoint::publish(&self.lib.current)?;
                text(
                    h,
                    224,
                    "장치 설정 저장 완료 · APO 재초기화 후 로드 예정, 실제 출력 미검증",
                );
            }
            _ => {}
        }
        Ok(())
    }
}
unsafe fn pick(h: HWND) -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    let mut buf = [0u16; 32768];
    let filter = wide("AutoEQ 텍스트 (*.txt)\0*.txt\0모든 파일\0*.*\0");
    let mut of = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: h,
        lpstrFilter: filter.as_ptr(),
        lpstrFile: buf.as_mut_ptr(),
        nMaxFile: buf.len() as u32,
        Flags: OFN_FILEMUSTEXIST | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    if GetOpenFileNameW(&mut of) == 0 {
        return None;
    }
    Some(std::ffi::OsString::from_wide(&buf[..buf.iter().position(|v| *v == 0)?]).into())
}
unsafe extern "system" fn dialog(h: HWND, msg: u32, w: usize, l: isize) -> isize {
    if msg == WM_INITDIALOG {
        SetWindowLongPtrW(h, GWLP_USERDATA, l);
    }
    let state = GetWindowLongPtrW(h, GWLP_USERDATA) as *const RefCell<Editor>;
    if state.is_null() {
        return 0;
    }
    let Ok(mut editor) = (*state).try_borrow_mut() else {
        return 0;
    };
    match msg {
        WM_INITDIALOG => {
            entries(h, 213, LABELS.iter().map(|s| s.to_string()), 0);
            entries(h, 217, editor.lib.named.keys().cloned(), 0);
            editor.render(h);
            enable(h, 225, false);
            editor.refresh(h);
            SetTimer(h, 1, 120000, None);
            1
        }
        WM_TIMER => {
            if IsIconic(h) == 0 {
                editor.refresh(h);
            }
            1
        }
        READY => {
            editor.health(h);
            1
        }
        WM_DRAWITEM if w == 204 => {
            graph::draw(
                &*(l as *const DRAWITEMSTRUCT),
                &editor.plan,
                editor.lib.current.bypass,
            );
            1
        }
        WM_COMMAND if w & 65535 != IDCANCEL as usize => {
            if let Err(err) = editor.command(h, (w & 65535) as i32, (w >> 16) as u32) {
                if matches!(w & 65535, 206 | 207 | 212) {
                    let s = &editor.lib.current;
                    check(h, 206, matches!(s.preamp, Preamp::Auto));
                    check(h, 207, s.bypass);
                    check(
                        h,
                        212,
                        s.bands.get(editor.selected).is_some_and(|f| f.enabled),
                    );
                }
                text(h, 224, &err);
            }
            1
        }
        WM_CLOSE | WM_COMMAND => {
            KillTimer(h, 1);
            EndDialog(h, 0);
            1
        }
        _ => 0,
    }
}
fn main() {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_SYSTEM_AWARE);
        let init = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let result = Library::open().and_then(|lib| {
            let plan = lib.current.plan(48000).map_err(|e| e.to_string())?;
            let editor = RefCell::new(Editor {
                lib,
                selected: 0,
                plan,
                pending: None,
            });
            if DialogBoxParamW(
                GetModuleHandleW(null()),
                101usize as *const u16,
                null_mut(),
                Some(dialog),
                &editor as *const _ as isize,
            ) == -1
            {
                return Err(std::io::Error::last_os_error().to_string());
            }
            Ok(())
        });
        if init.is_ok() {
            CoUninitialize();
        }
        if let Err(e) = result {
            MessageBoxW(
                null_mut(),
                wide(&e).as_ptr(),
                wide("G321 Control").as_ptr(),
                MB_ICONERROR,
            );
        }
    }
}
