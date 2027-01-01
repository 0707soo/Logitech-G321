use super::{enable, send, text};
use g321_peq::{Filter, Kind, Plan};
use g321_settings::Settings;
use windows_sys::Win32::{
    Foundation::{HWND, RECT},
    Graphics::Gdi::*,
    UI::{
        Controls::{DRAWITEMSTRUCT, TBM_SETPAGESIZE, TBM_SETPOS, TBM_SETRANGEMAX, TBM_SETTICFREQ},
        WindowsAndMessaging::*,
    },
};

// Empty presets stay empty until a slider moves. Other presets expose the
// actual stored frequencies; their order, Q, preamp and kinds remain intact.
const FLAT_HZ: [f64; 6] = [60., 150., 400., 1000., 2400., 15000.];

fn flat_band(hz: f64) -> Filter {
    Filter {
        kind: Kind::Peak,
        hz,
        gain_db: 0.,
        q: 1.,
        enabled: true,
    }
}

fn display_bands(s: &Settings) -> Vec<(usize, Filter)> {
    if s.bands.is_empty() {
        return FLAT_HZ.into_iter().map(flat_band).enumerate().collect();
    }
    let mut bands: Vec<_> = s.bands.iter().copied().enumerate().collect();
    bands.sort_by(|a, b| a.1.hz.total_cmp(&b.1.hz));
    bands
}

fn adjustable(f: &Filter) -> bool {
    f.enabled && !matches!(f.kind, Kind::LowPass | Kind::HighPass)
}

fn position(db: f64) -> isize {
    // A vertical Win32 trackbar has its minimum at the top.
    24 - (db * 2.).round() as isize
}

pub fn adjust(s: &mut Settings, slot: usize, pos: isize) -> Option<usize> {
    let (index, band) = *display_bands(s).get(slot)?;
    if !(0..=48).contains(&pos) || !adjustable(&band) || pos == position(band.gain_db) {
        return None;
    }
    if s.bands.is_empty() {
        s.bands = FLAT_HZ.into_iter().map(flat_band).collect();
    }
    s.bands[index].gain_db = (24 - pos) as f64 / 2.;
    Some(index)
}

fn short(n: f64) -> String {
    format!("{n:.2}")
        .trim_end_matches('0')
        .trim_end_matches('.')
        .to_string()
}

fn frequency(hz: f64) -> String {
    if hz >= 1000. {
        format!("{} kHz", short(hz / 1000.))
    } else {
        format!("{} Hz", short(hz))
    }
}

fn level(f: &Filter) -> String {
    if !f.enabled {
        "꺼짐".into()
    } else if !adjustable(f) {
        "고급".into()
    } else {
        format!(
            "{}{} dB",
            if f.gain_db > 0. { "+" } else { "" },
            short(f.gain_db)
        )
    }
}

pub const PAGE_SIZE: usize = 10;

pub fn page_start(s: &Settings, selected: usize) -> usize {
    let pos = display_bands(s)
        .iter()
        .position(|(i, _)| *i == selected)
        .unwrap_or(0);
    pos / PAGE_SIZE * PAGE_SIZE
}

pub fn page_selection(s: &Settings, selected: usize, forward: bool) -> Option<usize> {
    let start = page_start(s, selected);
    let target = if forward {
        start + PAGE_SIZE
    } else {
        start.checked_sub(PAGE_SIZE)?
    };
    display_bands(s).get(target).map(|b| b.0)
}

pub const FIRST_SLIDER: i32 = 241;

/// # Safety
/// Call on the GUI thread after the dialog and native trackbars exist.
pub unsafe fn init(h: HWND) {
    for id in FIRST_SLIDER..FIRST_SLIDER + PAGE_SIZE as i32 {
        send(h, id, TBM_SETRANGEMAX, 0, 48);
        send(h, id, TBM_SETTICFREQ, 12, 0);
        send(h, id, TBM_SETPAGESIZE, 0, 4);
    }
}

unsafe fn place(h: HWND, id: i32, center: i32, y: i32, width: i32, height: i32) {
    let mut rect = RECT {
        left: center - width / 2,
        top: y,
        right: center - width / 2 + width,
        bottom: y + height,
    };
    MapDialogRect(h, &mut rect);
    let ctrl = GetDlgItem(h, id);
    MoveWindow(
        ctrl,
        rect.left,
        rect.top,
        rect.right - rect.left,
        rect.bottom - rect.top,
        1,
    );
    ShowWindow(ctrl, SW_SHOWNA);
}

