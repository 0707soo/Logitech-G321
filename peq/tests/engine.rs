use g321_peq::{CLARITY, CLARITY_PREAMP, Filter, Kind, Plan, Preamp, Processor};
use std::f64::consts::TAU;

const KINDS: [Kind; 5] = [
    Kind::Peak,
    Kind::LowShelf,
    Kind::HighShelf,
    Kind::LowPass,
    Kind::HighPass,
];
const RATES: [u32; 9] = [
    8000, 16000, 32000, 44100, 48000, 88200, 96000, 192000, 384000,
];
fn filter(kind: Kind, hz: f64, gain_db: f64, q: f64) -> Filter {
    Filter {
        kind,
        hz,
        gain_db,
        q,
        enabled: true,
    }
}
const UNITY: Preamp = Preamp::Manual(0.);
fn close(actual: f64, expected: f64, tol: f64) {
    assert!(
        (actual - expected).abs() < tol,
        "{actual} vs {expected} (±{tol})"
    );
}

#[test]
fn extreme_filters_are_stable_and_impulses_decay() {
    for rate in RATES {
        let top = (rate as f64 / 2. - 20.).min(20000.);
        for kind in KINDS {
            for hz in [20., top] {
                for gain in [-12., 12.] {
                    for q in [0.1, 10.] {
                        let plan = Plan::new(rate, &[filter(kind, hz, gain, q)], UNITY).unwrap();
                        let mut p = Processor::new(plan, 1).unwrap();
                        let mut impulse = vec![0.; rate as usize]; // one second of actual PCM
                        impulse[0] = 1.;
                        p.process(&mut impulse).unwrap();
                        assert!(impulse.iter().all(|x| x.is_finite() && x.abs() < 8.));
                        let tail = &impulse[impulse.len() * 9 / 10..];
                        assert!(
                            tail.iter().all(|x| x.abs() < 0.001),
                            "{rate} {kind:?} {hz} {gain} {q}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn known_filter_gains_and_cutoff() {
    for kind in KINDS {
        let plan = Plan::new(
            48000,
            &[filter(kind, 1200., 6., std::f64::consts::FRAC_1_SQRT_2)],
            UNITY,
        )
        .unwrap();
        let db = |hz| plan.response_db(hz, false).unwrap();
        match kind {
            Kind::Peak => {
                close(db(0.), 0., 1e-8);
                close(db(1200.), 6., 1e-8);
                close(db(24000.), 0., 1e-8);
            }
            Kind::LowShelf => {
                close(db(0.), 6., 1e-8);
                close(db(1200.), 3., 1e-8);
                close(db(24000.), 0., 1e-8);
            }
            Kind::HighShelf => {
                close(db(0.), 0., 1e-8);
                close(db(1200.), 3., 1e-8);
                close(db(24000.), 6., 1e-8);
            }
            Kind::LowPass => {
                close(db(0.), 0., 1e-8);
                close(db(1200.), -3.0103, 1e-5);
                assert!(db(24000.) < -200.);
            }
            Kind::HighPass => {
                assert!(db(0.) < -200.);
                close(db(1200.), -3.0103, 1e-5);
                close(db(24000.), 0., 1e-8);
            }
        }
    }
}

#[test]
fn clarity_response_matches_measured_pcm() {
    for rate in [44100, 48000, 96000] {
        for hz in [125., 500., 2500., 4000., 10000.] {
            let plan = Plan::new(rate, &CLARITY, CLARITY_PREAMP).unwrap();
            let expected = plan.response_db(hz, false).unwrap();
            let input: Vec<f32> = (0..rate)
                .map(|i| (0.1 * (TAU * hz * i as f64 / rate as f64).sin()) as f32)
                .collect();
            let mut out = input.clone();
            let mut p = Processor::new(plan, 1).unwrap();
            for block in out.chunks_mut(127) {
                p.process(block).unwrap();
            }
            let power = |x: &[f32]| {
                x[rate as usize / 2..]
                    .iter()
                    .map(|&v| f64::from(v).powi(2))
                    .sum::<f64>()
            };
            close(10. * (power(&out) / power(&input)).log10(), expected, 0.002);
        }
    }
}

#[test]
fn combined_auto_headroom_including_near_nyquist() {
    for rate in RATES {
        for hz in [21.13, (rate as f64 * 0.49975).min(19997.)] {
            let bands = [filter(Kind::Peak, hz, 12., 10.); 10];
            let plan = Plan::new(rate, &bands, Preamp::Auto).unwrap();
            close(plan.preamp_db(), -120.25, 0.001);
            close(plan.response_db(hz, false).unwrap(), -0.25, 0.001);
        }
        let top = (rate as f64 * 0.499).min(19900.);
        let bands = [
            filter(Kind::LowShelf, top * 0.88, 10., 8.),
            filter(Kind::Peak, top, 11., 10.),
            filter(Kind::LowPass, top * 0.92, 0., 10.),
        ];
        let plan = Plan::new(rate, &bands, Preamp::Auto).unwrap();
        for i in 0..=24000 {
            assert!(
                plan.response_db(rate as f64 * i as f64 / 48000., false)
                    .unwrap()
                    <= 0.
            );
        }
    }
    assert_eq!(Plan::new(48000, &[], Preamp::Auto).unwrap().preamp_db(), 0.);
}

#[test]
fn channels_bypass_state_and_partial_frames() {
    let plan = Plan::new(48000, &CLARITY, CLARITY_PREAMP).unwrap();
    let mut p = Processor::new(plan, 2).unwrap();
    let mut bad = [1., 2., 3.];
    assert!(p.process(&mut bad).is_err());
    assert_eq!(bad, [1., 2., 3.]);
    let mut stereo = [0.; 64];
    stereo[0] = 1.;
    p.process(&mut stereo).unwrap();
    assert!(stereo.as_chunks::<2>().0.iter().all(|x| x[1] == 0.));
    p.set_bypass(true);
    let mut dry = [-0.0, 0.7];
    let original = dry.map(f32::to_bits);
    p.process(&mut dry).unwrap();
    assert_eq!(dry.map(f32::to_bits), original);
    assert_eq!(p.response_db(100.).unwrap(), 0.);
    p.set_bypass(false);
    let mut silence = [0.; 32];
    p.process(&mut silence).unwrap();
    assert_eq!(silence, [0.; 32]);
}

#[test]
fn reject_invalid_configuration_and_skip_disabled_bands() {
    let base = CLARITY[0];
    for f in [
        Filter {
            hz: f64::NAN,
            ..base
        },
        Filter { hz: 19., ..base },
        Filter { hz: 20001., ..base },
        Filter { q: 0., ..base },
        Filter { q: 10.01, ..base },
        Filter {
            gain_db: f64::INFINITY,
            ..base
        },
        Filter {
            gain_db: -12.1,
            ..base
        },
    ] {
        assert!(Plan::new(48000, &[f], UNITY).is_err());
    }
    for hz in [8000., 8100.] {
        let f = Filter { hz, ..base };
        assert!(Plan::new(16000, &[f], UNITY).is_err());
        let p = Plan::new(
            16000,
            &[Filter {
                enabled: false,
                ..f
            }],
            Preamp::Auto,
        )
        .unwrap();
        assert_eq!(p.response_db(250., false).unwrap(), 0.);
        assert!(p.response_db(8001., false).is_err());
    }
    let bands = [filter(Kind::Peak, 1000., -0.5, 1.); g321_peq::MAX_FILTERS];
    let full = Plan::new(48000, &bands, UNITY).unwrap();
    close(full.response_db(1000., false).unwrap(), -16., 1e-6);
    assert!(Plan::new(48000, &[base; g321_peq::MAX_FILTERS + 1], UNITY).is_err());
    assert!(Plan::new(0, &[], UNITY).is_err());
    assert!(Plan::new(48000, &[], Preamp::Manual(f64::NAN)).is_err());
    assert!(Processor::new(Plan::new(48000, &[], UNITY).unwrap(), 0).is_err());
}

#[test]
fn nonfinite_input_and_pcm_overflow_reset_only_the_affected_channel() {
    for invalid in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, f32::MAX] {
        let plan = || Plan::new(48000, &CLARITY, Preamp::Manual(24.)).unwrap();
        let mut stereo = Processor::new(plan(), 2).unwrap();
        let mut reference = Processor::new(plan(), 1).unwrap();
        let mut expected = [0.01, 0., 0., 0.01];
        reference.process(&mut expected).unwrap();
        let mut first = [0.01, 0.01, invalid, 0.];
        stereo.process(&mut first).unwrap();
        assert_eq!(first[2], 0.);
        assert_eq!(first[3], expected[1]);
        let mut next = [0., 0., 0.01, 0.01];
        stereo.process(&mut next).unwrap();
        assert_eq!(next, [0., expected[2], expected[0], expected[3]]);
    }
}

#[test]
fn bypass_is_bit_exact_even_on_unusual_pcm() {
    let mut processor = Processor::new(Plan::new(48000, &CLARITY, UNITY).unwrap(), 1).unwrap();
    let mut samples = [f32::NAN, -0., f32::INFINITY, f32::NEG_INFINITY, f32::MAX];
    let original = samples.map(f32::to_bits);
    processor.set_bypass(true);
    processor.process(&mut samples).unwrap();
    assert_eq!(samples.map(f32::to_bits), original);
}
