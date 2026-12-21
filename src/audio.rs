//! The audio engine: one thread owning the output device (WASAPI through
//! cpal) and a rodio sink fed by symphonia's AAC decoder, which runs ahead on a
//! thread of its own (prefetch.rs). The UI talks to it with commands and reads a
//! shared status; it never blocks on audio.
//!
//! Output goes to Windows' default playback device and follows it: when the listener picks
//! other speakers or headphones (or the device in use goes away), the track carries on there,
//! from where it was.

use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rodio::cpal::traits::HostTrait;
use rodio::{Device, DeviceTrait, OutputStream, OutputStreamHandle, Sink, Source};

use crate::decoder::{AudioSource, Opener};
use crate::prefetch::{Failure, Playhead, Prefetched};
use crate::eq;

enum Command {
    // Stop the old track as soon as another load begins, including failed loads.
    Reset(u64),
    Load { generation: u64, input: Input, volume: f32, play: bool, fade: Duration, at: Duration },
    Play,
    Pause,
    Seek(Duration),
    Mute(bool),
    /// The playing track's volume, as normalisation is switched on or off.
    Volume(f32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    Output,
    Decode,
    Seek,
}

#[derive(Clone, Default)]
pub struct Status {
    /// Which load this status is about.
    pub generation: u64,
    pub position: Duration,
    pub duration: Option<Duration>,
    /// The loaded track played to its end.
    pub ended: bool,
    pub error: Option<Fault>,
    pub ready: bool,
    pub buffering: bool,
    /// Music actually consumed, monotonically increasing across seeks and device changes.
    pub progress: Duration,
}

/// Diagnostics to %TEMP%\nabytune-proto.log.
pub fn log(line: impl AsRef<str>) {
    use std::io::Write as _;
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(std::env::temp_dir().join("nabytune-proto.log")) {
        let _ = writeln!(f, "{:?} {}", std::time::SystemTime::now(), line.as_ref());
    }
}

pub struct Audio {
    commands: Sender<Command>,
    status: Arc<Mutex<Status>>,
    eq: Arc<eq::Params>,
    bridge: Bridge,
}

/// A song fading out under the next: its sink, when the fade began, how long it takes, and
/// the volume it began at.
struct Fading {
    sink: Sink,
    _input: Option<Input>,
    from: Instant,
    length: Duration,
    start: f32,
}

/// The open output: the device it plays on, and its stream (closed when this is dropped).
struct Output {
    device: Device,
    _stream: OutputStream,
    handle: OutputStreamHandle,
}

/// How often Windows' default playback device is looked at.
const WATCH: Duration = Duration::from_secs(1);
/// A track that should be playing but hasn't moved for this long has lost its device (one
/// that was unplugged, or whose format was changed in Windows' sound settings): the output is
/// opened again.
const STALL: Duration = Duration::from_secs(2);

/// Windows' default playback device, opened. None when there's none, or it won't open.
fn open_output() -> Option<Output> {
    let device = rodio::cpal::default_host().default_output_device()?;
    let name = device.name().unwrap_or_default();
    match OutputStream::try_from_device(&device) {
        Ok((stream, handle)) => {
            log(format!("output device open: {name}"));
            Some(Output { device, _stream: stream, handle })
        }
        Err(e) => {
            log(format!("output device {name} won't open: {e}"));
            None
        }
    }
}

/// Whether two handles are the same device (by its Windows endpoint id).
fn same_device(a: &Device, b: &Device) -> bool {
    #[cfg(windows)]
    {
        use rodio::cpal::platform::DeviceInner;
        #[allow(irrefutable_let_patterns)]
        if let (DeviceInner::Wasapi(a), DeviceInner::Wasapi(b)) = (a.as_inner(), b.as_inner()) {
            return a == b;
        }
    }
    a.name().ok() == b.name().ok()
}

/// Probe and prime on a background worker before sending the source to the
/// engine. Device changes and failed seeks can re-open this same recording.
/// Dropping the input (including a fade-out) cancels remaining range reads.
pub struct Input {
    primed: Option<Prefetched>,
    reopen: Opener,
    cancel: Arc<AtomicBool>,
    pub duration: Option<Duration>,
    pub quality: String,
}

impl Input {
    pub fn prepare(cancel: Arc<AtomicBool>, reopen: impl Fn() -> Result<AudioSource, String> + Send + Sync + 'static) -> Result<Self, String> {
        let reopen: Opener = Arc::new(reopen);
        let (primed, quality) = Self::prime(reopen.clone())?;
        let duration = primed.total_duration();
        Ok(Self { primed: Some(primed), reopen, cancel, duration, quality })
    }

