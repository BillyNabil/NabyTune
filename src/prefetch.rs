//! Decoding ahead of the speakers.
//!
//! rodio pulls sound out of a source inside the output device's callback, on cpal's WASAPI
//! thread. With the decoder in that chain, every AAC packet was decoded (and its buffer
//! allocated) in the few milliseconds Windows gives the callback each period. On a busy PC
//! (a window dragged across the screen, a heavy app opening on a laptop, the CPU slowed while
//! NabyTune sits minimised) a packet that came late was a hole in the sound: the stutter and
//! the crackle.
//!
//! A `Prefetched` source decodes on a thread of its own, several seconds ahead, into a
//! ring the callback only copies out of. A hiccup on the decoding side now has seconds to
//! catch up instead of milliseconds. The callback's own thread is also given the priority
//! audio needs (see `boost_output_thread`): cpal 0.15 means to, but hands Windows a thread
//! id where a handle belongs, so its thread ran at normal priority.

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::Thread;
use std::time::{Duration, Instant};

/// What the decoding thread reads from: a decoder, packet by packet.
pub trait Decode: Send + 'static {
    /// Appends the next stretch of interleaved samples to `out`. False at the end.
    fn read_into(&mut self, out: &mut Vec<f32>) -> bool;
    /// The last packet failed, as distinct from reaching the end.
    fn failure(&self) -> Option<String> {
        None
    }
    /// Runs on the decoder worker. Long recovery paths stop at the next packet
    /// when the listener changes tracks or picks a different position.
    fn seek_to(&mut self, to: Duration, cancelled: &dyn Fn() -> bool) -> Result<(), String>;
}

/// Leave room for a slow byte range without delaying the first sample.
/// 48 kHz stereo gets ~5.46 s (2 MiB). Limit unusually large channel layouts.
const AHEAD_SECONDS: usize = 5;
const MAX_SAMPLES: usize = 1 << 20;
/// What's decoded before a track (or a seek) starts sounding, so it starts on music, not on
/// a gap.
const PRIME: Duration = Duration::from_millis(150);
/// The longest a start or a seek waits for that.
const PRIME_WAIT: Duration = Duration::from_millis(1500);
/// How many samples the callback copies out of the ring at a time.
const CHUNK: usize = 1024;

fn ring_capacity(samples_per_second: usize) -> usize {
    samples_per_second.saturating_mul(AHEAD_SECONDS).clamp(16 * CHUNK, MAX_SAMPLES).next_power_of_two()
}

/// A seek the callback asked for: which one, and where to.
struct SeekRequest {
    id: u64,
    to: Duration,
}

/// A seek the decoding thread carried out: which one, where the ring stood when it did (all
/// before is from the old place), and how it went.
struct SeekDone {
    id: u64,
    mark: usize,
    result: Result<(), String>,
}

struct Shared {
    /// Interleaved samples as f32 bits; its length is a power of two.
    ring: Box<[AtomicU32]>,
    mask: usize,
    /// Samples written by the decoding thread, and read by the callback, so far (wrapping).
    written: AtomicUsize,
    read: AtomicUsize,
    /// The decoder reached the end of the track: nothing comes after `written`.
    finished: AtomicBool,
    /// The source is gone: the decoding thread stops.
    stop: AtomicBool,
    // Only samples actually consumed by the output count. Underrun silence
    // and the distance skipped by a seek never advance this clock.
    rendered: AtomicU64,
    buffering: AtomicBool,
    requested: AtomicU64,
    failure: Mutex<Option<Failure>>,
    seek: Mutex<Option<SeekRequest>>,
    done: Mutex<Option<SeekDone>>,
    done_signal: Condvar,
}

