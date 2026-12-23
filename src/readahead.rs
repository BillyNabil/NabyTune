//! Bounded read-ahead of compressed media. Only the producer touches HTTP.
//! Neither the output callback nor the UI waits for this worker.
use std::collections::VecDeque;
use std::io;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Condvar, Mutex,
};
use std::time::{Duration, Instant};

use nabytune::loading::{self, NetworkFault, Progress};

pub(crate) const BLOCK: u64 = 32 * 1024;
const MAX_AHEAD: usize = 32; // 1 MiB including the next in-flight block
const NORMAL: u64 = 45;
const SLOW: u64 = 60;

struct Goal {
    bitrate: u64,
    extra: u8,
}

impl Goal {
    fn new(bitrate: Option<u64>, length: u64, duration: Duration) -> Self {
        let average = length.saturating_mul(8).checked_div(duration.as_secs());
        let bitrate = bitrate.filter(|n| *n > 0).or(average).unwrap_or(128_000).clamp(16_000, 512_000);
        Self { bitrate, extra: 0 }
    }

    fn blocks(&self, standby: bool) -> usize {
        if standby {
            return 1;
        }
        let seconds = if self.extra > 0 { SLOW } else { NORMAL };
        ((self.bitrate * seconds).div_ceil(BLOCK * 8) as usize).clamp(1, MAX_AHEAD)
    }

    fn observed(&mut self, elapsed: Duration) {
        // Keep more headroom when a refill costs over half its playback time.
        if elapsed.as_secs_f64() * self.bitrate as f64 > (BLOCK * 4) as f64 {
            self.extra = MAX_AHEAD as u8;
        } else {
            self.extra = self.extra.saturating_sub(1);
        }
    }
}

#[derive(Default)]
struct Cache {
    head: u64,
    next: u64,
    ready: VecDeque<Vec<u8>>,
    failure: Option<NetworkFault>,
    epoch: Arc<AtomicBool>,
    closed: bool,
}

impl Cache {
    fn seek(&mut self, start: u64) {
        if start == self.head {
            return;
        }
        if (self.head..=self.next).contains(&start) {
            // Seeking within the buffered span needs no new request.
            while self.head < start {
                let Some(block) = self.ready.pop_front() else { break };
                self.head += block.len() as u64;
            }
            if self.head == start {
                return;
            }
        }
        // Any pending network operation belongs to the previous cursor.
        self.epoch.store(true, Ordering::Release);
        self.epoch = Arc::default();
        self.ready.clear();
        self.failure = None;
        self.head = start;
        self.next = start;
    }
}

#[derive(Default)]
struct Shared {
    cache: Mutex<Cache>,
    changed: Condvar,
}

impl Shared {
    fn close(&self) {
        let mut c = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        c.closed = true;
        c.epoch.store(true, Ordering::Release);
        self.changed.notify_all();
    }
}

// A decoder cannot be left asleep after the transfer thread exits unexpectedly.
struct Worker(Arc<Shared>);
impl Drop for Worker {
    fn drop(&mut self) {
        self.0.close();
    }
}

pub(crate) struct Ahead {
    length: u64,
    shared: Arc<Shared>,
    progress: Arc<Progress>,
}

impl Drop for Ahead {
    fn drop(&mut self) {
        // Drop is non-blocking even when a server is slow to respond.
        self.shared.close();
    }
}