    // The receiver belongs only to this load. Reset or Load drops it and
    // cancels reads via Input::drop, even if the device changes again.
    fn reprime(&self) -> std::sync::mpsc::Receiver<Result<Prefetched, Fault>> {
        let (tx, rx) = channel();
        let open = self.reopen.clone();
        let _ = std::thread::Builder::new().name("nabytune-reopen".into()).spawn(move || {
            let result = Input::prime(open).map(|(source, _)| source).map_err(|_| Fault::Decode);
            let _ = tx.send(result);
        });
        rx
    }

    fn prime(open: Opener) -> Result<(Prefetched, String), String> {
        let decoder = AudioSource::from_opener(open)?;
        let (channels, rate, duration) = (decoder.channels(), decoder.sample_rate(), decoder.total_duration());
        let quality = decoder.quality.clone();
        Ok((Prefetched::try_new(decoder, channels, rate, duration)?, quality))
    }
}

impl Drop for Input {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}

/// One hand-off, tied to the current generation and the exact prepared
/// Input. The old source is reclaimed on the engine thread, never dropped
/// in the audio callback. No network, allocations or blocking waits at EOF.
struct Handoff {
    generation: u64,
    token: Arc<AtomicBool>,
    source: Prefetched,
    crossed: Option<Playhead>,
}
type Bridge = Arc<Mutex<Option<Handoff>>>;
struct Joined {
    inner: Prefetched,
    generation: u64,
    bridge: Bridge,
}
impl Iterator for Joined {
    type Item = f32;
    fn next(&mut self) -> Option<f32> {
        if let Some(sample) = self.inner.next() {
            return Some(sample);
        }
        let mut guard = self.bridge.try_lock().ok()?;
        let pending = guard.as_mut()?;
        if pending.generation != self.generation
            || pending.crossed.is_some()
            || pending.token.load(Ordering::Acquire)
            || !self.inner.can_join(true)
            || !pending.source.can_join(false)
            || self.inner.channels() != pending.source.channels()
            || self.inner.sample_rate() != pending.source.sample_rate()
        {
            return None;
        }
        std::mem::swap(&mut self.inner, &mut pending.source);
        pending.crossed = Some(self.inner.playhead());
        self.generation = self.generation.wrapping_add(1);
        drop(guard);
        self.inner.next()
    }
}
impl Source for Joined {
    fn current_frame_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> u16 {
        self.inner.channels()
    }
    fn sample_rate(&self) -> u32 {
        self.inner.sample_rate()
    }
    fn total_duration(&self) -> Option<Duration> {
        self.inner.total_duration()
    }
    fn try_seek(&mut self, pos: Duration) -> Result<(), rodio::source::SeekError> {
        self.inner.try_seek(pos)
    }
}

fn start(
    (generation, bridge): (u64, &Bridge),
    output: &Output,
    input: &mut Input,
    eq_params: &Arc<eq::Params>,
    volume: f32,
    paused: bool,
    at: Duration,
) -> Result<(Sink, Playhead), Fault> {
    let s = Sink::try_new(&output.handle).map_err(|_| Fault::Output)?;
    let source = input.primed.take().ok_or(Fault::Decode)?;
    let head = source.playhead();
    if !at.is_zero() {
        head.seek(at);
    }
    s.set_volume(volume);
    if paused {
        s.pause();
    }
    let source = Joined { inner: source, generation, bridge: bridge.clone() };
    s.append(eq::Equalized::new(source, eq_params.clone()));
    Ok((s, head))
}

/// Distinguish a failed stream from a clean end. Rodio counts silence as
/// playback time, so use the playhead's delivered samples for the music clocks.
fn update_status(status: &mut Status, head: &Playhead, position: Duration, baseline: Duration, previous: Duration, empty: bool) {
    let heard = head.progress();
    status.progress = previous.saturating_add(heard);
    status.position = position.saturating_add(heard.saturating_sub(baseline));
    status.buffering = head.buffering() && !empty;
    status.error = match head.failure() {
        Some(Failure::Seek) => Some(Fault::Seek),
        Some(Failure::Decode) if empty => Some(Fault::Decode),
        _ => None,
    };
    status.ended = empty && status.error.is_none();
    status.ready = !empty && status.error.is_none();
}

/// Roll back one failed seek to the last audible location. Keep the
/// original checkpoint across a burst of requests and consume it before
/// reopening, so a second failure cannot cause a reopen loop.
#[derive(Default)]
struct SeekRecovery {
    checkpoint: Option<Duration>,
}

impl SeekRecovery {
    fn loaded(at: Duration) -> Self {
        Self { checkpoint: (!at.is_zero()).then_some(Duration::ZERO) }
    }