/// # Safety
/// The caller owns the live dialog and all of its controls on this thread.
pub unsafe fn layout(h: HWND, s: &Settings, advanced: bool, selected: usize) {
    for id in [
        205, 206, 209, 210, 211, 212, 213, 214, 215, 216, 271, 272, 273, 274, 275, 276,
    ] {
        ShowWindow(
            GetDlgItem(h, id),
            if advanced { SW_SHOWNA } else { SW_HIDE },
        );
    }
    text(
        h,
        234,
        if advanced {
            "간편 설정"
        } else {
            "고급 설정"
        },
    );
    let bands = display_bands(s);
    let mut hint = "주파수별 음량  |  위아래로 드래그하거나 방향키로 조절";
    if bands.iter().any(|(_, f)| !adjustable(f)) {
        hint = "잠긴 대역은 고급 설정에서 확인하세요.";
    }
    let start = page_start(s, selected);
    let end = (start + PAGE_SIZE).min(bands.len());
    let paged = !advanced && bands.len() > PAGE_SIZE;
    for (id, available) in [(236, start > 0), (237, end < bands.len())] {
        ShowWindow(GetDlgItem(h, id), if paged { SW_SHOWNA } else { SW_HIDE });
        enable(h, id, paged && available);
    }
    if paged {
        text(
            h,
            235,
            &format!(
                "주파수순  {}–{} / {}개  |  위아래로 조절",
                start + 1,
                end,
                bands.len()
            ),
        );
    } else if advanced {
        text(
            h,
            235,
            &format!(
                "필터  {} / {}개  |  주파수와 게인을 직접 입력하세요.",
                s.bands.len(),
                g321_peq::MAX_FILTERS
            ),
        );
    } else {
        text(h, 235, hint);
    }
    let bands = &bands[start..end];
    let count = bands.len() as i32;
    for slot in 0..PAGE_SIZE {
        let id = FIRST_SLIDER + slot as i32;
        if advanced || slot >= bands.len() {
            for control in [id, id + 10, id + 20] {
                ShowWindow(GetDlgItem(h, control), SW_HIDE);
            }
            continue;
        }
        let band = &bands[slot].1;
        let center = 180 + (2 * slot as i32 + 1) * 359 / (2 * count);
        let width = 359 / count;
        place(h, id + 10, center, 117, width, 12);
        place(h, id, center, 130, 20, 66);
        place(h, id + 20, center, 198, width, 12);
        text(h, id + 10, &frequency(band.hz));
        text(h, id + 20, &level(band));
        enable(h, id, adjustable(band));
        send(
            h,
            id,
            TBM_SETPOS,
            1,
            if adjustable(band) {
                position(band.gain_db)
            } else {
                24
            },
        );
    }
}

/// # Safety
/// The slot must refer to a control in this thread's live dialog.
pub unsafe fn update_level(h: HWND, slot: usize, f: &Filter) {
    text(h, FIRST_SLIDER + slot as i32 + 20, &level(f));
}