impl Shared {
    fn buffered(&self) -> usize {
        self.written.load(Ordering::Acquire).wrapping_sub(self.read.load(Ordering::Acquire))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Failure {
    Decode,
    Seek,
}

/// The control thread can seek directly, even while the sink is paused. Neither
/// the device callback nor the control thread waits for network reads.
#[derive(Clone)]
pub struct Playhead {
    shared: Arc<Shared>,
    thread: Thread,
    per_second: u64,
}

impl Playhead {
    pub fn progress(&self) -> Duration {
        Duration::from_secs_f64(self.shared.rendered.load(Ordering::Acquire) as f64 / self.per_second as f64)
    }

    pub fn buffering(&self) -> bool {
        self.shared.buffering.load(Ordering::Acquire)
    }

    pub fn failure(&self) -> Option<Failure> {
        *self.shared.failure.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn seek(&self, to: Duration) -> u64 {
        let mut request = self.shared.seek.lock().unwrap_or_else(|e| e.into_inner());
        let id = self.shared.requested.fetch_add(1, Ordering::AcqRel) + 1;
        self.shared.buffering.store(true, Ordering::Release);
        *self.shared.failure.lock().unwrap_or_else(|e| e.into_inner()) = None;
        *request = Some(SeekRequest { id, to });
        self.thread.unpark();
        id
    }
}

/// A track decoded on its own thread, ahead of what plays.
pub struct Prefetched {
    shared: Arc<Shared>,
    decoder_thread: Thread,
    channels: u16,
    rate: u32,
    duration: Option<Duration>,
    /// Samples copied out of the ring, being handed over one at a time.
    chunk: Vec<f32>,
    at: usize,
    /// Emit a whole silent frame on underrun to preserve channel alignment.
    silence: u16,
    // A single packet after an underrun isn't enough to restart cleanly.
    recovering: bool,
    reserve: usize,
    delivered: u64,
    seeks: u64,
}

impl Prefetched {
    /// Starts decoding `decoder` (`channels` × `rate`, `duration` long when known) on a
    /// thread of its own, and waits for its first moments.
    #[cfg(test)]
    pub fn new(decoder: impl Decode, channels: u16, rate: u32, duration: Option<Duration>) -> Self {
        Self::try_new(decoder, channels, rate, duration).unwrap()
    }

    pub fn try_new(decoder: impl Decode, channels: u16, rate: u32, duration: Option<Duration>) -> Result<Self, String> {
        let channels = channels.max(1);
        let rate = rate.max(1);
        let per_second = rate as usize * channels as usize;
        let size = ring_capacity(per_second);
        let reserve = ((rate as f64 * PRIME.as_secs_f64()) as usize * channels as usize).clamp(1, size / 2);
        let shared = Arc::new(Shared {
            ring: (0..size).map(|_| AtomicU32::new(0)).collect(),
            mask: size - 1,
            written: AtomicUsize::new(0),
            read: AtomicUsize::new(0),
            finished: AtomicBool::new(false),
            stop: AtomicBool::new(false),
            rendered: AtomicU64::new(0),
            buffering: AtomicBool::new(false),
            requested: AtomicU64::new(0),
            failure: Mutex::new(None),
            seek: Mutex::new(None),
            done: Mutex::new(None),
            done_signal: Condvar::new(),
        });
        let feed = shared.clone();
        let handle = std::thread::Builder::new()
            .name("nabytune-decode".into())
            .spawn(move || {
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| decode(feed.clone(), decoder)));
                if result.is_err() {
                    *feed.failure.lock().unwrap_or_else(|e| e.into_inner()) = Some(Failure::Decode);
                    // No worker remains to acknowledge a pending seek.
                    feed.requested.store(0, Ordering::Release);
                    feed.finished.store(true, Ordering::Release);
                }
            })
            .map_err(|e| e.to_string())?;
        let source = Self {
            shared,
            decoder_thread: handle.thread().clone(),
            channels,
            rate,
            duration,
            chunk: Vec::with_capacity(CHUNK),
            at: 0,
            silence: 0,
            recovering: false,
            reserve,
            delivered: 0,
            seeks: 0,
        };
        source.prime();
        Ok(source)
    }
    /// Never wait on the decoder in the output callback.
    pub(crate) fn can_join(&self, outgoing: bool) -> bool {
        let finished = self.shared.finished.load(Ordering::Acquire);
        let buffered = self.shared.buffered();
        let ready = if outgoing { finished && buffered == 0 } else { buffered >= self.reserve || (finished && buffered > 0) };
        ready
            && self.shared.failure.try_lock().is_ok_and(|error| error.is_none())
            && self.shared.requested.load(Ordering::Acquire) == self.seeks
    }

    pub fn playhead(&self) -> Playhead {
        Playhead {
            shared: self.shared.clone(),
            thread: self.decoder_thread.clone(),
            per_second: self.rate as u64 * self.channels as u64,
        }
    }

    fn discard_before(&mut self, id: u64, mark: usize) {
        self.shared.read.store(mark, Ordering::Release);
        self.chunk.clear();
        self.at = 0;
        self.silence = 0;
        self.recovering = false;
        self.seeks = id;
        self.decoder_thread.unpark();
    }

    /// Waits (a little) until the first moments are decoded, or the track ended before that.
    fn prime(&self) {
        let deadline = Instant::now() + PRIME_WAIT;
        while self.shared.buffered() < self.reserve && !self.shared.finished.load(Ordering::Acquire) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Copies what's in the ring (up to a chunk) into `chunk`. Whether anything came.
    fn refill(&mut self) -> bool {
        let shared = &self.shared;
        let written = shared.written.load(Ordering::Acquire);
        let read = shared.read.load(Ordering::Relaxed);
        let n = written.wrapping_sub(read).min(CHUNK);
        self.chunk.clear();
        for i in 0..n {
            self.chunk.push(f32::from_bits(shared.ring[read.wrapping_add(i) & shared.mask].load(Ordering::Relaxed)));
        }
        shared.read.store(read.wrapping_add(n), Ordering::Release);
        if n < CHUNK / 2 {
            // Running low: the decoding thread may be napping on a full ring.
            self.decoder_thread.unpark();
        }
        self.at = 0;
        n > 0
    }
}

impl Drop for Prefetched {
    fn drop(&mut self) {
        // Never waits: the decoding thread sees this and lets go of the decoder itself.
        self.shared.stop.store(true, Ordering::Release);
        self.decoder_thread.unpark();
    }
}

impl Iterator for Prefetched {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        boost_output_thread();
        if self.silence > 0 {
            self.silence -= 1;
            return Some(0.0);
        }
        let requested = self.shared.requested.load(Ordering::Acquire);
        if requested != 0 && requested != self.seeks {
            // A late result for an earlier drag of the seek bar cannot release
            // samples from that position into a newer request.
            let mark = self.shared.done.try_lock().ok().and_then(|done| done.as_ref().filter(|d| d.id == requested).map(|d| d.mark));
            let Some(mark) = mark else {
                self.silence = self.channels - 1;
                return Some(0.0);
            };
            self.discard_before(requested, mark);
        }
        if self.at >= self.chunk.len() {
            // Never sleep or block the device. Let the decoder refill a small
            // reserve instead of rapidly alternating audio with silence. Always
            // drain the final partial packet, even when shorter than the reserve.
            if self.recovering && !self.shared.finished.load(Ordering::Acquire) && self.shared.buffered() < self.reserve {
                self.silence = self.channels - 1;
                return Some(0.0);
            }
            if !self.refill() {
                if self.shared.finished.load(Ordering::Acquire) && self.shared.buffered() == 0 {
                    return None;
                }
                self.shared.buffering.store(true, Ordering::Release);
                self.recovering = true;
                self.silence = self.channels - 1;
                return Some(0.0);
            }
            self.recovering = false;
        }
        if self.at == 0 {
            self.shared.buffering.store(false, Ordering::Release);
        }
        let sample = self.chunk[self.at];
        self.at += 1;
        // Only this callback writes the counter. A store avoids an atomic
        // read-modify-write on every sample.
        self.delivered = self.delivered.wrapping_add(1);
        self.shared.rendered.store(self.delivered, Ordering::Release);
        Some(sample)
    }
}

impl rodio::Source for Prefetched {
    fn current_frame_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> u16 {
        self.channels
    }
    fn sample_rate(&self) -> u32 {
        self.rate
    }
    fn total_duration(&self) -> Option<Duration> {
        self.duration
    }