    fn requested(&mut self, position: Duration) {
        self.checkpoint.get_or_insert(position);
    }

    fn observe(&mut self, status: &mut Status, offset: Duration, paused: bool) -> Option<(Duration, bool)> {
        if status.ready && !status.buffering && status.position > offset {
            self.checkpoint = None;
        }
        // EOF without a single sample, well before the advertised end,
        // is not a successful seek. Keep real end-of-track behaviour.
        if status.ended
            && status.position == offset
            && !offset.is_zero()
            && status.duration.is_some_and(|d| d.saturating_sub(offset) > Duration::from_secs(2))
        {
            status.ended = false;
            status.error = Some(Fault::Seek);
        }
        if status.error != Some(Fault::Seek) {
            return None;
        }
        let at = self.checkpoint.take()?;
        status.position = at;
        status.error = None;
        status.ended = false;
        status.ready = false;
        status.buffering = !paused;
        Some((at, paused))
    }
}

impl Audio {
    pub fn new() -> Self {
        let (commands, inbox) = channel::<Command>();
        let status = Arc::new(Mutex::new(Status::default()));
        let shared = status.clone();
        let eq = eq::Params::new();
        let eq_params = eq.clone();
        let bridge: Bridge = Arc::default();
        let transitions = bridge.clone();
        std::thread::Builder::new()
            .name("nabytune-audio".into())
            .spawn(move || {
                // The device lives and dies on this thread (rodio's stream isn't Send).
                let mut output = open_output();
                if output.is_none() {
                    shared.lock().unwrap().error = Some(Fault::Output);
                }
                let mut sink: Option<Sink> = None;
                let mut head: Option<Playhead> = None;
                let mut current: Option<Input> = None;
                let mut reopening = None;
                let mut previous = Duration::ZERO;
                let mut baseline = Duration::ZERO;
                let mut recovery = SeekRecovery::default();
                // With no device to play on: where the track was, and whether it was paused,
                // to go on from there once one is back.
                let mut held: Option<(Duration, bool)> = None;
                // The track's normalised volume, and whether the listener muted it.
                let mut volume = 1.0f32;
                let mut muted = std::env::var_os("NABYTUNE_PROTO_MUTE").is_some();
                let probe = std::env::var_os("NABYTUNE_PROTO_FPS").is_some();
                let mut drift: Option<(Instant, Duration, u64)> = None;
                let mut drift_generation = 0u64;
                let mut fading: Option<Fading> = None;
                // The fading-in song's own volume, and when its fade began.
                let mut fade_in: Option<(Instant, Duration)> = None;
                let mut watched = Instant::now();
                // The playing track's position, and since when it has been there.
                let mut still: Option<(Duration, Instant)> = None;
                // Where the sink started in the track, when it was started part-way (on another
                // device): its own position counts from there.
                let mut offset = Duration::ZERO;
                // NABYTUNE_PROTO_REOPEN=1 moves to the default device every 5 s as if it had
                // changed, to test the handover without changing the PC's sound settings.
                let reopen_test = std::env::var_os("NABYTUNE_PROTO_REOPEN").is_some();
                let mut watches = 0u32;
                loop {
                    let wait = if fading.is_some() { 20 } else { 50 };
                    match inbox.recv_timeout(Duration::from_millis(wait)) {
                        Ok(Command::Reset(generation)) => {
                            {
                                let mut slot = transitions.lock().unwrap_or_else(|e| e.into_inner());
                                if slot.as_ref().is_some_and(|p| p.generation < generation) {
                                    slot.take();
                                }
                            }
                            if let Some(s) = sink.take() { s.stop(); }
                            if let Some(f) = fading.take() { f.sink.stop(); }
                            current = None;
                            head = None;
                            held = None;
                            recovery = SeekRecovery::default();
                            reopening = None;
                            still = None;
                            fade_in = None;
                            *shared.lock().unwrap() = Status { generation, ..Status::default() };
                        }
                        Ok(Command::Load { generation, mut input, volume: track_volume, play, fade, at }) => {
                            volume = track_volume;
                            let joined = {
                                let mut slot = transitions.lock().unwrap_or_else(|e| e.into_inner());
                                if slot.as_ref().is_some_and(|p| {
                                    p.generation.wrapping_add(1) == generation
                                        && Arc::ptr_eq(&p.token, &input.cancel)
                                        && p.crossed.is_some()
                                }) {
                                    slot.take().and_then(|p| p.crossed)
                                } else {
                                    None
                                }
                            };
                            if let (Some(playback), Some(s)) = (joined, sink.as_ref()) {
                                s.set_volume(if muted { 0.0 } else { volume });
                                if play {
                                    s.play();
                                } else {
                                    s.pause();
                                }
                                previous = Duration::ZERO;
                                baseline = Duration::ZERO;
                                offset = Duration::ZERO;
                                recovery = SeekRecovery::default();
                                held = None;
                                reopening = None;
                                still = None;
                                let heard = playback.progress();
                                *shared.lock().unwrap() = Status {
                                    generation,
                                    duration: input.duration,
                                    position: heard,
                                    progress: heard,
                                    ready: true,
                                    ..Status::default()
                                };
                                head = Some(playback);
                                current = Some(input);
                                log("gapless handoff");
                                continue;
                            }
                            log(format!("load #{generation}: volume {volume:.2}, play {play}, fade {fade:?}"));
                            if let Some(f) = fading.take() {
                                f.sink.stop();
                            }
                            fade_in = None;
                            if let Some(old) = sink.take() {
                                // Crossfade: the old song goes on, quieter and quieter, under the new.
                                if fade > Duration::ZERO && play && !old.is_paused() && !old.empty() {
                                    let start = old.volume();
                                    fading = Some(Fading { sink: old, _input: current.take(), from: Instant::now(), length: fade, start });
                                    fade_in = Some((Instant::now(), fade));
                                } else {
                                    old.stop();
                                }
                            }
                            head = None;
                            held = None;
                            reopening = None;
                            still = None;
                            previous = Duration::ZERO;
                            baseline = Duration::ZERO;
                            offset = at;
                            recovery = SeekRecovery::loaded(at);
                            if output.is_none() {
                                output = open_output();
                            }
                            let mut status = Status { generation, duration: input.duration, position: at, ..Status::default() };
                            let level = if muted || fade_in.is_some() { 0.0 } else { volume };
                            match output
                                .as_ref()
                                .ok_or(Fault::Output)
                                .and_then(|out| start((generation, &transitions), out, &mut input, &eq_params, level, !play, at))
                            {
                                Ok((s, playback)) => {
                                    sink = Some(s);
                                    head = Some(playback);
                                    status.ready = true;
                                }
                                Err(error) => {
                                    if error == Fault::Output {
                                        held = Some((at, !play));
                                        output = None;
                                    }
                                    status.error = Some(error);
                                }
                            }
                            current = Some(input);
                            *shared.lock().unwrap() = status;
                        }
                        Ok(Command::Play) => {
                            sink.iter().for_each(|s| s.play());
                            if let Some((_, paused)) = &mut held {
                                *paused = false;
                            }
                        }
                        Ok(Command::Pause) => {
                            sink.iter().for_each(|s| s.pause());
                            if let Some((_, paused)) = &mut held {
                                *paused = true;
                            }
                            // Paused mid-crossfade: the old song is done with.
                            if let Some(f) = fading.take() {
                                f.sink.stop();
                            }
                            if fade_in.take().is_some() {
                                sink.iter().for_each(|s| s.set_volume(if muted { 0.0 } else { volume }));
                            }
                        }
                        Ok(Command::Seek(to)) => {
                            if let Some(h) = &head {
                                if sink.as_ref().is_some_and(|s| !s.empty()) {
                                    recovery.requested(shared.lock().unwrap().position);
                                    h.seek(to);
                                    offset = to;
                                    baseline = h.progress();
                                }
                            }
                            if let Some((at, _)) = &mut held {
                                recovery.requested(*at);
                                *at = to;
                                shared.lock().unwrap().position = to;
                            }
                            still = None;
                        }
                        Ok(Command::Mute(on)) => {
                            muted = on;
                            if fade_in.is_none() {
                                sink.iter().for_each(|s| s.set_volume(if muted { 0.0 } else { volume }));
                            }
                        }
                        Ok(Command::Volume(to)) => {
                            volume = to;
                            if fade_in.is_none() {
                                sink.iter().for_each(|s| s.set_volume(if muted { 0.0 } else { volume }));
                            }
                        }
                        Err(RecvTimeoutError::Timeout) => {}
                        Err(RecvTimeoutError::Disconnected) => break,
                    }
                    // The crossfade, on an equal-power curve: out goes cos, in goes sin.
                    if let Some(f) = &fading {
                        let t = (f.from.elapsed().as_secs_f32() / f.length.as_secs_f32().max(0.01)).min(1.0);
                        let quarter = std::f32::consts::FRAC_PI_2;
                        let level = if muted { 0.0 } else { 1.0 };
                        f.sink.set_volume(level * f.start * (t * quarter).cos().max(0.0));
                        if let (Some(s), Some(_)) = (&sink, fade_in) {
                            s.set_volume(level * volume * (t * quarter).sin());
                        }
                        if t >= 1.0 || f.sink.empty() {
                            if let Some(f) = fading.take() {
                                f.sink.stop();
                            }
                            if fade_in.take().is_some() {
                                sink.iter().for_each(|s| s.set_volume(if muted { 0.0 } else { volume }));
                            }
                        }
                    }
                    if let (Some(s), Some(h)) = (&sink, &head) {
                        let mut status = shared.lock().unwrap();
                        update_status(&mut status, h, offset, baseline, previous, s.empty());
                        // The new track is already audible on this sink. Report the
                        // old track's natural end once; Load will adopt the live head.
                        if transitions
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .as_ref()
                            .is_some_and(|p| p.generation == status.generation && p.crossed.is_some())
                        {
                            status.error = None;
                            status.ended = true;
                            status.ready = false;
                            status.buffering = false;
                            continue;
                        }
                        let rollback = recovery.observe(&mut status, offset, s.is_paused());
                        if s.is_paused() {
                            status.buffering = false;
                        }
                        // With NABYTUNE_PROTO_FPS set: every 5 s of unbroken playback, the reported
                        // position against the wall clock, to catch a clock that drifts.
                        if probe {
                            let wall = Instant::now();
                            match drift {
                                Some((start, at, n)) if !s.is_paused() && status.generation == drift_generation => {
                                    let elapsed = wall - start;
                                    if elapsed.as_secs() >= n * 5 {
                                        log(format!("drift: wall {:.2}s pos {:.2}s", (at + elapsed).as_secs_f64(), status.position.as_secs_f64()));
                                        drift = Some((start, at, n + 1));
                                    }
                                }
                                _ if s.is_paused() => drift = None,
                                None if status.position > Duration::ZERO => {
                                    drift = Some((wall, status.position, 1));
                                    drift_generation = status.generation;
                                }
                                Some(_) => drift = None,
                                None => {}
                            }
                        }
                        // A dry ring produces silence. The output device itself
                        // is stalled only if it stopped requesting samples.
                        let device_position = s.get_pos();
                        match still {
                            Some((at, _)) if at == device_position && !s.is_paused() && !s.empty() => {}
                            _ => still = Some((device_position, Instant::now())),
                        }
                        if rollback.is_some() || status.ended || status.error.is_some() {
                            s.stop();
                            head = None;
                            sink = None;
                            if let Some((at, paused)) = rollback {
                                // Keep this Input and its exact recording. The existing
                                // asynchronous re-prime also handles pause and Reset.
                                log(format!("seek failed: restoring previous position at {} ms", at.as_millis()));
                                previous = status.progress;
                                held = Some((at, paused));
                            } else {
                                current = None;
                            }
                            still = None;
                        }
                    }
                    // Windows' default playback device changed (or the one in use went away, or
                    // stopped taking sound): the track moves to whatever is the default now.
                    if watched.elapsed() >= WATCH {
                        watched = Instant::now();
                        let default = rodio::cpal::default_host().default_output_device();
                        let moved = match (&output, &default) {
                            (Some(out), Some(now)) => !same_device(&out.device, now),
                            (Some(_), None) | (None, Some(_)) => true,
                            (None, None) => false,
                        };
                        watches += 1;
                        let moved = moved || (reopen_test && watches.is_multiple_of(5));
                        let stalled = still.is_some_and(|(_, since)| since.elapsed() >= STALL);
                        if moved || stalled {
                            log(if moved { "default output device changed" } else { "output stalled" });
                            // Where the track was, unless it had played to its end.
                            let resume = match sink.take() {
                                Some(s) => {
                                    let mut status = shared.lock().unwrap();
                                    previous = status.progress;
                                    status.ready = false;
                                    status.buffering = true;
                                    head = None;
                                    s.stop();
                                    Some((status.position, s.is_paused()))
                                }
                                None => held.take(),
                            };
                            if let Some(f) = fading.take() {
                                f.sink.stop();
                            }
                            fade_in = None;
                            still = None;
                            // The old stream closes before the new one opens.
                            drop(output.take());
                            output = open_output();
                            held = resume;
                            if held.is_some() && output.is_none() {
                                let mut status = shared.lock().unwrap();
                                status.error = Some(Fault::Output);
                                status.buffering = false;
                            }
                        }
                    }
                    // Continue processing pause, seek, mute and skip while a decoder
                    // is priming. Bind the result only to the latest output device.
                    if let (Some(input), Some((at, paused)), Some(out)) = (&mut current, held, &output) {
                        if input.primed.is_none() {
                            let rx = reopening.get_or_insert_with(|| input.reprime());
                            match rx.try_recv() {
                                Err(std::sync::mpsc::TryRecvError::Empty) => continue,
                                Ok(Ok(source)) => input.primed = Some(source),
                                _ => {
                                    held = None;
                                    reopening = None;
                                    let mut status = shared.lock().unwrap();
                                    status.error = Some(Fault::Decode);
                                    status.ready = false;
                                    status.buffering = false;
                                    continue;
                                }
                            }
                            reopening = None;
                        }
                        let level = if muted { 0.0 } else { volume };
                        let generation = shared.lock().unwrap().generation;
                        let result = start((generation, &transitions), out, input, &eq_params, level, paused, at);
                        let mut status = shared.lock().unwrap();
                        match result {
                            Ok((s, playback)) => {
                                sink = Some(s);
                                head = Some(playback);
                                offset = at;
                                baseline = Duration::ZERO;
                                held = None;
                                status.error = None;
                                status.ready = true;
                            }
                            Err(error) => {
                                if error == Fault::Output { output = None; } else { held = None; }
                                status.ready = false;
                                status.buffering = false;
                                status.error = Some(error);
                            }
                        }
                    }
                }
            })
            .expect("audio thread");
        Self { commands, status, eq, bridge }
    }

