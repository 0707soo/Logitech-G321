#![windows_subsystem = "windows"]
// Win32 delivers all dialog/control calls on the owning UI thread.
#![allow(unsafe_op_in_unsafe_fn)]
mod device_notice;
mod endpoint;
mod graph;
mod presets;
mod tray;
use g321_peq::{Filter, Kind, MAX_FILTERS, Plan, Preamp};
use g321_settings::Settings;
use presets::Library;
use std::{
    cell::{Cell, RefCell},
    path::{Path, PathBuf},
    ptr::{null, null_mut},
    sync::mpsc::{self, Receiver},
    time::{Duration, Instant},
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
const POLL: usize = 1;
const PREVIEW: usize = 2;
const RECONNECT: usize = 3;
const RETRY: usize = 4;
const POLL_READY: usize = 5;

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

// Tray callbacks (including the popup menu) and modal dialogs can pump
// messages recursively. Defer updates instead of borrowing the editor twice.
thread_local! {
    static TRAY: RefCell<tray::Tray> = RefCell::new(tray::Tray::default());
    static NEXT_ICON: Cell<Option<tray::Battery>> = const { Cell::new(None) };
    static DEVICE_CHANGED: Cell<bool> = const { Cell::new(false) };
}
unsafe fn update_icon(h: HWND, battery: tray::Battery) {
    NEXT_ICON.set(Some(battery));
    TRAY.with(|t| {
        if let Ok(mut tray) = t.try_borrow_mut()
            && let Some(icon) = NEXT_ICON.take()
        {
            tray.update(h, icon);
        }
    });
}

// All three sources (PC, file, endpoint) share the same validated v1 schema.
// Compare values rather than a preset name, which need not be unique.
fn same(a: &Settings, b: &Settings) -> bool {
    matches!(
        (serde_json::to_value(a), serde_json::to_value(b)),
        (Ok(x), Ok(y)) if x == y
    )
}

// Low/high-pass filters retain a dormant gain when the user switches back.
// The control can be newer than the debounced preview or another input can
// be temporarily invalid. Only fall back when the gain itself is invalid.
fn dormant_gain(raw: &str, previous: f64) -> f64 {
    raw.trim()
        .parse::<f64>()
        .ok()
        .filter(|v| (-12.0..=12.0).contains(v))
        .unwrap_or(previous)
}

#[test]
fn filter_switch_preserves_pending_gain() {
    assert_eq!(dormant_gain(" 9 ", -3.), 9.);
    for invalid in ["", "-", "NaN", "13"] {
        assert_eq!(dormant_gain(invalid, -3.), -3.);
    }
}

fn local_name(name: &str) -> String {
    format!("내 프리셋 / {name}")
}

fn imported_name(path: &Path, kind: &str) -> String {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    format!("{kind} / {stem}")
}

struct Health {
    battery: g321_control::Battery,
    endpoint: Result<endpoint::Endpoint, String>,
}
// Dropping a receiver would not cancel a worker blocked in the driver.
// Keep exactly one in flight. A stale worker can trigger one new scan,
// but its snapshot must never re-enable Save or restore an old percentage.
struct Pending {
    rx: Receiver<Health>,
    started: Instant,
    stale: bool,
    queued: bool,
    timed_out: bool,
}

impl Pending {
    fn expire(&mut self, elapsed: Duration) -> bool {
        if self.timed_out || elapsed < Duration::from_secs(5) {
            return false;
        }
        self.stale = true;
        self.timed_out = true;
        true
    }
}

#[test]
fn watchdog_expires_once_and_does_not_lose_a_queued_refresh() {
    let (_tx, rx) = mpsc::channel();
    let mut request = Pending {
        rx,
        started: Instant::now(),
        stale: false,
        queued: true,
        timed_out: false,
    };
    assert!(!request.expire(Duration::from_millis(4999)));
    assert!(!request.stale);
    assert!(request.expire(Duration::from_secs(5)));
    assert!(request.stale && request.timed_out && request.queued);
    assert!(!request.expire(Duration::from_secs(10)));
}

struct Editor {
    // lib.current and lib.named only change in explicit save operations.
    lib: Library,
    working: Settings,
    baseline: Settings,
    source: String,
    invalid: bool,
    selected: usize,
    plan: Plan,
    pending: Option<Pending>,
    endpoint: Option<Result<endpoint::Endpoint, String>>,
    notice: Option<device_notice::Registration>,
}
impl Editor {
    // Older PC saves contain the EQ but not its name. Never imply we know
    // which preset was loaded when more than one has identical values.
    fn initial_source(lib: &Library) -> String {
        if !lib.saved {
            return if lib.read_only {
                "복구 모드".into()
            } else {
                "내장 설정 / Presence + Treble".into()
            };
        }
        let mut names = lib
            .named
            .iter()
            .filter(|(_, s)| same(s, &lib.current))
            .map(|(n, _)| local_name(n))
            .chain(
                lib.portable
                    .iter()
                    .filter(|(_, s)| same(s, &lib.current))
                    .map(|(n, _)| n.clone()),
            );
        match (names.next(), names.next()) {
            (Some(name), None) => name,
            _ => "이 PC에 저장한 설정".into(),
        }
    }
    fn pc_matches(&self, s: &Settings) -> bool {
        self.lib.saved && same(s, &self.lib.current)
    }
    unsafe fn summary(&self, h: HWND) {
        let changed = self.invalid || !same(&self.working, &self.baseline);
        let marker = if self.invalid {
            "입력 확인 필요 · "
        } else if changed {
            "수정됨 · "
        } else {
            ""
        };
        text(h, 231, &format!("편집 중: {marker}{}", self.source));
        enable(h, 233, changed);
        let pc = if self.lib.read_only {
            "읽기 전용"
        } else if self.invalid {
            "입력 확인 필요"
        } else if self.pc_matches(&self.working) {
            "저장됨"
        } else {
            "저장 안 됨"
        };
        let output = match &self.endpoint {
            None => "확인 중",
            Some(Err(_)) => "확인 불가",
            Some(Ok(ep)) => match &ep.saved {
                Err(_) => "저장값 읽기 실패",
                Ok(None) => "저장값 없음",
                Ok(Some(_)) if self.invalid => "비교 대기",
                Ok(Some(s)) if same(s, &self.working) => "저장값과 일치",
                Ok(Some(_)) => "저장값과 다름",
            },
        };
        text(
            h,
            232,
            &format!("이 PC: {pc}     |     G321 출력: {output}"),
        );
    }
    unsafe fn filter_list(&self, h: HWND) {
        let s = &self.working;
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
    }
    unsafe fn render(&self, h: HWND) {
        let s = &self.working;
        check(h, 207, s.bypass);
        check(h, 230, !s.bypass);
        check(h, 206, matches!(s.preamp, Preamp::Auto));
        let preamp_label = match s.preamp {
            Preamp::Auto => format!("{:.2}", self.plan.preamp_db()),
            Preamp::Manual(db) => db.to_string(),
        };
        text(h, 205, &preamp_label);
        enable(h, 205, matches!(s.preamp, Preamp::Manual(_)));
        self.filter_list(h);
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
            send(h, 213, CB_SETCURSEL, usize::MAX, 0);
            check(h, 212, false);
        }
        self.summary(h);
        InvalidateRect(GetDlgItem(h, 204), null(), 0);
    }
    unsafe fn draft(&self, h: HWND) -> Result<Settings, String> {
        let mut s = self.working.clone();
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
        Ok(s)
    }
    fn set_working(&mut self, s: Settings) -> Result<(), String> {
        // Every draft originates from a validated v1 snapshot. Reuse the
        // validation plan for painting, including expensive automatic preamp.
        let plan = Plan::new(48000, &s.bands, s.preamp).map_err(|e| e.to_string())?;
        self.working = s;
        self.plan = plan;
        self.invalid = false;
        self.selected = self
            .selected
            .min(self.working.bands.len().saturating_sub(1));
        Ok(())
    }
    unsafe fn update_draft(&mut self, h: HWND) -> Result<(), String> {
        KillTimer(h, PREVIEW);
        let draft = self.draft(h).and_then(|s| self.set_working(s));
        self.invalid = draft.is_err();
        self.summary(h);
        draft?;
        // Do not rewrite active edit controls while the user types.
        if matches!(self.working.preamp, Preamp::Auto) {
            text(h, 205, &format!("{:.2}", self.plan.preamp_db()));
        }
        self.filter_list(h);
        InvalidateRect(GetDlgItem(h, 204), null(), 0);
        Ok(())
    }
    unsafe fn preview(&mut self, h: HWND) {
        match self.update_draft(h) {
            Ok(()) => text(
                h,
                224,
                "미리보기 중 · PC와 G321 출력에 자동으로 저장되지 않습니다.",
            ),
            Err(e) => text(h, 224, &format!("{e} 마지막 유효한 그래프를 표시합니다.")),
        }
    }
    unsafe fn can_discard(&self, h: HWND, closing: bool) -> bool {
        if let Ok(s) = self.draft(h)
            && (same(&s, &self.baseline) || self.pc_matches(&s))
        {
            return true;
        }
        if closing && (IsIconic(h) != 0 || IsWindowVisible(h) == 0) {
            ShowWindow(h, SW_RESTORE);
            SetForegroundWindow(h);
        }
        confirm(
            h,
            if closing {
                "이 PC에 저장하지 않은 변경 사항을 버리고 종료할까요?"
            } else {
                "저장하지 않은 변경 사항을 버리고 새 설정을 불러올까요?"
            },
        )
    }
    unsafe fn load(
        &mut self,
        h: HWND,
        s: Settings,
        source: String,
        named: Option<&str>,
    ) -> Result<bool, String> {
        if !self.can_discard(h, false) {
            return Ok(false);
        }
        KillTimer(h, PREVIEW);
        self.set_working(s)?;
        self.baseline = self.working.clone();
        self.source = source;
        self.selected = 0;
        self.render(h);
        text(h, 229, named.unwrap_or_default());
        text(
            h,
            224,
            if self.lib.read_only {
                presets::RECOVERY_MESSAGE
            } else {
                "편집기에 불러왔습니다. 새 이름으로 저장하면 내 프리셋이 추가됩니다."
            },
        );
        Ok(true)
    }
    fn save_pc(&mut self) -> Result<(), String> {
        let old = std::mem::replace(&mut self.lib.current, self.working.clone());
        if let Err(e) = self.lib.save() {
            self.lib.current = old;
            return Err(e);
        }
        self.lib.saved = true;
        Ok(())
    }
    fn preset_choices(&self) -> impl Iterator<Item = (bool, &String)> {
        self.lib
            .named
            .keys()
            .map(|n| (false, n))
            .chain(self.lib.portable.keys().map(|n| (true, n)))
    }
    unsafe fn preset_key(&self, h: HWND) -> Option<(bool, String)> {
        let index = send(h, 217, LB_GETCURSEL, 0, 0);
        if index < 0 {
            return None;
        }
        self.preset_choices()
            .nth(index as usize)
            .map(|(p, n)| (p, n.clone()))
    }
    unsafe fn preset_list(&self, h: HWND, selected: Option<(bool, String)>) {
        send(h, 217, LB_RESETCONTENT, 0, 0);
        let mut select = None;
        for (i, (portable, name)) in self.preset_choices().enumerate() {
            let section = if portable { "파일" } else { "내 프리셋" };
            send(
                h,
                217,
                LB_ADDSTRING,
                0,
                wide(&format!("{section} · {name}")).as_ptr() as isize,
            );
            if selected
                .as_ref()
                .is_some_and(|(p, n)| *p == portable && n == name)
            {
                select = Some(i);
            }
        }
        if let Some(index) = select {
            send(h, 217, LB_SETCURSEL, index, 0);
        }
        enable(h, 218, select.is_some());
        enable(
            h,
            220,
            !self.lib.read_only && select.is_some() && selected.as_ref().is_some_and(|(p, _)| !p),
        );
    }
    unsafe fn scan_presets(&mut self, h: HWND, report: bool) -> Result<(), String> {
        let selected = self.preset_key(h);
        let old = self.lib.portable.keys().cloned().collect::<Vec<_>>();
        let warnings = self.lib.refresh_portable()?;
        if report || self.lib.portable.keys().ne(old.iter()) {
            self.preset_list(h, selected);
        }
        if report {
            let folder = self
                .lib
                .folders()
                .last()
                .map(|p| p.display().to_string())
                .unwrap_or_default();
            let mut msg = format!(
                "파일 프리셋 {}개 · 사용자 폴더: {folder}",
                self.lib.portable.len()
            );
            if let Some(warning) = warnings.first() {
                msg = format!("일부 파일 제외: {warning}");
            }
            text(h, 224, &msg);
        }
        Ok(())
    }
    unsafe fn invalidate_device(&mut self, h: HWND) {
        if let Some(pending) = &mut self.pending {
            pending.stale = true;
        }
        self.endpoint = None;
        enable(h, 225, false);
        text(h, 201, "연결 상태 및 배터리 조회 중…");
        text(h, 203, "재생 장치 조회 중…");
        update_icon(h, tray::Battery::Unknown);
        self.summary(h);
    }
    unsafe fn unavailable(&mut self, h: HWND, reason: &str) {
        self.endpoint = Some(Err(reason.into()));
        enable(h, 225, false);
        text(h, 201, "배터리 확인 불가");
        text(
            h,
            203,
            &format!("재생 장치: {reason} · 이 PC에서 편집 가능"),
        );
        update_icon(h, tray::Battery::Unknown);
        self.summary(h);
    }
    unsafe fn refresh(&mut self, h: HWND) {
        if let Some(pending) = &mut self.pending {
            pending.queued = true;
            if pending.timed_out {
                self.unavailable(h, "장치 응답 지연 · 응답 후 다시 조회합니다.");
            }
            self.health(h);
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.pending = Some(Pending {
            rx,
            started: Instant::now(),
            stale: false,
            queued: false,
            timed_out: false,
        });
        // The timer also drains a reply if READY gets lost during a modal loop.
        SetTimer(h, POLL_READY, 250, None);
        let hwnd = h as usize;
        if std::thread::Builder::new()
            .spawn(move || {
                let init = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
                let endpoint = if init.is_ok() {
                    let r = endpoint::inspect();
                    unsafe { CoUninitialize() };
                    r
                } else {
                    Err("Core Audio 초기화 오류".into())
                };
                if tx
                    .send(Health {
                        endpoint,
                        battery: g321_control::read_battery(),
                    })
                    .is_ok()
                {
                    unsafe {
                        PostMessageW(hwnd as HWND, READY, 0, 0);
                    }
                }
            })
            .is_err()
        {
            self.pending = None;
            KillTimer(h, POLL_READY);
            self.unavailable(h, "조회 시작 실패");
        }
    }
    unsafe fn health(&mut self, h: HWND) {
        let Some(pending) = &mut self.pending else {
            KillTimer(h, POLL_READY);
            return;
        };
        let result = pending.rx.try_recv();
        let expired = pending.expire(pending.started.elapsed());
        if matches!(result, Err(mpsc::TryRecvError::Empty)) {
            if expired {
                self.unavailable(h, "조회 시간 초과");
            }
            return;
        }
        let stale = pending.stale;
        let queued = pending.queued;
        self.pending = None;
        KillTimer(h, POLL_READY);
        if expired {
            self.unavailable(h, "조회 시간 초과");
        }
        if queued {
            self.refresh(h);
        }
        if stale {
            return;
        }
        let Ok(v) = result else {
            self.unavailable(h, "조회 실패 · 상태를 새로 고치세요.");
            return;
        };
        text(h, 201, &v.battery.to_string());
        update_icon(h, tray::Battery::from(&v.battery));
        enable(h, 225, v.endpoint.as_ref().is_ok_and(|e| e.writable()));
        text(
            h,
            203,
            &match &v.endpoint {
                Ok(ep) => ep.status().to_owned(),
                Err(e) => format!("재생 장치: {e} · 이 PC에서 편집 가능"),
            },
        );
        self.endpoint = Some(v.endpoint);
        self.summary(h);
    }
    unsafe fn publish(&mut self, h: HWND) -> Result<(), String> {
        self.update_draft(h)?;
        let Some(Ok(ep)) = &mut self.endpoint else {
            return Err("G321 재생 장치를 먼저 확인하세요.".into());
        };
        if !ep.writable() {
            return Err(ep.status().into());
        }
        let overwrite_invalid = ep.saved.is_err();
        if overwrite_invalid
            && !confirm(
                h,
                "기존 G321 출력 설정의 형식이 올바르지 않습니다. 현재 편집값으로 덮어쓸까요?",
            )
        {
            return Ok(());
        }
        if DEVICE_CHANGED.get() {
            return Err("장치 연결이 바뀌었습니다. 상태 확인 후 다시 저장하세요.".into());
        }
        // A pre-write snapshot must not overwrite the verified result.
        if let Some(pending) = &mut self.pending {
            pending.stale = true;
            pending.queued = true;
        }
        match endpoint::publish_to(ep, &self.working, overwrite_invalid) {
            Ok(updated) => *ep = updated,
            Err(e) => {
                self.invalidate_device(h);
                self.refresh(h);
                return Err(e);
            }
        }
        self.summary(h);
        text(
            h,
            224,
            "G321 출력에 설정을 저장했습니다. 실제 소리에 반영됐는지는 확인할 수 없습니다.",
        );
        Ok(())
    }
    unsafe fn command(&mut self, h: HWND, id: i32, code: u32) -> Result<(), String> {
        match (id, code) {
            (202, 0) => self.refresh(h),
            (205 | 214 | 215 | 216, EN_CHANGE) => {
                // Coalesce rapid keystrokes. Explicit actions always read the
                // controls synchronously, even before this timer fires.
                enable(h, 233, true);
                SetTimer(h, PREVIEW, 100, None);
            }
            (209, CBN_SELCHANGE) => {
                let next = send(h, 209, CB_GETCURSEL, 0, 0) as usize;
                if let Err(e) = self.update_draft(h) {
                    send(h, 209, CB_SETCURSEL, self.selected, 0);
                    return Err(e);
                }
                if next < self.working.bands.len() {
                    self.selected = next;
                    self.render(h);
                }
            }
            (213, CBN_SELCHANGE) => {
                let has_gain = send(h, 213, CB_GETCURSEL, 0, 0) < 3;
                if !has_gain && let Some(f) = self.working.bands.get(self.selected) {
                    let gain = dormant_gain(&read(h, 215), f.gain_db);
                    text(h, 215, &gain.to_string());
                }
                enable(h, 215, has_gain);
                self.preview(h);
            }
            (206 | 207 | 230 | 212, 0) => {
                enable(h, 205, !checked(h, 206));
                self.preview(h);
            }
            (208, 0) => {
                self.update_draft(h)?;
                self.save_pc()?;
                self.summary(h);
                text(
                    h,
                    224,
                    "편집값을 이 PC에 저장했습니다. 프리셋 원본과 G321 출력은 변경하지 않았습니다.",
                );
            }
            (210 | 211, 0) => {
                let mut s = self.draft(h)?;
                if id == 210 {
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
                } else if self.selected < s.bands.len() {
                    s.bands.remove(self.selected);
                }
                self.set_working(s)?;
                KillTimer(h, PREVIEW);
                if id == 210 {
                    self.selected = self.working.bands.len() - 1;
                }
                self.render(h);
                text(
                    h,
                    224,
                    "필터를 편집했습니다. 저장된 설정은 바뀌지 않습니다.",
                );
            }
            (217, LBN_SELCHANGE) => {
                if let Some((portable, _)) = self.preset_key(h) {
                    enable(h, 218, true);
                    enable(h, 220, !portable && !self.lib.read_only);
                }
            }
            (218, 0) | (217, LBN_DBLCLK) => {
                let (portable, name) = self.preset_key(h).ok_or("불러올 프리셋을 선택하세요.")?;
                let map = if portable {
                    &self.lib.portable
                } else {
                    &self.lib.named
                };
                let s = map
                    .get(&name)
                    .ok_or("프리셋 목록을 다시 검색하세요.")?
                    .clone();
                if portable {
                    self.load(h, s, name, None)?;
                } else {
                    self.load(h, s, local_name(&name), Some(&name))?;
                }
            }
            (219, 0) => {
                let name = read(h, 229).trim().to_owned();
                if name.is_empty()
                    || name.chars().count() > 64
                    || name.chars().any(char::is_control)
                {
                    return Err("프리셋 이름은 1~64자로 입력하세요.".into());
                }
                self.update_draft(h)?;
                if self.lib.named.contains_key(&name)
                    && !confirm(h, &format!("내 프리셋 ‘{name}’을 덮어쓸까요?"))
                {
                    return Ok(());
                }
                let old = self.lib.named.insert(name.clone(), self.working.clone());
                if let Err(e) = self.save_pc() {
                    self.lib.named.remove(&name);
                    if let Some(p) = old {
                        self.lib.named.insert(name, p);
                    }
                    return Err(e);
                }
                self.baseline = self.working.clone();
                self.source = local_name(&name);
                text(h, 229, &name);
                self.preset_list(h, Some((false, name)));
                self.summary(h);
                text(h, 224, "내 프리셋과 이 PC의 편집값을 저장했습니다.");
            }
            (220, 0) => {
                let name = self
                    .preset_key(h)
                    .filter(|(p, _)| !p)
                    .ok_or("삭제할 내 프리셋을 선택하세요.")?
                    .1;
                if !confirm(h, &format!("내 프리셋 ‘{name}’을 삭제할까요?")) {
                    return Ok(());
                }
                let old = self
                    .lib
                    .named
                    .remove(&name)
                    .ok_or("프리셋 목록을 다시 확인하세요.")?;
                if let Err(e) = self.lib.save() {
                    self.lib.named.insert(name, old);
                    return Err(e);
                }
                if self.source == local_name(&name) {
                    self.source = format!("삭제한 프리셋 / {name}");
                }
                if read(h, 229).trim() == name {
                    text(h, 229, "");
                }
                self.preset_list(h, None);
                self.summary(h);
                text(h, 224, "프리셋 삭제 완료");
            }
            (221 | 226, 0) => {
                let json = id == 226;
                if let Some(path) = pick(h, json, false) {
                    let s = if json {
                        presets::load_json(&path)?
                    } else {
                        presets::load_autoeq(&path)?
                    };
                    let source = imported_name(&path, if json { "JSON" } else { "AutoEQ" });
                    if self.load(h, s, source, None)? {
                        self.preset_list(h, None);
                    }
                }
            }
            (227, 0) => {
                self.update_draft(h)?;
                if let Some(path) = pick(h, true, true) {
                    self.lib.export(&path, &self.working)?;
                    self.scan_presets(h, false)?;
                    text(h, 224, "편집값을 새 JSON 파일로 내보냈습니다.");
                }
            }
            (228, 0) => {
                self.scan_presets(h, true)?;
            }
            (222 | 223, 0) => {
                let name = if id == 222 {
                    "Presence + Treble"
                } else {
                    "Default"
                };
                let key = format!("실행 폴더 / {name}");
                let s = self
                    .lib
                    .portable
                    .get(&key)
                    .ok_or_else(|| {
                        format!(
                            "기본 프리셋 ‘{name}’을 불러올 수 없습니다. JSON 파일을 확인하세요."
                        )
                    })?
                    .clone();
                if self.load(h, s, key.clone(), None)? {
                    self.preset_list(h, Some((true, key)));
                }
            }
            (225, 0) => self.publish(h)?,
            (233, 0) => {
                KillTimer(h, PREVIEW);
                self.set_working(self.baseline.clone())?;
                self.render(h);
                text(
                    h,
                    224,
                    "불러왔을 때의 값으로 되돌렸습니다. 저장된 설정은 바뀌지 않습니다.",
                );
            }
            _ => {}
        }
        Ok(())
    }
}
unsafe fn pick(h: HWND, json: bool, save: bool) -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    let mut buf = [0u16; 32768];
    let filter = wide(if json {
        "프리셋 JSON (*.json)\0*.json\0"
    } else {
        "AutoEQ 텍스트 (*.txt)\0*.txt\0모든 파일\0*.*\0"
    });
    let ext = wide(if json { "json" } else { "txt" });
    let title = wide(if save {
        "새 JSON 파일로 내보내기"
    } else if json {
        "JSON 프리셋 가져오기"
    } else {
        "AutoEQ 텍스트 가져오기"
    });
    let mut of = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: h,
        lpstrTitle: title.as_ptr(),
        lpstrFilter: filter.as_ptr(),
        lpstrFile: buf.as_mut_ptr(),
        nMaxFile: buf.len() as u32,
        lpstrDefExt: ext.as_ptr(),
        Flags: OFN_NOCHANGEDIR | OFN_PATHMUSTEXIST | if save { 0 } else { OFN_FILEMUSTEXIST },
        ..Default::default()
    };
    let ok = if save {
        GetSaveFileNameW(&mut of)
    } else {
        GetOpenFileNameW(&mut of)
    };
    if ok == 0 {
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
    let handled = TRAY.with(|t| {
        let Ok(mut tray) = t.try_borrow_mut() else {
            return false;
        };
        let handled = tray.handle(h, msg, w, l);
        if let Some(icon) = NEXT_ICON.take() {
            tray.update(h, icon);
        }
        handled
    });
    if handled {
        return 1;
    }
    if msg == WM_DEVICECHANGE && device_notice::should_refresh(w, l) {
        // A modal dialog may own the editor borrow. Block writes immediately
        // and invalidate pending replies on the very next usable dispatch.
        DEVICE_CHANGED.set(true);
        enable(h, 225, false);
        SetTimer(h, RECONNECT, 500, None);
        SetTimer(h, RETRY, 2500, None);
    }
    let Ok(mut editor) = (*state).try_borrow_mut() else {
        // The worker watchdog polls any deferred READY result.
        return 0;
    };
    if DEVICE_CHANGED.replace(false) {
        editor.invalidate_device(h);
    }
    match msg {
        WM_INITDIALOG => {
            entries(h, 213, LABELS.iter().map(|s| s.to_string()), 0);
            let selected = editor
                .preset_choices()
                .find(|(portable, name)| {
                    if *portable {
                        editor.source == **name
                    } else {
                        editor.source == local_name(name)
                    }
                })
                .map(|(p, n)| (p, n.clone()));
            if let Some((false, name)) = &selected {
                text(h, 229, name);
            }
            editor.preset_list(h, selected);
            if editor.lib.read_only {
                for id in [208, 219, 220, 229] {
                    enable(h, id, false);
                }
                text(h, 224, presets::RECOVERY_MESSAGE);
            } else if let Some(w) = editor.lib.warnings.first() {
                text(h, 224, &format!("일부 프리셋 제외: {w}"));
            }
            editor.render(h);
            enable(h, 225, false);
            editor.notice = device_notice::Registration::new(h);
            update_icon(h, tray::Battery::Unknown);
            editor.refresh(h);
            SetTimer(h, POLL, 120000, None);
            1
        }
        WM_TIMER if w == POLL => {
            // Keep the tray battery current, even with the window hidden.
            editor.refresh(h);
            if IsIconic(h) == 0 && IsWindowVisible(h) != 0 {
                let _ = editor.scan_presets(h, false);
            }
            1
        }
        WM_TIMER if w == PREVIEW => {
            editor.preview(h);
            1
        }
        WM_TIMER if w == RECONNECT || w == RETRY => {
            KillTimer(h, w);
            editor.refresh(h);
            1
        }
        READY | WM_TIMER if msg == READY || w == POLL_READY => {
            editor.health(h);
            1
        }
        WM_DRAWITEM if w == 204 => {
            graph::draw(
                &*(l as *const DRAWITEMSTRUCT),
                &editor.plan,
                editor.working.bypass,
            );
            1
        }
        WM_COMMAND if w & 65535 != IDCANCEL as usize => {
            if let Err(err) = editor.command(h, (w & 65535) as i32, (w >> 16) as u32) {
                text(h, 224, &err);
            }
            1
        }
        WM_CLOSE | WM_COMMAND => {
            if editor.can_discard(h, true) {
                for timer in [POLL, PREVIEW, RECONNECT, RETRY, POLL_READY] {
                    KillTimer(h, timer);
                }
                editor.pending = None;
                editor.notice = None;
                EndDialog(h, 0);
            }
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
                working: lib.current.clone(),
                baseline: lib.current.clone(),
                source: Editor::initial_source(&lib),
                invalid: false,
                endpoint: None,
                notice: None,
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