/// # Safety
/// Use the valid WM_DRAWITEM context only during the owning paint callback.
pub unsafe fn draw(item: &DRAWITEMSTRUCT, plan: &Plan, bypass: bool) {
    unsafe {
        let dc = item.hDC;
        let r = item.rcItem;
        let saved = SaveDC(dc);
        let brush = CreateSolidBrush(0x261d18);
        FillRect(dc, &r, brush);
        DeleteObject(brush);
        SetBkMode(dc, TRANSPARENT as i32);
        SetTextColor(dc, 0xe8ded6);
        let label = |x, y, s: &str| {
            let t: Vec<_> = s.encode_utf16().collect();
            TextOutW(dc, x, y, t.as_ptr(), t.len() as i32);
        };
        let mut tm = TEXTMETRICW::default();
        GetTextMetricsW(dc, &mut tm);
        let unit = tm.tmHeight.max(12);
        let left = r.left + 3 * unit;
        let right = r.right - unit;
        let top = r.top + unit / 2;
        let bottom = r.bottom - unit - 4;
        if right <= left || bottom <= top {
            RestoreDC(dc, saved);
            return;
        }
        let w = right - left;
        let values: Vec<f64> = (0..=w)
            .map(|i| {
                plan.response_db(20. * 1000f64.powf(i as f64 / w as f64), bypass)
                    .unwrap_or(0.)
            })
            .collect();
        let hi = (values.iter().copied().fold(12., f64::max) / 6.).ceil() * 6.;
        let lo = (values.iter().copied().fold(-12., f64::min).max(-120.) / 6.).floor() * 6.;
        let y = |db: f64| {
            top + ((hi - db.clamp(lo, hi)) / (hi - lo) * (bottom - top) as f64).round() as i32
        };
        let grid = CreatePen(PS_SOLID, 1, 0x655548);
        let old = SelectObject(dc, grid);
        for (db, text) in [
            (hi, format!("+{hi:.0}")),
            (0., "0 dB".into()),
            (lo, format!("{lo:.0}")),
        ] {
            MoveToEx(dc, left, y(db), std::ptr::null_mut());
            LineTo(dc, right, y(db));
            label(r.left + 2, (y(db) - unit / 2).max(r.top), &text);
        }
        for (hz, text) in [
            (20., "20"),
            (100., "100"),
            (1000., "1k"),
            (10000., "10k"),
            (20000., "20k"),
        ] {
            let x = left + ((hz / 20_f64).log10() / 3. * w as f64) as i32;
            MoveToEx(dc, x, top, std::ptr::null_mut());
            LineTo(dc, x, bottom);
            label(x - unit / 2, bottom + 1, text);
        }
        let curve = CreatePen(PS_SOLID, 2, 0xa9dfa0);
        SelectObject(dc, curve);
        MoveToEx(dc, left, y(values[0]), std::ptr::null_mut());
        for (i, db) in values.iter().enumerate().skip(1) {
            LineTo(dc, left + i as i32, y(*db));
        }
        SelectObject(dc, old);
        DeleteObject(grid);
        DeleteObject(curve);
        RestoreDC(dc, saved);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_follow_frequency_order_and_keep_original_indices() {
        let mut s = Settings::default();
        s.bands = (1..=32).rev().map(|i| flat_band(i as f64 * 100.)).collect();
        let mut selected = 31;
        assert_eq!(page_selection(&s, selected, false), None);
        for expected in [21, 11, 1] {
            selected = page_selection(&s, selected, true).unwrap();
            assert_eq!(selected, expected);
        }
        assert_eq!(page_selection(&s, selected, true), None);
        assert_eq!(page_selection(&s, selected, false), Some(11));
        let last = page_start(&s, selected) + 1;
        assert_eq!(adjust(&mut s, last, 20), Some(0));
        assert_eq!(s.bands[0].gain_db, 2.);
        assert!(s.bands[1..].iter().all(|f| f.gain_db == 0.));
        let json = serde_json::to_string(&s).unwrap();
        assert_eq!(Settings::decode(&json).unwrap().bands.len(), 32);
    }

    #[test]
    fn flat_bands_materialize_only_on_a_real_move() {
        let mut s = Settings::decode(include_str!("../../preset/Default.json")).unwrap();
        assert_eq!(display_bands(&s).len(), 6);
        assert!(adjust(&mut s, 2, 24).is_none());
        assert!(s.bands.is_empty());
        assert_eq!(adjust(&mut s, 4, 21), Some(4));
        assert_eq!(frequency(s.bands[4].hz), "2.4 kHz");
        assert_eq!(level(&s.bands[4]), "+1.5 dB");
        assert_eq!(level(&s.bands[0]), "0 dB");
        assert_eq!(position(12.), 0);
        assert_eq!(position(-12.), 48);
        s.validate().unwrap();
    }

    #[test]
    fn sorted_sliders_only_touch_the_requested_original_gain() {
        let mut s = Settings::default();
        s.bands.reverse();
        s.bypass = true;
        s.bands[4].gain_db = 1.23;
        s.bands[3].enabled = false;
        s.bands[1].kind = Kind::LowPass;
        let mut expected = s.clone();
        assert!(adjust(&mut s, 0, position(1.23)).is_none());
        assert!(adjust(&mut s, 1, 8).is_none());
        assert!(adjust(&mut s, 3, 8).is_none());
        assert!(adjust(&mut s, 5, 8).is_none());
        assert_eq!(adjust(&mut s, 4, 25), Some(0));
        expected.bands[0].gain_db = -0.5;
        assert_eq!(
            serde_json::to_value(&s).unwrap(),
            serde_json::to_value(expected).unwrap()
        );
        s.validate().unwrap();
    }
}
