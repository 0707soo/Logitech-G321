use g321_peq::Plan;
use windows_sys::Win32::{Graphics::Gdi::*, UI::Controls::DRAWITEMSTRUCT};

/// WM_DRAWITEM supplies the device context for this paint only.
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