impl Ahead {
    pub(crate) fn start(
        length: u64,
        bitrate: Option<u64>,
        duration: Duration,
        progress: Arc<Progress>,
        mut fetch: impl FnMut(u64, u64, &AtomicBool) -> Result<Vec<u8>, NetworkFault> + Send + 'static,
    ) -> io::Result<Self> {
        let shared = Arc::new(Shared::default());
        let worker = Worker(shared.clone());
        let load = progress.clone();
        std::thread::Builder::new().name("naby-audio-buffer".into()).spawn(move || {
            let state = &worker.0;
            let mut goal = Goal::new(bitrate, length, duration);
            let mut c = state.cache.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if c.closed || load.aborted() {
                    return;
                }
                if c.next >= length || c.failure.is_some() || c.ready.len() >= goal.blocks(load.standby()) {
                    c = state.changed.wait(c).unwrap_or_else(|e| e.into_inner());
                    continue;
                }
                let start = c.next;
                let end = start.saturating_add(BLOCK).min(length);
                let epoch = c.epoch.clone();
                drop(c);
                let before = Instant::now();
                let result = fetch(start, end - 1, &epoch);
                c = state.cache.lock().unwrap_or_else(|e| e.into_inner());
                if c.closed || !Arc::ptr_eq(&c.epoch, &epoch) {
                    continue;
                }
                match result {
                    Ok(bytes) if bytes.len() as u64 == end - start => {
                        goal.observed(before.elapsed());
                        c.ready.push_back(bytes);
                        c.next = end;
                    }
                    Ok(_) => c.failure = Some(NetworkFault::Interrupted),
                    Err(reason) => c.failure = Some(reason),
                }
                state.changed.notify_all();
            }
        })?;
        Ok(Self { length, shared, progress })
    }

    pub(crate) fn block(&self, start: u64) -> io::Result<Vec<u8>> {
        if start >= self.length || !start.is_multiple_of(BLOCK) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "invalid buffer position"));
        }
        let mut c = self.shared.cache.lock().unwrap_or_else(|e| e.into_inner());
        c.seek(start);
        self.shared.changed.notify_one();
        loop {
            if self.progress.aborted() || loading::stopped() {
                return Err(io::Error::other("playback cancelled"));
            }
            if let Some(bytes) = c.ready.pop_front() {
                c.head += bytes.len() as u64;
                self.shared.changed.notify_one();
                self.progress.set_network_fault(None);
                return Ok(bytes);
            }
            // Drain all playable bytes before surfacing a later error to the decoder.
            if let Some(reason) = c.failure.or(c.closed.then_some(NetworkFault::Interrupted)) {
                self.progress.set_network_fault(Some(reason));
                return Err(io::Error::other("audio transfer interrupted"));
            }
            (c, _) = self
                .shared
                .changed
                .wait_timeout(c, Duration::from_millis(100))
                .unwrap_or_else(|e| e.into_inner());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    fn load() -> Arc<Progress> {
        Arc::new(Progress::new(Arc::default()))
    }

    #[test]
    fn light_buffer_budget_and_priority() {
        let mut goal = Goal::new(Some(128_000), 1, Duration::ZERO);
        assert_eq!(goal.blocks(false), 22);
        goal.observed(Duration::from_secs(2));
        assert_eq!(goal.blocks(false), 30);
        assert_eq!(goal.blocks(true), 1);
        for _ in 0..MAX_AHEAD {
            goal.observed(Duration::from_millis(5));
        }
        assert_eq!(goal.blocks(false), 22);
        for rate in [0, 48_000, 256_000, u64::MAX] {
            let g = Goal::new(Some(rate), u64::MAX, Duration::ZERO);
            assert!(g.blocks(false) * BLOCK as usize <= 1024 * 1024);
        }
    }

    #[test]
    fn starts_after_first_block_and_buffers_during_a_stall() {
        let (tx, rx) = mpsc::channel();
        let (release, wait) = mpsc::channel();
        let ahead = Ahead::start(60 * BLOCK, Some(128_000), Duration::ZERO, load(), move |a, b, _| {
            let _ = tx.send(a);
            if a == BLOCK * 3 {
                wait.recv_timeout(Duration::from_secs(3)).unwrap();
            }
            Ok(vec![(a / BLOCK) as u8; (b - a + 1) as usize])
        })
        .unwrap();
        // Producer is blocked on the fourth block without any request by the decoder.
        for n in 0..4 {
            assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), n * BLOCK);
        }
        assert_eq!(ahead.block(0).unwrap()[0], 0);
        assert_eq!(ahead.block(2 * BLOCK).unwrap()[0], 2);
        release.send(()).unwrap();
        assert_eq!(ahead.block(3 * BLOCK).unwrap()[0], 3);
    }

    #[test]
    fn standby_is_bounded_and_promoted_when_it_plays() {
        let p = load();
        p.set_standby(true);
        let (tx, rx) = mpsc::channel();
        let ahead = Ahead::start(100 * BLOCK, Some(128_000), Duration::ZERO, p.clone(), move |a, b, _| {
            let _ = tx.send(a);
            Ok(vec![0; (b - a + 1) as usize])
        })
        .unwrap();
        assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), 0);
        assert!(rx.recv_timeout(Duration::from_millis(50)).is_err());
        p.set_standby(false);
        let _ = ahead.block(0).unwrap();
        for i in 1..=22 {
            assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), i * BLOCK);
        }
        assert!(rx.recv_timeout(Duration::from_millis(50)).is_err());
    }

    #[test]
    fn seek_discards_an_inflight_error_and_delivers_only_new_bytes() {
        let p = load();
        let (tx, rx) = mpsc::channel();
        let ahead = Ahead::start(16 * BLOCK + 5, None, Duration::ZERO, p.clone(), move |start, end, stop| {
            if start == 0 {
                tx.send(()).unwrap();
                let until = Instant::now() + Duration::from_secs(2);
                while !stop.load(Ordering::Acquire) && Instant::now() < until {
                    std::thread::sleep(Duration::from_millis(2));
                }
                return Err(NetworkFault::Denied);
            }
            Ok(vec![(start / BLOCK) as u8; (end - start + 1) as usize])
        })
        .unwrap();
        rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(ahead.block(16 * BLOCK).unwrap(), vec![16; 5]);
        assert!(ahead.block(16 * BLOCK + 5).is_err());
        assert_eq!(p.network_fault(), None);
        assert_eq!(ahead.block(BLOCK).unwrap()[0], 1);
    }

    #[test]
    fn a_later_refusal_does_not_discard_the_playable_prefix() {
        let p = load();
        let ahead = Ahead::start(2 * BLOCK, None, Duration::ZERO, p.clone(), |a, b, _| {
            if a == 0 {
                Ok(vec![1; (b - a + 1) as usize])
            } else {
                Err(NetworkFault::Denied)
            }
        })
        .unwrap();
        assert_eq!(ahead.block(0).unwrap()[0], 1);
        assert_eq!(p.network_fault(), None);
        assert!(ahead.block(BLOCK).is_err());
        assert_eq!(p.network_fault(), Some(NetworkFault::Denied));
    }

    #[test]
    fn eight_minutes_of_audio_are_contiguous_and_the_cache_stays_bounded() {
        let len = 480 * 16_000 + 13;
        let ahead = Ahead::start(len, Some(128_000), Duration::from_secs(480), load(), |a, b, _| {
            Ok((a..=b).map(|i| (i % 251) as u8).collect())
        })
        .unwrap();
        for start in (0..len).step_by(BLOCK as usize) {
            let data = ahead.block(start).unwrap();
            assert_eq!(data.len() as u64, BLOCK.min(len - start));
            assert!(data.iter().enumerate().all(|(i, byte)| *byte == ((start + i as u64) % 251) as u8));
            assert!(ahead.shared.cache.lock().unwrap().ready.len() <= MAX_AHEAD);
        }
    }
}
