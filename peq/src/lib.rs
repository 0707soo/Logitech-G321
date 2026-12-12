//! Control-thread filter design and allocation-free interleaved float PCM processing.
use std::{f64::consts::PI, fmt};

pub const MAX_FILTERS: usize = 10;
const MAX_CHANNELS: usize = 32;

#[derive(Debug, Clone, Copy)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Kind {
    Peak,
    LowShelf,
    HighShelf,
    LowPass,
    HighPass,
}

#[derive(Debug, Clone, Copy)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Filter {
    pub kind: Kind,
    pub hz: f64,
    pub gain_db: f64,
    pub q: f64,
    pub enabled: bool,
}

#[derive(Debug, Clone, Copy)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Preamp {
    Manual(f64),
    Auto,
}

pub const CLARITY_PREAMP: Preamp = Preamp::Manual(-5.0);
pub const CLARITY: [Filter; 5] = [
    band(Kind::Peak, 250., -3., 0.9),
    band(Kind::Peak, 500., -2., 1.0),
    band(Kind::Peak, 2500., 2.5, 1.0),
    band(Kind::Peak, 4000., 3., 1.2),
    band(Kind::HighShelf, 8000., 2., 0.7),
];
const fn band(kind: Kind, hz: f64, gain_db: f64, q: f64) -> Filter {
    Filter {
        kind,
        hz,
        gain_db,
        q,
        enabled: true,
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Error(pub &'static str);
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}
impl std::error::Error for Error {}

#[derive(Clone, Copy, Default)]
struct Section {
    b: [f64; 3],
    a1: f64,
    a2: f64,
}

impl Section {
    fn design(f: Filter, rate: u32) -> Result<Self, Error> {
        let w = 2.0 * PI * f.hz / rate as f64;
        let c = w.cos();
        let alpha = w.sin() / (2.0 * f.q);
        let a = 10_f64.powf(f.gain_db / 40.0);
        let (b, den) = match f.kind {
            Kind::Peak => (
                [1. + alpha * a, -2. * c, 1. - alpha * a],
                [1. + alpha / a, -2. * c, 1. - alpha / a],
            ),
            Kind::LowPass | Kind::HighPass => {
                let (outer, middle) = match f.kind {
                    Kind::LowPass => {
                        let k = (w / 2.).sin().powi(2);
                        (k, 2. * k)
                    }
                    _ => {
                        let k = (w / 2.).cos().powi(2);
                        (k, -2. * k)
                    }
                };
                ([outer, middle, outer], [1. + alpha, -2. * c, 1. - alpha])
            }
            Kind::LowShelf | Kind::HighShelf => {
                let sum = a + 1.;
                let diff = a - 1.;
                let damping = 2. * a.sqrt() * alpha;
                match f.kind {
                    Kind::LowShelf => (
                        [
                            a * (sum - diff * c + damping),
                            2. * a * (diff - sum * c),
                            a * (sum - diff * c - damping),
                        ],
                        [
                            sum + diff * c + damping,
                            -2. * (diff + sum * c),
                            sum + diff * c - damping,
                        ],
                    ),
                    _ => (
                        [
                            a * (sum + diff * c + damping),
                            -2. * a * (diff + sum * c),
                            a * (sum + diff * c - damping),
                        ],
                        [
                            sum - diff * c + damping,
                            2. * (diff - sum * c),
                            sum - diff * c - damping,
                        ],
                    ),
                }
            }
        };
        let s = Self {
            b: b.map(|x| x / den[0]),
            a1: den[1] / den[0],
            a2: den[2] / den[0],
        };
        // Strict second-order Jury conditions for a monic real denominator.
        if !(s.a2.abs() < 1. && 1. + s.a1 + s.a2 > 0. && 1. - s.a1 + s.a2 > 0.) {
            return Err(Error("수치 안정성 한계를 벗어난 필터입니다."));
        }
        Ok(s)
    }

    fn db(&self, cos: f64, sin: f64) -> f64 {
        // Rotate each polynomial by exp(jw), preserving its magnitude.
        let [b0, b1, b2] = self.b;
        let num = ((b0 + b2) * cos + b1).hypot((b0 - b2) * sin);
        let den = ((1. + self.a2) * cos + self.a1).hypot((1. - self.a2) * sin);
        20. * (num / den).log10()
    }
}

pub struct Plan {
    rate: u32,
    sections: [Section; MAX_FILTERS],
    section_count: usize,
    preamp_db: f64,
}
impl Plan {
    /// Prepare off the audio thread. Enabled frequencies must be below Nyquist.
    pub fn new(rate: u32, bands: &[Filter], preamp: Preamp) -> Result<Self, Error> {
        if !(8000..=384000).contains(&rate) {
            return Err(Error("지원 샘플레이트는 8~384 kHz입니다."));
        }
        if bands.len() > MAX_FILTERS {
            return Err(Error("필터는 최대 10개입니다."));
        }
        let mut sections = [Section::default(); MAX_FILTERS];
        let mut section_count = 0;
        for &f in bands {
            if !(20.0..=20000.).contains(&f.hz)
                || !(0.1..=10.).contains(&f.q)
                || !(-12.0..=12.).contains(&f.gain_db)
            {
                return Err(Error("필터 주파수, 게인 또는 Q 범위를 확인하세요."));
            }
            if f.enabled {
                if f.hz >= rate as f64 / 2. {
                    return Err(Error("활성 필터 주파수가 Nyquist 이상입니다."));
                }
                sections[section_count] = Section::design(f, rate)?;
                section_count += 1;
            }
        }
        let mut plan = Self {
            rate,
            sections,
            section_count,
            preamp_db: 0.,
        };
        plan.preamp_db = match preamp {
            Preamp::Manual(db) if (-120.0..=24.).contains(&db) => db,
            Preamp::Manual(_) => return Err(Error("수동 프리앰프 범위는 -120~+24 dB입니다.")),
            Preamp::Auto => plan.auto_preamp(bands),
        };
        Ok(plan)
    }

    fn active(&self) -> &[Section] {
        &self.sections[..self.section_count]
    }

    fn filters_db(&self, w: f64) -> f64 {
        let (s, c) = w.sin_cos();
        self.active().iter().map(|f| f.db(c, s)).sum()
    }

    fn auto_preamp(&self, bands: &[Filter]) -> f64 {
        if self.active().is_empty() {
            return 0.;
        }
        let mut peak = self.filters_db(0.).max(self.filters_db(PI));
        // Log spacing in the bilinear transform's analog-frequency coordinate
        // resolves narrow resonances near DC and near Nyquist alike.
        let warped = |f: &Filter| (PI * f.hz / self.rate as f64).tan().log2();
        let mut lo = f64::INFINITY;
        let mut hi = f64::NEG_INFINITY;
        for f in bands.iter().filter(|f| f.enabled) {
            let center = warped(f);
            lo = lo.min(center - 16.);
            hi = hi.max(center + 16.);
            peak = peak.max(self.filters_db(2. * PI * f.hz / self.rate as f64));
        }
        let steps = ((hi - lo) * 128.).ceil() as usize;
        for i in 0..=steps {
            let x = lo + (hi - lo) * i as f64 / steps as f64;
            peak = peak.max(self.filters_db(2. * x.exp2().atan()));
        }
        if peak > 1e-7 { -peak - 0.25 } else { 0. }
    }

    pub fn preamp_db(&self) -> f64 {
        self.preamp_db
    }
    /// Includes preamp. A true response zero is represented by negative infinity.
    pub fn response_db(&self, hz: f64, bypass: bool) -> Result<f64, Error> {
        if !(0.0..=self.rate as f64 / 2.).contains(&hz) {
            return Err(Error("응답 주파수 범위를 확인하세요."));
        }
        Ok(if bypass {
            0.
        } else {
            self.preamp_db + self.filters_db(2. * PI * hz / self.rate as f64)
        })
    }
}

/// Keep all callback data inline. The APO locks one allocation containing
/// this value; adding heap-backed coefficients or delays would break that.
pub struct Processor {
    plan: Plan,
    states: [[[f64; 2]; MAX_FILTERS]; MAX_CHANNELS],
    channels: usize,
    gain: f64,
    bypass: bool,
}
impl Processor {
    /// Prepare the channel state on the control thread.
    pub fn new(plan: Plan, channels: usize) -> Result<Self, Error> {
        if !(1..=MAX_CHANNELS).contains(&channels) {
            return Err(Error("채널 수는 1~32여야 합니다."));
        }
        let states = [[[0.; 2]; MAX_FILTERS]; MAX_CHANNELS];
        let gain = 10_f64.powf(plan.preamp_db / 20.);
        Ok(Self {
            plan,
            states,
            channels,
            gain,
            bypass: false,
        })
    }
    pub fn set_bypass(&mut self, bypass: bool) {
        if bypass && !self.bypass {
            for ch in &mut self.states[..self.channels] {
                ch.fill([0.; 2]);
            }
        }
        self.bypass = bypass;
    }
    pub fn response_db(&self, hz: f64) -> Result<f64, Error> {
        self.plan.response_db(hz, self.bypass)
    }

    /// Processes whole interleaved frames in place. No allocation, locking or I/O.
    pub fn process(&mut self, samples: &mut [f32]) -> Result<(), Error> {
        let channels = self.channels;
        if !samples.len().is_multiple_of(channels) {
            return Err(Error("불완전한 오디오 프레임입니다."));
        }
        if self.bypass {
            return Ok(());
        }
        let active = self.plan.active();
        for frame in samples.chunks_exact_mut(channels) {
            for (sample, state) in frame.iter_mut().zip(&mut self.states) {
                // Never feed a nonfinite sample back into later frames. Reset
                // just this channel, without disturbing any other channel.
                if !sample.is_finite() {
                    state.fill([0.; 2]);
                    *sample = 0.;
                    continue;
                }
                let mut x = f64::from(*sample) * self.gain;
                for (s, z) in active.iter().zip(state.iter_mut()) {
                    let y = s.b[0] * x + z[0];
                    z[0] = s.b[1] * x - s.a1 * y + z[1];
                    z[1] = s.b[2] * x - s.a2 * y;
                    x = y;
                }
                // An otherwise finite result may overflow at the PCM boundary.
                *sample = x as f32;
                if !sample.is_finite() {
                    state.fill([0.; 2]);
                    *sample = 0.;
                }
            }
        }
        Ok(())
    }
}

mod live;
pub use live::{LiveProcessor, Updates};
