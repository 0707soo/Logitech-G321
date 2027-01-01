#![windows_subsystem = "windows"]
// Win32 delivers all dialog/control calls on the owning UI thread.
#![allow(unsafe_op_in_unsafe_fn)]
mod app_icon;
mod device_notice;
mod endpoint;
mod graph;
mod live_bridge;
mod output_session;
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
        Controls::{
            DRAWITEMSTRUCT, Dialogs::*, ICC_BAR_CLASSES, INITCOMMONCONTROLSEX, InitCommonControlsEx,
        },
        HiDpi::*,
        WindowsAndMessaging::*,
    },
};
const TBM_GETPOS: u32 = WM_USER; // commctrl.h: this alias is absent in windows-sys 0.61.
const READY: u32 = WM_APP + 1;
const POLL: usize = 1;
const PREVIEW: usize = 2;
const RECONNECT: usize = 3;
const RETRY: usize = 4;
const POLL_READY: usize = 5;
const OUTPUT: usize = 6;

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

fn valid_preset_name(name: &str) -> bool {
    !name.is_empty() && name.chars().count() <= 64 && !name.chars().any(char::is_control)
}

// A filename is only a suggestion for the editable name, never a save target.
fn suggested_name(path: &Path, typed: &str) -> String {
    if !typed.trim().is_empty() {
        return typed.to_owned();
    }
    path.file_stem()
        .and_then(|s| s.to_str())
        .map(str::trim)
        .filter(|s| valid_preset_name(s))
        .unwrap_or_default()
        .to_owned()
}

const EDIT_DELAY: Duration = Duration::from_millis(250);

// Owned by one opt-in session. A new connection never inherits its intents.
// Only explicit UI changes offer work. A timer can drain, never create, work.
#[derive(Default)]
struct LiveQueue {
    ready: bool,
    sending: Option<Settings>,
    next: Option<(Instant, Settings)>,
}

impl LiveQueue {
    fn offer(&mut self, at: Instant, settings: &Settings) {
        self.next = Some((at, settings.clone()));
    }

    fn begin(&mut self, now: Instant) -> Option<Settings> {
        if !self.ready || self.sending.is_some() || now < self.next.as_ref()?.0 {
            return None;
        }
        let (_, settings) = self.next.take()?;
        self.sending = Some(settings.clone());
        Some(settings)
    }

    fn complete(&mut self, stored: Option<&Settings>) -> Result<(), String> {
        let (Some(sent), Some(saved)) = (&self.sending, stored) else {
            return Err("출력 설정을 다시 확인할 수 없습니다.".into());
        };
        if !same(sent, saved) {
            return Err("다시 읽은 출력 설정이 요청한 값과 다릅니다.".into());
        }
        self.sending = None;
        if self.next.as_ref().is_some_and(|(_, s)| same(s, saved)) {
            self.next = None;
        }
        Ok(())
    }
}

struct Live {
    session: live_bridge::Session,
    queue: LiveQueue,
}

#[cfg(test)]
mod live_tests {
    use super::*;

    #[test]
    fn explicit_activation_only_then_latest_edit_after_quiet_time() {
        let now = Instant::now();
        let base = Settings::default();
        let edit = Settings {
            bypass: true,
            ..base.clone()
        };
        let mut queue = LiveQueue::default();
        assert!(queue.begin(now).is_none());
        queue.offer(now, &base);
        assert!(queue.begin(now).is_none()); // still waiting for approval
        queue.offer(now + EDIT_DELAY, &edit);
        queue.ready = true;
        assert!(
            queue
                .begin(now + EDIT_DELAY - Duration::from_millis(1))
                .is_none()
        );
        assert!(same(&queue.begin(now + EDIT_DELAY).unwrap(), &edit));
        queue.complete(Some(&edit)).unwrap();
        assert!(queue.begin(now + EDIT_DELAY).is_none());
    }

    #[test]
    fn restore_supersedes_queued_edit_and_preserves_in_flight_order() {
        let now = Instant::now();
        let original = Settings::default();
        let edit = Settings {
            bypass: true,
            ..original.clone()
        };
        let mut queue = LiveQueue {
            ready: true,
            ..Default::default()
        };
        queue.offer(now, &edit);
        assert!(same(&queue.begin(now).unwrap(), &edit));
        queue.offer(now + EDIT_DELAY, &edit);
        queue.offer(now, &original);
        assert!(queue.begin(now).is_none());
        queue.complete(Some(&edit)).unwrap();
        assert!(same(&queue.begin(now).unwrap(), &original));
        queue.offer(now, &original);
        queue.complete(Some(&original)).unwrap();
        assert!(queue.begin(now + EDIT_DELAY).is_none());
    }