    /// Return true only if this exact recording is already playing.
    pub fn arm(&self, generation: u64, input: &mut Input, enabled: bool) -> bool {
        let mut slot = self.bridge.lock().unwrap_or_else(|e| e.into_inner());
        if slot.as_ref().is_some_and(|p| Arc::ptr_eq(&p.token, &input.cancel)) {
            if slot.as_ref().is_some_and(|p| p.crossed.is_some()) {
                return true;
            }
            if !enabled {
                input.primed = slot.take().map(|p| p.source);
            }
        } else if enabled {
            if let Some(source) = input.primed.take() {
                *slot = Some(Handoff { generation, token: input.cancel.clone(), source, crossed: None });
            }
        }
        false
    }

    pub fn reset(&self, generation: u64) {
        let _ = self.commands.send(Command::Reset(generation));
    }

    pub fn load(&self, generation: u64, input: Input, volume: f32, play: bool, fade: Duration, at: Duration) {
        if self.commands.send(Command::Load { generation, input, volume, play, fade, at }).is_err() {
            *self.status.lock().unwrap() = Status { generation, error: Some(Fault::Decode), ..Status::default() };
        }
    }

    /// The equalizer's settings, shared with the audio thread.
    pub fn eq(&self) -> &Arc<eq::Params> {
        &self.eq
    }
    pub fn play(&self) {
        let _ = self.commands.send(Command::Play);
    }
    pub fn pause(&self) {
        let _ = self.commands.send(Command::Pause);
    }
    pub fn seek(&self, to: Duration) {
        let _ = self.commands.send(Command::Seek(to));
    }
    pub fn mute(&self, on: bool) {
        let _ = self.commands.send(Command::Mute(on));
    }
    pub fn set_volume(&self, volume: f32) {
        let _ = self.commands.send(Command::Volume(volume));
    }
    pub fn status(&self) -> Status {
        self.status.lock().unwrap().clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prefetch::Decode;

    struct Fails(bool);
    struct Tone(Vec<f32>);
    impl Decode for Tone {
        fn read_into(&mut self, out: &mut Vec<f32>) -> bool {
            if self.0.is_empty() {
                return false;
            }
            out.append(&mut self.0);
            true
        }
        fn seek_to(&mut self, _: Duration, _: &dyn Fn() -> bool) -> Result<(), String> {
            Err("not seekable".into())
        }
    }
    fn sequence(rate: u32, cancelled: bool, wrong_generation: bool) -> Vec<f32> {
        let first = Prefetched::new(Tone(vec![0.1, 0.2]), 1, 1000, None);
        let second = Prefetched::new(Tone(vec![0.3, 0.4]), 1, rate, None);
        let bridge = Arc::new(Mutex::new(Some(Handoff {
            generation: if wrong_generation { 6 } else { 7 },
            source: second,
            token: Arc::new(AtomicBool::new(cancelled)),
            crossed: None,
        })));
        Joined { inner: first, generation: 7, bridge }.take(8).collect()
    }
    #[test]
    fn gapless_does_not_insert_or_drop_samples() {
        assert_eq!(sequence(1000, false, false), [0.1, 0.2, 0.3, 0.4]);
    }
    #[test]
    fn gapless_ignores_mismatched_or_obsolete_sources() {
        for trials in [(2000, false, false), (1000, true, false), (1000, false, true)] {
            assert_eq!(sequence(trials.0, trials.1, trials.2), [0.1, 0.2]);
        }
    }

    impl Decode for Fails {
        fn read_into(&mut self, _: &mut Vec<f32>) -> bool { false }
        fn failure(&self) -> Option<String> { self.0.then(|| "invalid packet".into()) }
        fn seek_to(&mut self, _: Duration, _: &dyn Fn() -> bool) -> Result<(), String> { Err("invalid seek".into()) }
    }

    #[test]
    fn replacing_a_track_cancels_pending_device_reopen() {
        let (started, ready) = channel();
        let (done, finished) = channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = cancel.clone();
        let input = Input {
            primed: None,
            cancel,
            duration: None,
            quality: String::new(),
            reopen: Arc::new(move || {
                started.send(()).unwrap();
                let deadline = Instant::now() + Duration::from_secs(3);
                while !worker_cancel.load(Ordering::Acquire) && Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(1));
                }
                done.send(worker_cancel.load(Ordering::Acquire)).unwrap();
                Err("replaced".into())
            }),
        };
        let pending = input.reprime();
        ready.recv_timeout(Duration::from_secs(2)).unwrap();
        drop(pending);
        drop(input);
        assert!(finished.recv_timeout(Duration::from_secs(2)).unwrap());
    }

