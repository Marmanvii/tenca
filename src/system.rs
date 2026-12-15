//! System audio capture. macOS uses a CoreAudio process tap, Linux uses the
//! monitor of the default PipeWire/PulseAudio sink, Windows uses WASAPI loopback.

use std::cell::UnsafeCell;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

pub const AUDIO_RATE: u32 = 48_000;

const RING_CAPACITY: usize = 1 << 17;
const RING_MASK: usize = RING_CAPACITY - 1;

struct Ring {
    slots: UnsafeCell<Box<[f32]>>,
    head: AtomicUsize,
    tail: AtomicUsize,
}

// One producer on the audio thread, one consumer on the stream loop.
unsafe impl Sync for Ring {}

/// Mono samples from the audio thread to the stream loop without locking.
#[derive(Clone)]
pub struct SampleSink {
    ring: Arc<Ring>,
}

impl Default for SampleSink {
    fn default() -> Self {
        Self::new()
    }
}

impl SampleSink {
    pub fn new() -> Self {
        Self {
            ring: Arc::new(Ring {
                slots: UnsafeCell::new(vec![0.0; RING_CAPACITY].into_boxed_slice()),
                head: AtomicUsize::new(0),
                tail: AtomicUsize::new(0),
            }),
        }
    }

    pub fn extend(&self, samples: &[f32]) {
        let head = self.ring.head.load(Ordering::Relaxed);
        let tail = self.ring.tail.load(Ordering::Acquire);
        let used = head.wrapping_sub(tail);
        let count = samples.len().min(RING_CAPACITY.saturating_sub(used));
        if count == 0 {
            return;
        }
        unsafe {
            let slots = &mut *self.ring.slots.get();
            for (index, sample) in samples.iter().take(count).enumerate() {
                slots[head.wrapping_add(index) & RING_MASK] = *sample;
            }
        }
        self.ring
            .head
            .store(head.wrapping_add(count), Ordering::Release);
    }

    pub fn take(&self) -> Vec<f32> {
        let tail = self.ring.tail.load(Ordering::Relaxed);
        let head = self.ring.head.load(Ordering::Acquire);
        let available = head.wrapping_sub(tail).min(RING_CAPACITY);
        let mut out = Vec::with_capacity(available);
        unsafe {
            let slots = &*self.ring.slots.get();
            for index in 0..available {
                out.push(slots[tail.wrapping_add(index) & RING_MASK]);
            }
        }
        self.ring
            .tail
            .store(tail.wrapping_add(available), Ordering::Release);
        out
    }
}

pub struct Capture {
    pub samples: Vec<f32>,
    pub rate: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Permission {
    Authorized,
    Denied,
    Unknown,
}

#[cfg(target_os = "macos")]
#[path = "system_macos.rs"]
mod backend;

#[cfg(target_os = "linux")]
#[path = "system_linux.rs"]
mod backend;

#[cfg(target_os = "windows")]
#[path = "system_windows.rs"]
mod backend;

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
compile_error!("Tenca supports macOS, Linux and Windows only");

pub use backend::{permission, probe, record, start, microphone_permission, Stream};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sink_round_trips_and_wraps() {
        let sink = SampleSink::new();
        sink.extend(&[1.0, 2.0, 3.0]);
        assert_eq!(sink.take(), vec![1.0, 2.0, 3.0]);
        assert!(sink.take().is_empty());

        let chunk: Vec<f32> = (0..10_000).map(|index| index as f32).collect();
        let mut pushed = 0;
        let mut popped = Vec::new();
        while pushed < RING_CAPACITY + 5000 {
            sink.extend(&chunk);
            pushed += chunk.len();
            if pushed % 25_000 == 0 {
                popped.extend(sink.take());
            }
        }
        popped.extend(sink.take());
        assert!((0..10_000).all(|index| popped[index] == index as f32));
        assert!(popped.len() > RING_CAPACITY);
    }

    #[test]
    fn sink_drops_what_does_not_fit() {
        let sink = SampleSink::new();
        let chunk = vec![0.5; RING_CAPACITY + 1000];
        sink.extend(&chunk);
        assert_eq!(sink.take().len(), RING_CAPACITY);
        assert!(sink.take().is_empty());
    }
}