    /// Synchronous Source API for direct consumers. The player itself sends
    /// seeks via Playhead, outside the real-time callback.
    fn try_seek(&mut self, pos: Duration) -> Result<(), rodio::source::SeekError> {
        let id = self.playhead().seek(pos);
        let deadline = Instant::now() + PRIME_WAIT * 2;
        let mut done = self.shared.done.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if let Some(d) = done.as_ref().filter(|d| d.id == id) {
                let (mark, result) = (d.mark, d.result.clone());
                drop(done);
                self.discard_before(id, mark);
                self.prime();
                return result.map_err(|e| rodio::source::SeekError::Other(Box::new(std::io::Error::other(e))));
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(rodio::source::SeekError::Other(Box::new(std::io::Error::other("the decoder didn't answer the seek"))));
            }
            done = self.shared.done_signal.wait_timeout(done, left).unwrap_or_else(|e| e.into_inner()).0;
        }
    }
}

/// The decoding thread: keeps the ring full, and seeks when asked.
fn decode(shared: Arc<Shared>, mut decoder: impl Decode) {
    boost_decoder_thread();
    let size = shared.ring.len();
    // Decoded, not yet in the ring.
    let mut pending: Vec<f32> = Vec::with_capacity(8192);
    let mut pending_at = 0usize;
    loop {
        if shared.stop.load(Ordering::Acquire) {
            return;
        }
        let request = shared.seek.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(SeekRequest { id, to }) = request {
            let cancelled = || shared.stop.load(Ordering::Acquire) || shared.requested.load(Ordering::Acquire) != id;
            let result = decoder.seek_to(to, &cancelled);
            #[cfg(windows)]
            if result.is_err() && !cancelled() {
                log(format!("seek at {} ms: failed after recovery", to.as_millis()));
            }
            pending.clear();
            pending_at = 0;
            // Serialize publication with Playhead::seek, never the decoding itself.
            // An obsolete error must not stop a newer seek that is still pending.
            let _requests = shared.seek.lock().unwrap_or_else(|e| e.into_inner());
            if cancelled() {
                continue;
            }
            *shared.failure.lock().unwrap_or_else(|e| e.into_inner()) = result.is_err().then_some(Failure::Seek);
            shared.finished.store(result.is_err(), Ordering::Release);
            let mark = shared.written.load(Ordering::Acquire);
            *shared.done.lock().unwrap_or_else(|e| e.into_inner()) = Some(SeekDone { id, mark, result });
            shared.done_signal.notify_all();
            continue;
        }
        if pending_at >= pending.len() {
            pending.clear();
            pending_at = 0;
            if !shared.finished.load(Ordering::Acquire) && !decoder.read_into(&mut pending) {
                // A range read from the previous position can fail while a
                // new seek is queued. Give that request a chance to recover.
                let requests = shared.seek.lock().unwrap_or_else(|e| e.into_inner());
                if requests.is_some() {
                    continue;
                }
                if decoder.failure().is_some() {
                    *shared.failure.lock().unwrap_or_else(|e| e.into_inner()) = Some(Failure::Decode);
                }
                shared.finished.store(true, Ordering::Release);
            }
            if shared.finished.load(Ordering::Acquire) {
                // Nothing more to decode: wait for a seek back, or the end.
                std::thread::park_timeout(Duration::from_millis(200));
                continue;
            }
        }
        let written = shared.written.load(Ordering::Relaxed);
        let free = size - written.wrapping_sub(shared.read.load(Ordering::Acquire)).min(size);
        if free < CHUNK.min(pending.len() - pending_at) {
            // Full: a nap, cut short when the callback runs low or a seek comes.
            std::thread::park_timeout(Duration::from_millis(40));
            continue;
        }
        let n = free.min(pending.len() - pending_at);
        for (i, sample) in pending[pending_at..pending_at + n].iter().enumerate() {
            shared.ring[written.wrapping_add(i) & shared.mask].store(sample.to_bits(), Ordering::Relaxed);
        }
        pending_at += n;
        shared.written.store(written.wrapping_add(n), Ordering::Release);
    }
}

