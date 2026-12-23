//! One budget per load, including retries. Never reuse it for later seeks.
use std::sync::{
    atomic::{AtomicBool, AtomicU8, Ordering},
    Arc,
};
use std::time::{Duration, Instant};

static LOG: std::sync::OnceLock<fn(String)> = std::sync::OnceLock::new();
pub fn set_logger(f: fn(String)) {
    let _ = LOG.set(f);
}
pub const MAX_WAIT: Duration = Duration::from_secs(30);
pub const SOURCE: u8 = 0;
pub const ADDON: u8 = 1;
pub const ALTERNATE: u8 = 2;
pub const AUDIO: u8 = 3;
pub const DECODE: u8 = 4;

/// Public-facing categories only. Never expose signed playback URLs in logs or UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetworkFault {
    Denied,
    Limited,
    Timeout,
    Interrupted,
}

#[derive(Debug)]
pub struct Progress {
    network: std::sync::Mutex<Option<NetworkFault>>,
    standby: AtomicBool,
    since: Instant,
    stage: AtomicU8,
    stopped: Arc<AtomicBool>,
}
impl Progress {
    pub fn new(stopped: Arc<AtomicBool>) -> Self {
        Self {
            network: std::sync::Mutex::default(),
            standby: AtomicBool::new(false),
            since: Instant::now(),
            stage: AtomicU8::new(SOURCE),
            stopped,
        }
    }
    pub fn set_network_fault(&self, fault: Option<NetworkFault>) {
        *self.network.lock().unwrap_or_else(|e| e.into_inner()) = fault;
    }
    pub fn network_fault(&self) -> Option<NetworkFault> {
        *self.network.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub fn set_standby(&self, value: bool) {
        self.standby.store(value, Ordering::Release);
    }
    pub fn standby(&self) -> bool {
        self.standby.load(Ordering::Acquire)
    }
    /// The initial load has a deadline. An active stream can play for hours.
    pub fn aborted(&self) -> bool {
        self.stopped.load(Ordering::Acquire)
    }
    pub fn expired(&self) -> bool {
        self.since.elapsed() >= MAX_WAIT
    }
    pub fn cancelled(&self) -> bool {
        self.stopped.load(Ordering::Acquire) || self.expired()
    }
    pub fn at(&self, stage: u8) {
        if self.stage.swap(stage, Ordering::Relaxed) != stage {
            self.report("phase");
        }
    }
    pub fn stage(&self) -> u8 {
        self.stage.load(Ordering::Relaxed)
    }
    pub fn report(&self, outcome: &str) {
        let stage = match self.stage() {
            ADDON => "addon",
            ALTERNATE => "alternate",
            AUDIO => "audio",
            DECODE => "decode",
            _ => "source",
        };
        if let Some(log) = LOG.get() {
            log(format!(
                "load {} {} elapsed_ms={}",
                outcome,
                stage,
                self.since.elapsed().as_millis()
            ));
        }
    }
}
thread_local! {static ACTIVE: std::cell::RefCell<Option<Arc<Progress>>>=const{std::cell::RefCell::new(None)};}
pub fn run<T>(state: Arc<Progress>, work: impl FnOnce() -> T) -> T {
    struct Restore(Option<Arc<Progress>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            ACTIVE.with(|slot| slot.replace(self.0.take()));
        }
    }
    let _restore = Restore(ACTIVE.with(|slot| slot.replace(Some(state))));
    work()
}
pub fn timeout(normal: Duration) -> Duration {
    ACTIVE.with(|slot| {
        slot.borrow().as_ref().map_or(normal, |state| {
            let remaining = if state.stopped.load(Ordering::Acquire) {
                Duration::ZERO
            } else {
                MAX_WAIT.saturating_sub(state.since.elapsed())
            };
            remaining.min(normal).max(Duration::from_millis(1))
        })
    })
}
pub fn stopped() -> bool {
    ACTIVE.with(|slot| slot.borrow().as_ref().is_some_and(|p| p.cancelled()))
}
pub fn phase(stage: u8) {
    ACTIVE.with(|slot| {
        if let Some(p) = slot.borrow().as_ref() {
            p.at(stage)
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn timeout_shrinks_and_is_scoped() {
        let mut state = Progress::new(Arc::default());
        state.since = Instant::now() - (MAX_WAIT - Duration::from_secs(1));
        run(Arc::new(state), || {
            assert!(timeout(Duration::from_secs(15)) <= Duration::from_secs(1))
        });
        assert_eq!(timeout(Duration::from_secs(15)), Duration::from_secs(15));
    }
    #[test]
    fn cancellation_blocks_the_fallback() {
        let stop: Arc<AtomicBool> = Arc::default();
        run(Arc::new(Progress::new(stop.clone())), || {
            assert!(!stopped());
            stop.store(true, Ordering::Release);
            assert!(stopped());
        });
        assert!(!stopped());
    }
}