    #[test]
    fn fragmented_aac_resumes_seeks_past_eof_and_plays_again() {
        // Synthetic silence, generated with ffmpeg -f lavfi -i anullsrc=r=44100:cl=mono:d=18.1
        // -c:a aac -b:a 32k -movflags +dash -frag_duration 2000000 -f mp4 silent-dash.m4a
        let mut input = Input::prepare(Arc::default(), || {
            AudioSource::new(include_bytes!("../tests/fixtures/silent-dash.m4a").to_vec())
        }).unwrap();
        let mut source = input.primed.take().unwrap();
        let head = source.playhead();
        assert_eq!(source.total_duration(), None);
        // Session restore seeks before the output consumes a single sample.
        for ms in [12_000, 250, 15_400, 6100, 17_000] {
            source.try_seek(Duration::from_millis(ms)).unwrap();
            assert!(source.next().is_some());
            assert_eq!(head.failure(), None);
        }
        assert!(head.progress() < Duration::from_millis(1));
        source.try_seek(Duration::from_secs(19)).unwrap();
        assert_eq!(source.next(), None);
        assert_eq!(head.failure(), None);
        source.try_seek(Duration::from_secs(1)).unwrap();
        assert!(source.next().is_some());
        assert_eq!(head.failure(), None);

        // A new output device re-primes the same input at the current position.
        let mut reopened = input.reprime().recv_timeout(Duration::from_secs(3)).unwrap().unwrap();
        reopened.try_seek(Duration::from_secs(12)).unwrap();
        assert!(reopened.next().is_some());
        assert_eq!(reopened.playhead().failure(), None);
    }