    #[test]
    fn invalid_or_stale_work_cannot_replay_into_a_new_session() {
        let now = Instant::now();
        let base = Settings::default();
        let mut queue = LiveQueue {
            ready: true,
            ..Default::default()
        };
        queue.offer(now, &base);
        queue.next = None; // an incomplete edit replaces the previous valid draft
        assert!(queue.begin(now).is_none());
        assert!(queue.complete(Some(&base)).is_err()); // no request in flight
        queue.offer(now, &base);
        queue.begin(now).unwrap();
        queue.offer(now, &base);
        assert!(queue.complete(None).is_err());
        assert!(
            queue
                .complete(Some(&Settings {
                    bypass: true,
                    ..base
                }))
                .is_err()
        );
        assert!(queue.begin(now).is_none());
        let mut fresh = LiveQueue {
            ready: true,
            ..Default::default()
        };
        assert!(fresh.begin(now + EDIT_DELAY).is_none());
    }

    #[test]
    fn import_name_is_a_suggestion_not_a_replacement() {
        let file = Path::new("Talking.json");
        assert_eq!(suggested_name(file, ""), "Talking");
        assert_eq!(suggested_name(file, "내 설정"), "내 설정");
        assert_eq!(suggested_name(Path::new("bad\nname.json"), ""), "");
        assert_eq!(suggested_name(Path::new(&"a".repeat(65)), ""), "");
    }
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
    icons: app_icon::WindowIcons,
    // lib.current and lib.named only change in explicit save operations.
    lib: Library,
    working: Settings,
    baseline: Settings,
    source: String,
    invalid: bool,
    selected: usize,
    advanced: bool,
    plan: Plan,
    pending: Option<Pending>,
    endpoint: Option<Result<endpoint::Endpoint, String>>,
    notice: Option<device_notice::Registration>,
    target: Option<output_session::Target>,
    live: Option<Live>,
    edit_due: Option<Instant>,
    typed_name: bool,
    writing: Option<endpoint::PendingWrite>,
}
impl Editor {
    // Older PC saves contain the EQ but not its name. Never imply we know
    // which preset was loaded when more than one has identical values.
    fn initial_source(lib: &Library) -> String {
        if lib.is_output() {
            return "편집기에서 가져온 설정".into();
        }
        if !lib.saved {
            return if lib.read_only {
                "복구 모드".into()
            } else {
                "내장 설정 / Default".into()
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
        let pc = if self.lib.is_output() {
            "출력 전용 창"
        } else if self.lib.read_only {
            "읽기 전용"
        } else if self.invalid {
            "입력 확인 필요"
        } else if self.pc_matches(&self.working) {
            "저장됨"
        } else {
            "저장 안 됨"
        };
        let queue = self.live.as_ref().map(|live| &live.queue);
        let output = match &self.endpoint {
            _ if queue.is_some_and(|q| !q.ready) => "승인 대기",
            _ if queue.is_some_and(|q| q.sending.is_some()) => "적용 요청 중",
            _ if queue.is_some_and(|q| q.next.is_some()) => "적용 대기",
            _ if self.writing.as_ref().is_some_and(|w| !w.cancelled()) => "적용 요청 중",
            None => "확인 중",
            Some(Err(_)) => "확인 불가",
            Some(Ok(ep)) => ep.blocked().unwrap_or_else(|| match &ep.saved {
                Err(_) => "저장값 읽기 실패",
                Ok(None) => "저장값 없음",
                Ok(Some(_)) if self.invalid => "비교 대기",
                Ok(Some(s)) if same(s, &self.working) => "저장값과 일치",
                Ok(Some(_)) => "저장값과 다름",
            }),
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
        graph::layout(h, s, self.advanced, self.selected);
        self.summary(h);
        InvalidateRect(GetDlgItem(h, 204), null(), 0);
    }
    unsafe fn slider(&mut self, h: HWND, slot: usize) -> Result<(), String> {
        if self.advanced {
            return Ok(());
        }
        let pos = send(h, graph::FIRST_SLIDER + slot as i32, TBM_GETPOS, 0, 0);
        let mut next = self.working.clone();
        let Some(index) = graph::adjust(
            &mut next,
            graph::page_start(&self.working, self.selected) + slot,
            pos,
        ) else {
            return Ok(());
        };
        let new_bands = self.working.bands.is_empty();
        self.set_working(next)?;
        // Populate the hidden advanced controls on first edit, so saving,
        // exporting and switching views all use this exact same draft.
        if new_bands || self.selected != index {
            self.selected = index;
            self.render(h);
        } else {
            let f = &self.working.bands[index];
            graph::update_level(h, slot, f);
            text(h, 215, &f.gain_db.to_string());
            if matches!(self.working.preamp, Preamp::Auto) {
                text(h, 205, &format!("{:.2}", self.plan.preamp_db()));
            }
            self.summary(h);
            InvalidateRect(GetDlgItem(h, 204), null(), 0);
        }
        if !self.queue_live(h, Instant::now() + EDIT_DELAY) {
            text(
                h,
                224,
                "미리보기 중 · EQ를 조절했습니다. 이 PC에는 자동으로 저장되지 않습니다.",
            );
        }
        Ok(())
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
        let due = self.edit_due.take();
        let draft = self.draft(h).and_then(|s| self.set_working(s));
        self.invalid = draft.is_err();
        self.summary(h);
        draft?;
        if let Some(at) = due {
            self.queue_live(h, at);
        }
        // Do not rewrite active edit controls while the user types.
        if matches!(self.working.preamp, Preamp::Auto) {
            text(h, 205, &format!("{:.2}", self.plan.preamp_db()));
        }
        self.filter_list(h);
        InvalidateRect(GetDlgItem(h, 204), null(), 0);
        Ok(())
    }
    unsafe fn preview(&mut self, h: HWND) {
        if self.edit_due.is_none() {
            KillTimer(h, PREVIEW);
            return;
        }
        match self.update_draft(h) {
            Ok(()) if self.live.is_none() => text(
                h,
                224,
                "미리보기 중 · PC와 G321 출력에 자동으로 저장되지 않습니다.",
            ),
            Ok(()) => {}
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
        self.edit_due = None;
        self.set_working(s)?;
        self.baseline = self.working.clone();
        self.source = source;
        self.selected = 0;
        self.render(h);
        self.typed_name = false;
        text(h, 229, named.unwrap_or_default());
        // Only explicit list selections and successful imports reach here.
        // Programmatic list updates and startup never request application.
        self.apply_loaded(h);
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
    fn active_key(&self) -> Option<(bool, String)> {
        self.preset_choices()
            .find(|(portable, name)| {
                if *portable {
                    self.source == **name
                } else {
                    self.source == local_name(name)
                }
            })
            .map(|(p, n)| (p, n.clone()))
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
            let label = if portable {
                name.strip_prefix("실행 폴더 / ").unwrap_or(name).to_owned()
            } else {
                format!("내 프리셋 · {name}")
            };
            send(h, 217, LB_ADDSTRING, 0, wide(&label).as_ptr() as isize);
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
            let mut msg = format!("파일 프리셋 {}개 · 폴더: {folder}", self.lib.portable.len());
            if let Some(warning) = warnings.first() {
                msg = format!("일부 파일 제외: {warning}");
            }
            text(h, 224, &msg);
        }
        Ok(())
    }
    unsafe fn invalidate_device(&mut self, h: HWND) {
        self.stop_live(h, "장치 상태가 바뀌어 자동 적용을 중지했습니다. 다시 연결해도 자동으로 적용하지 않습니다.");
        if let Some(write) = &mut self.writing {
            write.cancel();
            text(
                h,
                224,
                "장치 상태가 바뀌어 적용 확인을 중단했습니다. 재연결 후 자동으로 적용하지 않습니다.",
            );
        }
        if let Some(pending) = &mut self.pending {
            pending.stale = true;
        }
        self.endpoint = None;
        enable(h, 225, false);
        text(h, 201, "연결 상태 및 배터리 조회 중…");
        text(h, 203, "재생 장치 조회 중…");
        if self.target.is_none() {
            update_icon(h, tray::Battery::Unknown);
        }
        self.summary(h);
    }
    unsafe fn unavailable(&mut self, h: HWND, reason: &str) {
        self.stop_live(
            h,
            "장치 상태를 확인할 수 없어 자동 적용을 중지했습니다. 편집값은 유지됩니다.",
        );
        if let Some(write) = &mut self.writing {
            write.cancel();
        }
        self.endpoint = Some(Err(reason.into()));
        enable(h, 225, false);
        text(h, 201, "배터리 확인 불가");
        text(
            h,
            203,
            &format!("재생 장치: {reason} · 이 PC에서 편집 가능"),
        );
        if self.target.is_none() {
            update_icon(h, tray::Battery::Unknown);
        }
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
        let output_only = self.target.is_some();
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
                        battery: if output_only {
                            g321_control::Battery::Unavailable(String::new())
                        } else {
                            g321_control::read_battery()
                        },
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
        if self.target.is_none() {
            text(h, 201, &v.battery.to_string());
            update_icon(h, tray::Battery::from(&v.battery));
        } else {
            text(
                h,
                201,
                "출력 모드 · 프리셋 선택 또는 가져오기 시 바로 적용 요청",
            );
        }
        let endpoint = v.endpoint.and_then(|ep| {
            if self.target.as_ref().is_some_and(|t| !t.matches(&ep)) {
                return Err(
                    "출력 모드를 연 장치 또는 효과 등록이 바뀌었습니다. 새로 확인하세요.".into(),
                );
            }
            Ok(ep)
        });
        // An in-flight write owns its own snapshot; never promote an old poll
        // over a successful readback. A disappearing endpoint cancels the queue.
        if let Some(write) = &mut self.writing {
            if endpoint.as_ref().is_ok_and(|ep| ep.writable()) {
                return;
            }
            write.cancel();
        }
        if let Some(live) = &self.live {
            if !endpoint
                .as_ref()
                .is_ok_and(|ep| live.session.matches(ep) && ep.saved.is_ok())
            {
                self.stop_live(
                    h,
                    "G321 연결 또는 출력 설정이 바뀌어 자동 적용을 중지했습니다. 편집값은 유지됩니다.",
                );
            } else if live.queue.sending.is_some() {
                return;
            }
        }
        match &endpoint {
            Ok(ep) if self.target.is_some() => text(h, 203, ep.status()),
            Err(e) => text(h, 203, &format!("재생 장치: {e} · 편집 가능")),
            _ => {}
        }
        self.endpoint = Some(endpoint);
        self.output_button(h);
        self.summary(h);
    }

    unsafe fn output_button(&self, h: HWND) {
        let label = match &self.live {
            Some(live) if !live.queue.ready => "승인 요청 취소",
            Some(_) => "자동 적용 중지",
            None if self.target.is_some() => "G321 출력에 적용",
            None => "실시간 적용 시작",
        };
        text(h, 225, label);
        let endpoint = self.endpoint.as_ref().and_then(|r| r.as_ref().ok());
        if self.target.is_none()
            && let Some(ep) = endpoint
        {
            let status = match &self.live {
                Some(live) if !live.queue.ready => {
                    "관리자 승인 대기 중 · 아직 설정을 보내지 않았습니다."
                }
                Some(_) => "실시간 적용 중 · 프리셋이나 EQ를 바꾸면 출력 설정에 반영합니다.",
                None if ep.registered() && ep.saved.is_err() => {
                    "기존 출력 설정을 읽을 수 없어 실시간 적용을 시작할 수 없습니다."
                }
                None if ep.registered() => {
                    "편집 전용 · 실시간 적용을 시작하면 Windows 승인 후 현재 편집값을 적용합니다."
                }
                None => ep.status(),
            };
            text(h, 203, status);
        }
        let available = endpoint.is_some_and(|ep| match &self.target {
            Some(t) => t.matches(ep) && ep.writable(),
            None => ep.registered() && ep.saved.is_ok(),
        });
        enable(
            h,
            225,
            self.live.is_some()
                || (available
                    && !DEVICE_CHANGED.get()
                    && self.writing.is_none()
                    && !output_session::testing()),
        );
    }

    // Incomplete numeric input supersedes the last unsent valid edit. A
    // synchronous draft read (e.g. switching bands) preserves its deadline.
    fn begin_edit(&mut self) {
        self.edit_due = Some(Instant::now() + EDIT_DELAY);
        if let Some(live) = &mut self.live {
            live.queue.next = None;
        }
    }

    unsafe fn queue_live(&mut self, h: HWND, at: Instant) -> bool {
        let Some(live) = &mut self.live else {
            return false;
        };
        if self.invalid || DEVICE_CHANGED.get() || IsIconic(h) != 0 || IsWindowVisible(h) == 0 {
            live.queue.next = None;
            return false;
        }
        live.queue.offer(at, &self.working);
        text(
            h,
            224,
            if live.queue.ready {
                "마지막으로 편집한 값을 G321 출력에 반영합니다."
            } else {
                "관리자 승인 후 현재 편집값을 적용합니다."
            },
        );
        self.summary(h);
        true
    }

    unsafe fn stop_live(&mut self, h: HWND, msg: &str) {
        if self.live.take().is_none() {
            return;
        }
        KillTimer(h, OUTPUT);
        self.output_button(h);
        self.summary(h);
        text(h, 224, msg);
    }

    // Each broker instance is bound to a single validated output. Never
    // promote a health poll taken before a readback over the newer settings.
    unsafe fn live_tick(&mut self, h: HWND) -> Result<(), String> {
        let Some(live) = &mut self.live else {
            return Ok(());
        };
        if DEVICE_CHANGED.get()
            || output_session::testing()
            || !self
                .endpoint
                .as_ref()
                .is_some_and(|r| r.as_ref().is_ok_and(|ep| live.session.matches(ep)))
        {
            return Err("G321 연결이 변경되었습니다.".into());
        }
        let mut changed = false;
        match live.session.poll() {
            Some(live_bridge::Event::Ready) => {
                live.queue.ready = true;
                changed = true;
                text(h, 224, "실시간 적용을 시작했습니다.");
            }
            Some(live_bridge::Event::Applied(ep)) => {
                if !live.session.matches(&ep) {
                    return Err("응답을 보낸 G321 출력이 달라졌습니다.".into());
                }
                live.queue
                    .complete(ep.saved.as_ref().ok().and_then(Option::as_ref))?;
                if let Some(pending) = &mut self.pending {
                    pending.stale = true;
                }
                changed = true;
                if live.queue.next.is_none()
                    && !self.invalid
                    && self.edit_due.is_none()
                    && ep
                        .saved
                        .as_ref()
                        .is_ok_and(|s| s.as_ref().is_some_and(|v| same(v, &self.working)))
                {
                    text(
                        h,
                        224,
                        "G321 출력 설정을 저장하고 다시 확인했습니다. 실제 소리는 재생해서 확인하세요.",
                    );
                }
                self.endpoint = Some(Ok(ep));
            }
            Some(live_bridge::Event::Ended(reason)) => return Err(reason),
            None => {}
        }
        if live.queue.next.is_some() && (IsIconic(h) != 0 || IsWindowVisible(h) == 0) {
            live.queue.next = None;
            changed = true;
            text(
                h,
                224,
                "최소화하여 아직 보내지 않은 적용 요청은 취소했습니다.",
            );
        }
        if let Some(next) = live.queue.begin(Instant::now()) {
            if self.invalid
                || self.edit_due.is_some()
                || !same(&next, &self.working)
                || DEVICE_CHANGED.get()
            {
                return Err("편집값이나 연결 상태가 바뀌었습니다.".into());
            }
            live.session.submit(next)?;
            if let Some(pending) = &mut self.pending {
                pending.stale = true;
            }
            changed = true;
            text(h, 224, "G321 출력 설정을 저장하고 확인하는 중입니다.");
        }
        if changed {
            self.output_button(h);
            self.summary(h);
        }
        Ok(())
    }

    /// Only explicit selections/imports call this, not launch, rescan or reconnect.
    unsafe fn apply_loaded(&mut self, h: HWND) {
        if self.target.is_none() || output_session::testing() {
            if !self.queue_live(h, Instant::now()) {
                text(
                    h,
                    224,
                    "편집기에 불러왔습니다. G321 출력에는 적용하지 않았습니다.",
                );
            }
            return;
        }
        if let Err(err) = self.apply_now(h, self.working.clone()) {
            text(h, 224, &format!("편집기에 불러왔습니다. {err}"));
        }
    }

    unsafe fn publish(&mut self, h: HWND) -> Result<(), String> {
        // Stopping must work even with unfinished numeric input.
        if let Some(live) = &self.live {
            let msg = if live.queue.ready {
                "자동 적용을 중지했습니다. 마지막 EQ는 유지됩니다."
            } else {
                "실시간 적용 요청을 취소했습니다."
            };
            self.stop_live(h, msg);
            if let Some(pending) = &mut self.pending {
                pending.stale = true;
            }
            self.refresh(h);
            return Ok(());
        }
        self.update_draft(h)?;
        if self.target.is_some() {
            return self.apply_now(h, self.working.clone());
        }
        let Some(Ok(ep)) = &self.endpoint else {
            return Err("G321 재생 장치를 먼저 확인하세요.".into());
        };
        if output_session::testing() || !ep.registered() || ep.saved.is_err() {
            return Err("G321 출력 상태를 확인한 뒤 다시 시도하세요.".into());
        }
        // The button and inline status identify exactly what starts. Do not
        // require an extra modal approval before Windows asks for elevation.
        if DEVICE_CHANGED.get() || IsIconic(h) != 0 || IsWindowVisible(h) == 0 {
            return Err("장치 또는 창 상태가 바뀌어 실시간 적용을 시작하지 않았습니다.".into());
        }
        let session = live_bridge::Session::request(ep)?;
        if SetTimer(h, OUTPUT, 50, None) == 0 {
            return Err("실시간 적용 상태를 확인할 수 없습니다.".into());
        }
        self.live = Some(Live {
            session,
            queue: LiveQueue::default(),
        });
        self.output_button(h);
        self.queue_live(h, Instant::now());
        Ok(())
    }

    unsafe fn apply_now(&mut self, h: HWND, settings: Settings) -> Result<(), String> {
        let (Some(target), Some(Ok(ep))) = (&self.target, &self.endpoint) else {
            return Err("출력을 확인한 후 적용 버튼을 누르세요.".into());
        };
        if !target.matches(ep)
            || !ep.writable()
            || DEVICE_CHANGED.get()
            || output_session::testing()
        {
            return Err("대상 장치와 쓰기 권한을 확인할 수 없어 적용하지 않았습니다.".into());
        }
        if let Some(write) = &mut self.writing {
            if write.cancelled() {
                return Err("이전 요청이 끝난 후 다시 적용하세요.".into());
            }
            // Keep only the latest explicit selection. A failed or invalidated
            // write drops it, so a future reconnect cannot apply it by surprise.
            write.next = Some(settings);
            text(
                h,
                224,
                "이전 요청이 끝나면 마지막으로 선택한 설정을 적용합니다.",
            );
            return Ok(());
        }
        let confirmed = ep.saved.is_err();
        if confirmed
            && !confirm(
                h,
                "기존 G321 출력 설정의 형식이 올바르지 않습니다. 이 설정으로 덮어쓸까요?",
            )
        {
            text(h, 224, "출력을 변경하지 않았습니다. 편집값은 유지됩니다.");
            return Ok(());
        }
        if DEVICE_CHANGED.get() {
            return Err("장치 연결이 변경되었습니다.".into());
        }
        if let Some(pending) = &mut self.pending {
            pending.stale = true;
        }
        self.writing = Some(endpoint::PendingWrite::start(
            target.clone(),
            ep.clone(),
            settings,
            confirmed,
        )?);
        self.output_button(h);
        self.summary(h);
        text(h, 224, "G321 출력 설정을 저장하고 다시 확인하는 중입니다.");
        SetTimer(h, OUTPUT, 60, None);
        Ok(())
    }

    unsafe fn output_tick(&mut self, h: HWND) {
        if self.live.is_some() {
            if let Err(err) = self.live_tick(h) {
                self.stop_live(
                    h,
                    &format!("{err} 자동 적용을 중지했습니다. 편집값은 유지됩니다."),
                );
                self.invalidate_device(h);
                self.refresh(h);
            }
            return;
        }
        let Some(write) = &mut self.writing else {
            KillTimer(h, OUTPUT);
            return;
        };
        let Some(result) = write.poll() else {
            if !write.cancelled() && write.expired() {
                write.cancel();
                self.endpoint = None;
                self.summary(h);
                text(
                    h,
                    224,
                    "출력 응답이 늦습니다. 저장 여부를 확인할 때까지 다음 요청을 중단합니다.",
                );
            }
            return;
        };
        KillTimer(h, OUTPUT);
        let cancelled = write.cancelled() || DEVICE_CHANGED.get();
        let next = write.next.take();
        self.writing = None;
        if let Some(pending) = &mut self.pending {
            pending.stale = true;
        }
        if cancelled {
            self.invalidate_device(h);
            self.refresh(h);
            return;
        }
        match result {
            Ok(ep) => {
                self.endpoint = Some(Ok(ep));
                self.output_button(h);
                self.summary(h);
                text(
                    h,
                    224,
                    "G321 출력 설정을 저장하고 다시 읽었습니다. 실제 소리 반영 여부는 확인할 수 없습니다.",
                );
                if let Some(settings) = next
                    && let Err(err) = self.apply_now(h, settings)
                {
                    text(h, 224, &err);
                }
            }
            Err(err) => {
                self.invalidate_device(h);
                self.refresh(h);
                text(h, 224, &format!("{err} 편집값은 유지됩니다."));
            }
        }
    }
    unsafe fn command(&mut self, h: HWND, id: i32, code: u32) -> Result<(), String> {
        if self.lib.is_output() && matches!(id, 208 | 219 | 220 | 227) {
            return Err("출력 전용 창에서는 개인 파일을 저장하거나 삭제할 수 없습니다.".into());
        }
        match (id, code) {
            (202, 0) => self.refresh(h),
            (229, EN_CHANGE) => self.typed_name = true,
            (205 | 214 | 215 | 216, EN_CHANGE) => {
                self.begin_edit();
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
                self.begin_edit();
                self.preview(h);
            }
            (206 | 207 | 230 | 212, 0) => {
                enable(h, 205, !checked(h, 206));
                self.begin_edit();
                self.preview(h);
            }
            (208, 0) => {
                self.update_draft(h)?;
                self.save_pc()?;
                self.summary(h);
                text(
                    h,
                    224,
                    "편집값을 이 PC에 저장했습니다. 프리셋 원본은 그대로입니다.",
                );
            }
            (210 | 211, 0) => {
                self.edit_due = None;
                if let Some(live) = &mut self.live {
                    live.queue.next = None;
                }
                let mut s = self.draft(h)?;
                if id == 210 {
                    if s.bands.len() >= MAX_FILTERS {
                        return Err(format!("필터는 최대 {MAX_FILTERS}개입니다."));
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
                if !self.queue_live(h, Instant::now() + EDIT_DELAY) {
                    text(
                        h,
                        224,
                        "필터를 편집했습니다. 저장된 설정은 바뀌지 않습니다.",
                    );
                }
            }
            (217, LBN_SELCHANGE) => {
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
                let loaded = if portable {
                    self.load(h, s, name, None)?
                } else {
                    self.load(h, s, local_name(&name), Some(&name))?
                };
                if loaded {
                    enable(h, 220, !portable && !self.lib.read_only);
                } else {
                    // Cancelling a discard prompt must not leave a different
                    // preset highlighted (or the wrong delete target).
                    let previous = self.active_key();
                    self.preset_list(h, previous);
                }
            }
            (219, 0) => {
                let name = read(h, 229).trim().to_owned();
                if !valid_preset_name(&name) {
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
                self.typed_name = false;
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
                    self.typed_name = false;
                    text(h, 229, "");
                }
                self.preset_list(h, None);
                self.summary(h);
                text(h, 224, "프리셋 삭제 완료");
            }
            (221 | 226, 0) => {
                let json = id == 226;
                if let Some(path) = pick(h, json, false) {
                    self.lib.check_import(&path)?;
                    let s = if json {
                        presets::load_json(&path)?
                    } else {
                        presets::load_autoeq(&path)?
                    };
                    let source = imported_name(&path, if json { "JSON" } else { "AutoEQ" });
                    let typed = if self.typed_name {
                        read(h, 229)
                    } else {
                        String::new()
                    };
                    let suggestion = suggested_name(&path, &typed);
                    if self.load(h, s, source, Some(&suggestion))? {
                        self.typed_name = !typed.trim().is_empty();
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
            (236 | 237, 0) if !self.advanced => {
                if let Some(index) = graph::page_selection(&self.working, self.selected, id == 237)
                {
                    self.selected = index;
                    self.render(h);
                }
            }
            (234, 0) => {
                if self.advanced {
                    self.update_draft(h)?;
                }
                self.advanced = !self.advanced;
                self.render(h);
            }
            (225, 0) => self.publish(h)?,
            (233, 0) => {
                KillTimer(h, PREVIEW);
                self.edit_due = None;
                self.set_working(self.baseline.clone())?;
                self.render(h);
                if !self.queue_live(h, Instant::now()) {
                    text(
                        h,
                        224,
                        "불러왔을 때의 값으로 되돌렸습니다. 저장된 설정은 바뀌지 않습니다.",
                    );
                }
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
        Flags: OFN_NOCHANGEDIR
            | OFN_DONTADDTORECENT
            | OFN_PATHMUSTEXIST
            | if save { 0 } else { OFN_FILEMUSTEXIST },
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
    if msg == WM_SIZE
        && w == SIZE_MINIMIZED as usize
        && let Ok(mut editor) = (*state).try_borrow_mut()
        && editor.live.is_some()
    {
        // Consume the numeric preview timer as a local draft, even if the
        // user restores the dialog before its ordinary debounce deadline.
        let editing = editor.edit_due.is_some();
        if editing {
            let _ = editor.update_draft(h);
        }
        if editor
            .live
            .as_mut()
            .is_some_and(|l| l.queue.next.take().is_some())
            || editing
        {
            text(
                h,
                224,
                "최소화하여 아직 보내지 않은 적용 요청은 취소했습니다.",
            );
            editor.summary(h);
        }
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
            editor.icons.attach(h);
            entries(h, 213, LABELS.iter().map(|s| s.to_string()), 0);
            graph::init(h);
            let selected = editor.active_key();
            if let Some((false, name)) = &selected {
                text(h, 229, name);
            }
            editor.preset_list(h, selected);
            if editor.lib.read_only {
                for id in [208, 219, 220, 229] {
                    enable(h, id, false);
                }
                if editor.lib.is_output() {
                    enable(h, 227, false);
                    SetWindowTextW(h, wide("G321 출력 모드 · 관리자").as_ptr());
                    text(h, 201, "출력 모드 · 현재 G321 출력을 확인하는 중입니다.");
                    text(
                        h,
                        224,
                        "가져온 편집값은 아직 적용하지 않았습니다. 적용 버튼을 누르거나 프리셋을 선택하세요.",
                    );
                } else {
                    text(h, 224, presets::RECOVERY_MESSAGE);
                }
            } else if let Some(w) = editor.lib.warnings.first() {
                text(h, 224, &format!("일부 프리셋 제외: {w}"));
            }
            editor.render(h);
            editor.output_button(h);
            editor.notice = device_notice::Registration::new(h);
            if editor.target.is_none() {
                update_icon(h, tray::Battery::Unknown);
            }
            editor.refresh(h);
            SetTimer(h, POLL, 120000, None);
            1
        }
        WM_TIMER if w == OUTPUT => {
            editor.output_tick(h);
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
        WM_VSCROLL if l != 0 => {
            let id = GetDlgCtrlID(l as HWND);
            if (graph::FIRST_SLIDER..graph::FIRST_SLIDER + graph::PAGE_SIZE as i32).contains(&id)
                && GetDlgItem(h, id) == l as HWND
                && let Err(err) = editor.slider(h, (id - graph::FIRST_SLIDER) as usize)
            {
                graph::layout(h, &editor.working, editor.advanced, editor.selected);
                text(h, 224, &err);
            }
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
                editor.live = None;
                editor.writing = None;
                for timer in [POLL, PREVIEW, RECONNECT, RETRY, POLL_READY, OUTPUT] {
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
    if live_bridge::try_run_from_args() {
        return;
    }
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_SYSTEM_AWARE);
        if InitCommonControlsEx(&INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_BAR_CLASSES,
        }) == 0
        {
            MessageBoxW(
                null_mut(),
                wide("이퀄라이저 슬라이더를 준비할 수 없습니다.").as_ptr(),
                wide("G321 Control").as_ptr(),
                MB_ICONERROR,
            );
            return;
        }
        let init = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let result = output_session::startup().and_then(|start| {
            let (target, lib) = match start {
                Some((target, initial)) => (Some(target), Library::open_output(initial)?),
                None => (None, Library::open()?),
            };
            let plan = lib.current.plan(48000).map_err(|e| e.to_string())?;
            let editor = RefCell::new(Editor {
                icons: app_icon::WindowIcons::load(),
                working: lib.current.clone(),
                baseline: lib.current.clone(),
                source: Editor::initial_source(&lib),
                invalid: false,
                endpoint: None,
                notice: None,
                target,
                live: None,
                edit_due: None,
                typed_name: false,
                writing: None,
                lib,
                selected: 0,
                advanced: false,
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
