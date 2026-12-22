//! The main thread writes and the output callback reads. Invalidate batches before handing them to the driver.
use std::sync::{
    atomic::{AtomicU64, Ordering::*},
    Arc,
};

struct Ring {
    frames: Box<[AtomicU64]>,
    read: AtomicU64,
    write: AtomicU64,
}

pub(super) struct Writer(Arc<Ring>);
pub(super) struct Reader(Arc<Ring>);

pub(super) fn channel(capacity: usize) -> (Writer, Reader) {
    let ring = Arc::new(Ring {
        frames: (0..capacity.next_power_of_two())
            .map(|_| AtomicU64::new(0))
            .collect(),
        read: AtomicU64::new(0),
        write: AtomicU64::new(0),
    });
    (Writer(ring.clone()), Reader(ring))
}

impl Ring {
    fn slot(&self, cursor: u64) -> &AtomicU64 {
        &self.frames[cursor as usize & (self.frames.len() - 1)]
    }
}

impl Writer {
    pub(super) fn len(&self) -> usize {
        self.0
            .write
            .load(Relaxed)
            .wrapping_sub(self.0.read.load(Acquire)) as usize
    }

    // Inspect the virtual sink without consuming audio or changing the mixer's cadence.
    #[cfg(all(test, feature = "window-check"))]
    pub(super) fn peak(&self) -> f32 {
        let start = self.0.read.load(Acquire);
        let mut peak = 0f32;
        for i in 0..self.len() {
            let bits = self.0.slot(start.wrapping_add(i as u64)).load(Relaxed);
            for value in [
                f32::from_bits(bits as u32),
                f32::from_bits((bits >> 32) as u32),
            ] {
                assert!(value.is_finite());
                peak = peak.max(value.abs());
            }
        }
        peak
    }

    pub(super) fn clear(&mut self) {
        self.0.read.store(self.0.write.load(Relaxed), Release);
    }

    /// On overflow retain only the prefix that fits and never overwrite unread frames.
    pub(super) fn push(&mut self, pcm: &[[f32; 2]]) -> usize {
        let space = self.0.frames.len() - self.len();
        let mut write = self.0.write.load(Relaxed);
        for &[l, r] in pcm.iter().take(space) {
            let bits = u64::from(l.to_bits()) | (u64::from(r.to_bits()) << 32);
            self.0.slot(write).store(bits, Relaxed);
            write = write.wrapping_add(1);
        }
        self.0.write.store(write, Release);
        pcm.len().min(space)
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        self.clear();
    }
}

impl Reader {
    /// Average for mono and use front left and right for multichannel. Silence underflows, partial frames and unused channels.
    pub(super) fn render<T: Copy>(
        &mut self,
        out: &mut [T],
        channels: usize,
        convert: impl Fn(f32) -> T,
    ) {
        let silence = convert(0.);
        out.fill(silence);
        if channels == 0 {
            return;
        }
        let start = self.0.read.load(Acquire);
        let available = self.0.write.load(Acquire).wrapping_sub(start);
        let mut read = start;
        for frame in out.chunks_exact_mut(channels).take(available as usize) {
            let bits = self.0.slot(read).load(Relaxed);
            let l = f32::from_bits(bits as u32);
            let r = f32::from_bits((bits >> 32) as u32);
            match frame {
                [mono] => *mono = convert((l + r) * 0.5),
                [left, right, ..] => {
                    *left = convert(l);
                    *right = convert(r);
                }
                [] => {}
            }
            read = read.wrapping_add(1);
        }
        // Clear can advance the read cursor. Never deliver mixed generations if slots are reused during a copy.
        if self
            .0
            .read
            .compare_exchange(start, read, AcqRel, Relaxed)
            .is_err()
        {
            out.fill(silence);
        }
    }
}