    #[test]
    fn restored_seek_rolls_back_once_and_keeps_pause() {
        let at = Duration::from_secs(45);
        let mut recovery = SeekRecovery::loaded(at);
        let mut status = Status { position: at, error: Some(Fault::Seek), ..Status::default() };
        assert_eq!(recovery.observe(&mut status, at, true), Some((Duration::ZERO, true)));
        assert!(!status.ended && !status.ready && !status.buffering && status.error.is_none());
        status.error = Some(Fault::Seek);
        assert_eq!(recovery.observe(&mut status, Duration::ZERO, true), None);
        assert_eq!(status.error, Some(Fault::Seek));
    }

    #[test]
    fn fast_seeks_roll_back_to_the_last_heard_position() {
        let mut recovery = SeekRecovery::default();
        let heard = Duration::from_secs(14);
        recovery.requested(heard);
        recovery.requested(Duration::from_secs(60));
        let to = Duration::from_secs(80);
        let mut status = Status { position: to, progress: heard, error: Some(Fault::Seek), ..Status::default() };
        assert_eq!(recovery.observe(&mut status, to, false), Some((heard, false)));
        assert_eq!((status.position, status.progress), (heard, heard));
        assert!(status.buffering && !status.ready && !status.ended);
    }

    #[test]
    fn successful_seek_releases_checkpoint_after_audio_arrives() {
        let mut recovery = SeekRecovery::default();
        let to = Duration::from_secs(20);
        recovery.requested(Duration::from_secs(3));
        let mut status = Status { position: to, ready: true, ..Status::default() };
        assert_eq!(recovery.observe(&mut status, to, true), None);
        assert!(recovery.checkpoint.is_some());
        status.position += Duration::from_millis(10);
        assert_eq!(recovery.observe(&mut status, to, false), None);
        assert!(recovery.checkpoint.is_none());
    }