/// To the audio engine's log (%TEMP%\nabytune-proto.log); kept here so the examples that
/// decode without the engine still build.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn log(line: String) {
    #[cfg(windows)]
    {
        use std::io::Write as _;
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(std::env::temp_dir().join("nabytune-proto.log")) {
            let _ = writeln!(f, "{:?} {line}", std::time::SystemTime::now());
        }
    }
    #[cfg(not(windows))]
    {
        let _ = line;
    }
}

thread_local! {
    static BOOSTED: Cell<bool> = const { Cell::new(false) };
}

/// Once per thread: the output callback's thread gets real-time priority from Windows'
/// multimedia scheduler (MMCSS, "Pro Audio"), as audio apps' are, and time-critical priority.
fn boost_output_thread() {
    if BOOSTED.with(|b| b.replace(true)) {
        return;
    }
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Threading::{AvSetMmThreadCharacteristicsW, GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_TIME_CRITICAL};
        // No allocation, formatting or log file I/O on the output callback.
        const TASK: &[u16] = &[80, 114, 111, 32, 65, 117, 100, 105, 111, 0]; // "Pro Audio"
        let mut index = 0u32;
        AvSetMmThreadCharacteristicsW(TASK.as_ptr(), &mut index);
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
    }
}

/// The decoding thread runs above the apps around it, so a busy PC doesn't starve it.
fn boost_decoder_thread() {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST};
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
    }
}

