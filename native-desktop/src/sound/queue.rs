//! 主线程单写，输出回调单读。音频在交给驱动之前可整批作废。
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

    pub(super) fn clear(&mut self) {
        self.0.read.store(self.0.write.load(Relaxed), Release);
    }

    /// 上溢时只保留能写入的前缀，不覆盖待读帧。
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
    /// 单声道取均值，多声道只用前置左右。下溢、残缺帧和多余声道保持数字静音。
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
        // clear 也能前移读指针。若复制期间发生切换，即使原槽已重用，也不交付混合世代。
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
