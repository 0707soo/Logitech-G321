//! One fixed-size producer slot. Only precomputed processors cross into the
//! audio path. Producer contention retries on the next control tick; audio
//! contention simply keeps the current filter state and never silences a block.
use super::{Error, MAX_CHANNELS, Processor};
use std::{
    cell::UnsafeCell,
    sync::atomic::{AtomicU8, Ordering},
};

const FREE: u8 = 0;
const READY: u8 = 1;
const BUSY: u8 = 2;

#[derive(Default)]
pub struct Updates {
    state: AtomicU8,
    value: UnsafeCell<Option<Processor>>,
}
// Both the producer and consumer require exclusive BUSY ownership before
// touching the cell. Acquire/release pairs transfer ownership of the data.
unsafe impl Sync for Updates {}
impl Updates {
    pub fn publish(&self, processor: Processor) -> bool {
        if self
            .state
            .try_update(Ordering::Acquire, Ordering::Relaxed, |s| {
                (s != BUSY).then_some(BUSY)
            })
            .is_err()
        {
            return false;
        }
        unsafe {
            *self.value.get() = Some(processor);
        }
        self.state.store(READY, Ordering::Release);
        true
    }

    fn take_into(&self, next: &mut Option<Processor>) {
        if self
            .state
            .compare_exchange(READY, BUSY, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            return;
        }
        // The destination is empty. No heap ownership or lock crosses this swap.
        unsafe {
            std::ptr::swap_nonoverlapping(next, self.value.get(), 1);
        }
        self.state.store(FREE, Ordering::Release);
    }
}

pub struct LiveProcessor {
    current: Processor,
    next: Option<Processor>,
    elapsed: usize,
    frames: usize,
}
impl LiveProcessor {
    pub fn new(current: Processor) -> Self {
        let frames = current.plan.rate.div_ceil(200) as usize; // 5 ms
        Self {
            current,
            next: None,
            elapsed: 0,
            frames,
        }
    }
    pub fn reset(&mut self) {
        if let Some(next) = self.next.take() {
            self.current = next;
        }
        self.elapsed = 0;
        self.current.states.fill([[0.; 2]; super::MAX_FILTERS]);
    }

    /// Accept at most one prepared update, and only at a buffer boundary.
    pub fn process(&mut self, samples: &mut [f32], updates: &Updates) -> Result<(), Error> {
        let channels = self.current.channels;
        if !samples.len().is_multiple_of(channels) {
            return Err(Error("불완전한 오디오 프레임입니다."));
        }
        if samples.is_empty() {
            return Ok(());
        }
        if self.next.is_none() {
            updates.take_into(&mut self.next);
            if let Some(next) = &self.next
                && (next.channels != channels || next.plan.rate != self.current.plan.rate)
            {
                self.next = None;
            }
        }
        let Some(next) = &mut self.next else {
            return self.current.process(samples);
        };
        let size = ((self.frames - self.elapsed) * channels).min(samples.len());
        let (transition, rest) = samples.split_at_mut(size);
        let mut dry = [0.; MAX_CHANNELS];
        let before = &mut dry[..channels];
        for frame in transition.chunks_exact_mut(channels) {
            before.copy_from_slice(frame);
            self.current.process(before)?;
            next.process(frame)?;
            self.elapsed += 1;
            let mix = self.elapsed as f64 / self.frames as f64;
            for (a, b) in before.iter().zip(frame) {
                // Convex, not equal-power: identical signals must not gain 3 dB.
                let y = (*a as f64) * (1. - mix) + (*b as f64) * mix;
                *b = if y.is_finite() { y as f32 } else { 0. };
            }
        }
        if self.elapsed == self.frames {
            std::mem::swap(&mut self.current, next);
            self.next = None;
            self.elapsed = 0;
            self.current.process(rest)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Plan, Preamp};

    fn make(db: f64) -> Processor {
        Processor::new(Plan::new(48000, &[], Preamp::Manual(db)).unwrap(), 2).unwrap()
    }

    #[test]
    fn updates_are_latest_only_and_blend_over_five_ms() {
        let updates = Updates::default();
        let mut live = LiveProcessor::new(make(0.));
        assert!(updates.publish(make(6.)));
        assert!(updates.publish(make(-12.)));
        let mut a = [0.5; 120 * 2];
        live.process(&mut a, &updates).unwrap();
        assert!(a.windows(2).all(|p| p[1] <= p[0]));
        assert!(a[0] < 0.5 && a[0] > 0.49);
        assert!(updates.publish(make(-24.)));
        assert!(updates.publish(make(0.)));
        let mut b = [0.5; 130 * 2];
        live.process(&mut b, &updates).unwrap();
        let end = 0.5 * 10f32.powf(-12. / 20.);
        assert!(b[240..].iter().all(|s| (*s - end).abs() < 1e-6));
        let mut c = [0.5; 250 * 2];
        live.process(&mut c, &updates).unwrap();
        assert!(c.windows(2).all(|p| p[1] >= p[0]));
        assert_eq!(c[499], 0.5);
    }

    #[test]
    fn contention_and_wrong_format_retain_previous_audio() {
        let updates = Updates::default();
        let mut live = LiveProcessor::new(make(0.));
        updates.state.store(BUSY, Ordering::Relaxed);
        assert!(!updates.publish(make(-10.)));
        let mut pcm = [0.25, -0.5];
        live.process(&mut pcm, &updates).unwrap();
        assert_eq!(pcm, [0.25, -0.5]);
        updates.state.store(FREE, Ordering::Release);
        let mono = Processor::new(Plan::new(48000, &[], Preamp::Manual(-6.)).unwrap(), 1).unwrap();
        assert!(updates.publish(mono));
        live.process(&mut pcm, &updates).unwrap();
        assert_eq!(pcm, [0.25, -0.5]);
    }
}