    #[test]
    fn short_seek_read_is_distinct_from_eof_and_decode_errors() {
        let to = Duration::from_secs(30);
        let mut recovery = SeekRecovery::loaded(to);
        let mut status = Status { position: to, ended: true, duration: Some(Duration::from_secs(31)), ..Status::default() };
        assert_eq!(recovery.observe(&mut status, to, false), None);
        assert!(status.ended && status.error.is_none());
        status.duration = Some(Duration::from_secs(90));
        assert_eq!(recovery.observe(&mut status, to, false), Some((Duration::ZERO, false)));
        assert!(!status.ended && status.error.is_none());
        status.error = Some(Fault::Decode);
        assert_eq!(SeekRecovery::loaded(to).observe(&mut status, to, false), None);
        assert_eq!(status.error, Some(Fault::Decode));
    }

    #[test]
    fn decode_and_seek_failure_are_not_end_events() {
        let mut status = Status::default();
        let zero = Duration::ZERO;
        let broken = Prefetched::new(Fails(true), 1, 1000, None);
        update_status(&mut status, &broken.playhead(), zero, zero, zero, true);
        assert_eq!(status.error, Some(Fault::Decode));
        assert!(!status.ready && !status.ended);
        let mut clean = Prefetched::new(Fails(false), 1, 1000, None);
        update_status(&mut status, &clean.playhead(), zero, zero, zero, true);
        assert!(status.error.is_none() && status.ended);
        assert!(clean.try_seek(Duration::from_secs(2)).is_err());
        update_status(&mut status, &clean.playhead(), zero, zero, zero, true);
        assert_eq!(status.error, Some(Fault::Seek));
        assert!(!status.ended);
    }
}