/// Asks Windows not to slow NabyTune down when it's minimised or behind other windows
/// (EcoQoS, "efficiency mode"): on a laptop, a throttled player was a crackling one. Also
/// keeps its timers as precise as it asks while hidden.
pub fn keep_full_speed() {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Threading::{
            GetCurrentProcess, ProcessPowerThrottling, SetProcessInformation, PROCESS_POWER_THROTTLING_CURRENT_VERSION,
            PROCESS_POWER_THROTTLING_EXECUTION_SPEED, PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION, PROCESS_POWER_THROTTLING_STATE,
        };
        let state = PROCESS_POWER_THROTTLING_STATE {
            Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
            ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED | PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION,
            // Both controlled, neither on: full speed, and timers kept.
            StateMask: 0,
        };
        let ok = SetProcessInformation(
            GetCurrentProcess(),
            ProcessPowerThrottling,
            &state as *const PROCESS_POWER_THROTTLING_STATE as *const core::ffi::c_void,
            std::mem::size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
        );
        log(format!("power throttling off: {}", ok != 0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rodio::Source as _;

    /// A track that counts: sample n is n (as f32), `len` of them, in packets of `packet`.
    struct Counting {
        at: usize,
        len: usize,
        packet: usize,
        /// Each packet takes this long to decode.
        slow: Duration,
    }

    impl Decode for Counting {
        fn read_into(&mut self, out: &mut Vec<f32>) -> bool {
            if self.at >= self.len {
                return false;
            }
            std::thread::sleep(self.slow);
            let end = (self.at + self.packet).min(self.len);
            out.extend((self.at..end).map(|n| n as f32));
            self.at = end;
            true
        }
        fn seek_to(&mut self, to: Duration, _: &dyn Fn() -> bool) -> Result<(), String> {
            // 1000 samples a second, one channel.
            self.at = (to.as_millis() as usize).min(self.len);
            Ok(())
        }
    }

    fn counting(len: usize) -> Counting {
        Counting { at: 0, len, packet: 1024, slow: Duration::ZERO }
    }

    /// The next sample, pulled no faster than the decoder gives them (a test runs far ahead
    /// of real time, where the ring would run dry).
    fn pull(source: &mut Prefetched) -> Option<f32> {
        if source.at >= source.chunk.len() {
            let deadline = Instant::now() + Duration::from_secs(5);
            while source.shared.buffered() == 0 && !source.shared.finished.load(Ordering::Acquire) && Instant::now() < deadline {
                std::thread::sleep(Duration::from_micros(200));
            }
        }
        source.next()
    }

    fn rest(source: &mut Prefetched) -> Vec<f32> {
        std::iter::from_fn(|| pull(source)).collect()
    }

    #[test]
    fn plays_every_sample_in_order_then_ends() {
        let mut source = Prefetched::new(counting(100_000), 1, 1000, None);
        let out = rest(&mut source);
        assert_eq!(out.len(), 100_000);
        assert!(out.iter().enumerate().all(|(i, s)| *s == i as f32));
    }

    #[test]
    fn starts_on_music_not_silence() {
        let mut source = Prefetched::new(Counting { slow: Duration::from_millis(2), ..counting(50_000) }, 1, 1000, None);
        assert_eq!(source.next(), Some(0.0));
        assert_eq!(source.next(), Some(1.0));
        assert!(!source.playhead().buffering());
    }

    #[test]
    fn seeks_forward_and_back() {
        let mut source = Prefetched::new(counting(100_000), 1, 1000, None);
        for _ in 0..10 {
            pull(&mut source);
        }
        source.try_seek(Duration::from_millis(40_000)).unwrap();
        assert_eq!(pull(&mut source), Some(40_000.0));
        assert_eq!(pull(&mut source), Some(40_001.0));
        source.try_seek(Duration::from_millis(5)).unwrap();
        assert_eq!(pull(&mut source), Some(5.0));
        // And on to the end from there, every sample.
        let rest = rest(&mut source);
        assert_eq!(rest, (6..100_000).map(|n| n as f32).collect::<Vec<_>>());
    }

    #[test]
    fn seeks_after_the_decoder_finished() {
        let mut source = Prefetched::new(counting(3000), 1, 1000, None);
        std::thread::sleep(Duration::from_millis(50));
        assert!(source.shared.finished.load(Ordering::Acquire));
        source.try_seek(Duration::from_millis(2990)).unwrap();
        assert_eq!(rest(&mut source), (2990..3000).map(|n| n as f32).collect::<Vec<_>>());
    }

    #[test]
    fn a_dry_ring_preserves_music_and_does_not_count_silence() {
        // Keep the second packet out of the ring until the first has drained.
        struct Delayed(std::sync::mpsc::Receiver<()>);
        impl Decode for Delayed {
            fn read_into(&mut self, out: &mut Vec<f32>) -> bool {
                if self.0.recv().is_err() {
                    return false;
                }
                out.extend((1..=200).map(|n| n as f32));
                true
            }
            fn seek_to(&mut self, _: Duration, _: &dyn Fn() -> bool) -> Result<(), String> {
                Ok(())
            }
        }
        let (tx, rx) = std::sync::mpsc::channel();
        tx.send(()).unwrap();
        let mut source = Prefetched::new(Delayed(rx), 1, 1000, None);
        let head = source.playhead();
        for _ in 0..200 { source.next(); }
        for _ in 0..50 { assert_eq!(source.next(), Some(0.0)); }
        assert!(head.buffering());
        assert_eq!(head.progress(), Duration::from_millis(200));
        tx.send(()).unwrap();
        drop(tx);
        assert_eq!(pull(&mut source), Some(1.0));
        assert_eq!(head.progress(), Duration::from_millis(201));
        assert!(!head.buffering());
    }

    #[test]
    fn headroom_is_bounded_for_high_sample_rates() {
        assert_eq!(ring_capacity(48_000 * 2), 524_288);
        for samples in [1, 44_100 * 2, 192_000 * 8, usize::MAX] {
            let size = ring_capacity(samples);
            assert!(size.is_power_of_two() && size <= MAX_SAMPLES);
        }
    }

    #[test]
    fn small_packets_after_a_stall_wait_for_reserve_then_drain_the_tail() {
        struct Packets(std::sync::mpsc::Receiver<usize>);
        impl Decode for Packets {
            fn read_into(&mut self, out: &mut Vec<f32>) -> bool {
                let Ok(n) = self.0.recv() else { return false };
                out.resize(n, 1.0);
                true
            }
            fn seek_to(&mut self, _: Duration, _: &dyn Fn() -> bool) -> Result<(), String> { Ok(()) }
        }
        let (tx, rx) = std::sync::mpsc::channel();
        tx.send(200).unwrap();
        let mut source = Prefetched::new(Packets(rx), 2, 500, None);
        let head = source.playhead();
        let wait_for = |n| {
            let end = Instant::now() + Duration::from_secs(2);
            while head.shared.buffered() < n && Instant::now() < end { std::thread::yield_now(); }
            assert!(head.shared.buffered() >= n);
        };
        for _ in 0..200 { assert_eq!(source.next(), Some(1.0)); }
        for _ in 0..10 { assert_eq!(source.next(), Some(0.0)); }
        tx.send(20).unwrap();
        wait_for(20);
        for _ in 0..10 { assert_eq!(source.next(), Some(0.0)); }
        assert_eq!(head.progress(), Duration::from_millis(200));
        assert!(head.buffering());
        tx.send(140).unwrap();
        wait_for(160);
        for _ in 0..160 { assert_eq!(source.next(), Some(1.0)); }
        assert!(!head.buffering());
        for _ in 0..2 { assert_eq!(source.next(), Some(0.0)); }
        tx.send(10).unwrap();
        drop(tx);
        let end = Instant::now() + Duration::from_secs(2);
        while !head.shared.finished.load(Ordering::Acquire) && Instant::now() < end { std::thread::yield_now(); }
        for _ in 0..10 { assert_eq!(source.next(), Some(1.0)); }
        assert_eq!(source.next(), None);
        assert_eq!(head.progress(), Duration::from_millis(370));
    }

    #[test]
    fn latest_async_seek_wins_without_counting_skipped_samples() {
        let mut source = Prefetched::new(counting(100_000), 1, 1000, None);
        let head = source.playhead();
        pull(&mut source);
        head.seek(Duration::from_secs(40));
        head.seek(Duration::from_secs(7));
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            assert!(Instant::now() < deadline);
            match source.next() {
                Some(0.0) => std::thread::yield_now(),
                sample => { assert_eq!(sample, Some(7000.0)); break; }
            }
        }
        assert_eq!(head.progress(), Duration::from_millis(2));
    }

    #[test]
    fn a_late_failed_seek_cannot_interrupt_its_replacement() {
        use std::sync::mpsc::{channel, Receiver, Sender};

        struct Delayed(Counting, Sender<()>, Receiver<()>);
        impl Decode for Delayed {
            fn read_into(&mut self, out: &mut Vec<f32>) -> bool {
                self.0.read_into(out)
            }

            fn seek_to(&mut self, to: Duration, cancelled: &dyn Fn() -> bool) -> Result<(), String> {
                if to == Duration::from_secs(40) {
                    self.1.send(()).unwrap();
                    self.2.recv_timeout(Duration::from_secs(2)).unwrap();
                    assert!(cancelled());
                    return Err("old request failed".into());
                }
                self.0.seek_to(to, cancelled)
            }
        }

        let (entered, waiting) = channel();
        let (resume, wait) = channel();
        let mut source = Prefetched::new(Delayed(counting(100_000), entered, wait), 1, 1000, None);
        let head = source.playhead();
        head.seek(Duration::from_secs(40));
        waiting.recv_timeout(Duration::from_secs(2)).unwrap();
        head.seek(Duration::from_secs(3));
        resume.send(()).unwrap();
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            assert!(Instant::now() < deadline);
            assert_eq!(head.failure(), None);
            match source.next() {
                Some(0.0) => std::thread::yield_now(),
                sample => { assert_eq!(sample, Some(3000.0)); break; }
            }
        }
        assert_eq!(head.progress(), Duration::from_millis(1));
    }

    #[test]
    fn the_decoding_thread_stops_with_the_source() {
        let source = Prefetched::new(counting(10_000_000), 2, 48_000, None);
        let shared = source.shared.clone();
        drop(source);
        let deadline = Instant::now() + Duration::from_secs(2);
        // The thread holds the other reference until it returns.
        while Arc::strong_count(&shared) > 1 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(Arc::strong_count(&shared), 1);
    }
}
