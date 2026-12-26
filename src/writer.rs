//! Serialized, coalescing persistence. At most one pending snapshot per file.
use std::io::{self, ErrorKind};
use std::sync::{Condvar, Mutex, OnceLock};
type Job = Box<dyn FnOnce() -> io::Result<()> + Send>;
pub const LIBRARY: usize = 0;
pub const SESSION: usize = 1;
#[derive(Default)]
struct State {
    running: bool,
    jobs: [Option<Job>; 2],
    results: [Option<Result<(), ErrorKind>>; 2],
}
#[derive(Default)]
pub struct Writer {
    state: Mutex<State>,
    idle: Condvar,
}
pub fn disk() -> &'static Writer {
    static DISK: OnceLock<Writer> = OnceLock::new();
    DISK.get_or_init(Writer::default)
}
impl Writer {
    pub fn push(&'static self, slot: usize, job: impl FnOnce() -> io::Result<()> + Send + 'static) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.jobs[slot] = Some(Box::new(job));
        if state.running {
            return;
        }
        state.running = true;
        drop(state);
        if std::thread::Builder::new()
            .name("nabytune-save".into())
            .spawn(move || self.run())
            .is_err()
        {
            self.run();
        }
    }
    fn run(&self) {
        let mut first = 0;
        loop {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let slot = if state.jobs[first].is_some() { first } else { 1 - first };
            let Some(job) = state.jobs[slot].take() else {
                state.running = false;
                self.idle.notify_all();
                return;
            };
            drop(state);
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job))
                .map_err(|_| ErrorKind::Other)
                .and_then(|r| r.map_err(|e| e.kind()));
            self.state.lock().unwrap_or_else(|e| e.into_inner()).results[slot] = Some(result);
            first = 1 - slot;
        }
    }
    pub fn result(&self, slot: usize) -> Option<Result<(), ErrorKind>> {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).results[slot].take()
    }
    pub fn flush(&self) {
        let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        drop(
            self.idle
                .wait_while(state, |state| state.running)
                .unwrap_or_else(|e| e.into_inner()),
        );
    }
}
/// Write beside the target. Never truncate a working copy in place.
pub fn atomic_write(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(dir) = path.parent() { std::fs::create_dir_all(dir)?; }
    let mut name = path.as_os_str().to_owned();
    name.push(format!(".{}.tmp", std::process::id()));
    let tmp = std::path::PathBuf::from(name);
    let mut options = std::fs::OpenOptions::new();
    options.create(true).write(true).truncate(true);
    // Sessions are written here too: for this user alone, from the first byte.
    #[cfg(unix)]
    {
        let _ = std::fs::remove_file(&tmp);
        options.create_new(true);
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    }
    let mut file = options.open(&tmp)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    #[test]
    fn files_are_private() {
        use std::os::unix::fs::PermissionsExt as _;
        let path = std::env::temp_dir().join(format!("nabytune-writer-test-{}", std::process::id()));
        std::fs::write(&path, b"old").unwrap();
        atomic_write(&path, b"new").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"new");
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        std::fs::remove_file(&path).unwrap();
    }
    #[test]
    fn last_snapshot_wins_and_exit_drains_both_slots() {
        use std::sync::{mpsc::channel, Arc};
        let w: &'static Writer = Box::leak(Box::new(Writer::default()));
        let out = Arc::new(Mutex::new(vec![]));
        let (tx, rx) = channel();
        let (ready, block) = channel();
        w.push(LIBRARY, move || {
            ready.send(()).unwrap();
            rx.recv().unwrap();
            Ok(())
        });
        block.recv().unwrap();
        for n in 1..=3 {
            let o = out.clone();
            w.push(LIBRARY, move || {
                o.lock().unwrap().push(n);
                Ok(())
            });
        }
        w.push(SESSION, || Err(ErrorKind::PermissionDenied.into()));
        tx.send(()).unwrap();
        w.flush();
        assert_eq!(*out.lock().unwrap(), [3]);
        assert_eq!(w.result(LIBRARY), Some(Ok(())));
        assert_eq!(w.result(SESSION), Some(Err(ErrorKind::PermissionDenied)));
    }
}
