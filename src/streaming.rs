//! A seekable window onto encoded audio. All reads run on the load or decode
//! worker. The output callback only consumes PCM from the bounded ring.

use std::collections::VecDeque;
use std::io::{self, Read, Seek, SeekFrom};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use symphonia::core::io::MediaSource;

use crate::decoder::AudioSource;
use crate::youtube::Stream;

/// About two seconds at 128 kbps. These are cache blocks, not HTTP requests.
const WINDOW: u64 = crate::readahead::BLOCK;
// Half a MiB of compressed history (about 32 s at 128 kbps). The independent
// forward buffer uses at most one MiB, even for a multi-hour recording.
const KEEP: usize = 16;

struct Window<F> {
    length: u64,
    at: u64,
    blocks: VecDeque<(u64, Vec<u8>)>,
    fetch: F,
    seekable: Arc<AtomicBool>,
    cancel: Arc<AtomicBool>,
}

impl<F> Window<F> {
    fn new(length: u64, cancel: Arc<AtomicBool>, fetch: F) -> Self {
        Self {
            length,
            at: 0,
            blocks: VecDeque::new(),
            fetch,
            seekable: Arc::new(AtomicBool::new(false)),
            cancel,
        }
    }
}

impl<F: Fn(u64, u64) -> io::Result<Vec<u8>>> Read for Window<F> {
    fn read(&mut self, target: &mut [u8]) -> io::Result<usize> {
        if self.at >= self.length || target.is_empty() {
            return Ok(0);
        }
        if self.cancel.load(Ordering::Acquire) {
            return Err(io::Error::other("playback cancelled"));
        }
        let start = self.at / WINDOW * WINDOW;
        match self.blocks.iter().position(|(at, _)| *at == start) {
            Some(0) => {}
            Some(i) => {
                let block = self.blocks.remove(i).unwrap();
                self.blocks.push_front(block);
            }
            None => {
                let count = WINDOW.min(self.length - start);
                let bytes = (self.fetch)(start, start + count - 1)?;
                if bytes.len() as u64 != count {
                    return Err(io::Error::new(io::ErrorKind::InvalidData, "incorrect audio range length"));
                }
                if self.blocks.len() == KEEP {
                    self.blocks.pop_back();
                }
                self.blocks.push_front((start, bytes));
            }
        }
        let bytes = &self.blocks[0].1;
        let offset = (self.at - start) as usize;
        let n = target.len().min(bytes.len() - offset);
        target[..n].copy_from_slice(&bytes[offset..offset + n]);
        self.at += n as u64;
        Ok(n)
    }
}

impl<F> Seek for Window<F> {
    fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
        self.at = match from {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::End(delta) => self.length.checked_add_signed(delta),
            SeekFrom::Current(delta) => self.at.checked_add_signed(delta),
        }
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid seek"))?;
        Ok(self.at)
    }
}

impl<F: Fn(u64, u64) -> io::Result<Vec<u8>> + Send + Sync> MediaSource for Window<F> {
    fn is_seekable(&self) -> bool {
        self.seekable.load(Ordering::Acquire)
    }

    fn byte_len(&self) -> Option<u64> {
        Some(self.length)
    }
}

fn probe<F>(window: Window<F>) -> Result<AudioSource, String>
where
    F: Fn(u64, u64) -> io::Result<Vec<u8>> + Send + Sync + 'static,
{
    // Symphonia scans every top-level MP4 atom during a seekable probe.
    // Start with its incremental parser, then allow random access once the
    // first packet has confirmed that the file is streamable.
    let seekable = window.seekable.clone();
    let decoder = AudioSource::open(Box::new(window))?;
    seekable.store(true, Ordering::Release);
    Ok(decoder)
}

pub fn open(
    http: &reqwest::blocking::Client,
    stream: &Stream,
    cancel: &Arc<AtomicBool>,
    provider: &Arc<crate::youtube::YouTube>,
    progress: &Arc<nabytune::loading::Progress>,
) -> Result<AudioSource, String> {
    // Only a failed probe hands the reader back to this load worker.
    // The UI and audio output callback never wait on this lock.
    let reader = Arc::new(std::sync::Mutex::new(crate::delivery::Delivery::new(http.clone(), stream.clone())));
    let ahead_reader = reader.clone();
    let service = provider.clone();
    progress.set_network_fault(None);
    let ahead = crate::readahead::Ahead::start(
        stream.content_length,
        stream.bitrate,
        stream.length,
        progress.clone(),
        move |start, end, stop| {
            let mut reader = ahead_reader.lock().unwrap_or_else(|e| e.into_inner());
            reader.block(start, end, stop, |id| service.refresh_stream(id))
        },
    )
    .map_err(|e| e.to_string())?;
    let window = Window::new(stream.content_length, cancel.clone(), move |start, _| ahead.block(start));
    let mut source = match probe(window) {
        Ok(source) => source,
        Err(e) if progress.network_fault().is_some() || nabytune::loading::stopped() || cancel.load(Ordering::Acquire) => return Err(e),
        Err(_) => {
            // Missing early metadata, or a host that ignored byte ranges.
            let mut reader = reader.lock().unwrap_or_else(|e| e.into_inner());
            let bytes = reader.buffered(cancel, |id| provider.refresh_stream(id)).map_err(|fault| {
                progress.set_network_fault(Some(fault));
                "could not load the audio fallback".to_owned()
            })?;
            AudioSource::new(bytes)?
        }
    };
    nabytune::loading::phase(nabytune::loading::DECODE);
    source.set_stream_duration(stream.length);
    Ok(source)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prefetch::Decode;
    use rodio::Source;
    use std::sync::atomic::AtomicUsize;
    use std::time::Duration;

    #[test]
    #[ignore = "uses a short public speech sample, no playback device or saved audio"]
    fn live_speech_decode_to_end() {
        let yt = Arc::new(crate::youtube::YouTube::new());
        let stream = yt
            .resolve("jNQXAC9IVRw")
            .unwrap_or_else(|e| panic!("lookup: {:?}", crate::youtube::playback_fault(&e)));
        let cancel = Arc::default();
        let progress = Arc::new(nabytune::loading::Progress::new(Arc::clone(&cancel)));
        let mut source = open(&yt.client(), &stream, &cancel, &yt, &progress).unwrap();
        let rate = u64::from(source.sample_rate()) * u64::from(source.channels());
        let mut packet = vec![];
        let mut samples = 0u64;
        while source.read_into(&mut packet) {
            samples += packet.len() as u64;
            packet.clear();
        }
        assert_eq!(progress.network_fault(), None);
        assert_eq!(source.failure(), None);
        let seconds = samples as f64 / rate as f64;
        eprintln!("speech decoded={seconds:.2}s expected={:.2}s", stream.length.as_secs_f64());
        assert!(seconds > 15.0 && (seconds - stream.length.as_secs_f64()).abs() < 1.0);
    }

    #[test]
    fn reads_only_the_requested_window_and_rejects_bad_ranges() {
        let calls = AtomicUsize::new(0);
        let cancel = Arc::new(AtomicBool::new(false));
        let mut source = Window::new(10 * WINDOW + 3, cancel.clone(), |start, end| {
            calls.fetch_add(1, Ordering::Relaxed);
            Ok(vec![(start / WINDOW) as u8; (end - start + 1) as usize])
        });
        let mut data = [0; 8];
        assert_eq!(source.read(&mut data).unwrap(), 8);
        source.seek(SeekFrom::Start(15)).unwrap();
        source.read_exact(&mut data).unwrap();
        assert_eq!(calls.load(Ordering::Relaxed), 1);
        source.seek(SeekFrom::End(-3)).unwrap();
        assert_eq!(source.read(&mut data).unwrap(), 3);
        assert_eq!(&data[..3], &[10; 3]);
        assert_eq!(source.read(&mut data).unwrap(), 0);
        assert!(source.seek(SeekFrom::End(i64::MIN)).is_err());
        source.seek(SeekFrom::Start(0)).unwrap();
        source.read_exact(&mut data).unwrap();
        assert_eq!(data, [0; 8]);
        assert_eq!(calls.load(Ordering::Relaxed), 2);
        cancel.store(true, Ordering::Release);
        assert!(source.read(&mut data).is_err());
        assert_eq!(calls.load(Ordering::Relaxed), 2);
        for size in [0, 3, 5] {
            let mut invalid = Window::new(4, Arc::default(), move |_, _| Ok(vec![0; size]));
            assert_eq!(invalid.read(&mut data).unwrap_err().kind(), io::ErrorKind::InvalidData);
        }
    }

    #[test]
    fn recent_ranges_are_reused_but_old_ranges_are_evicted() {
        let calls = AtomicUsize::new(0);
        let mut window = Window::new((KEEP + 1) as u64 * WINDOW, Arc::default(), |_, _| {
            calls.fetch_add(1, Ordering::Relaxed);
            Ok(vec![0; WINDOW as usize])
        });
        for block in (0..KEEP).chain([0, KEEP, 0, 1]) {
            window.seek(SeekFrom::Start(block as u64 * WINDOW)).unwrap();
            window.read_exact(&mut [0]).unwrap();
        }
        assert_eq!(calls.load(Ordering::Relaxed), KEEP + 2);
        assert_eq!(window.blocks.len(), KEEP);
    }

    fn wav_header(length: u32) -> Vec<u8> {
        let mut wav = b"RIFF____WAVEfmt \x10\0\0\0\x01\0\x01\0\x44\xac\0\0\x88\x58\x01\0\x02\0\x10\0data____".to_vec();
        wav[4..8].copy_from_slice(&(length + 36).to_le_bytes());
        wav[40..44].copy_from_slice(&length.to_le_bytes());
        wav
    }

    fn expired_stream() -> AudioSource {
        let length = 4 * 44100 * 2;
        let header = wav_header(length);
        probe(Window::new(u64::from(length) + 44, Arc::default(), move |start, _| {
            if start != 0 {
                return Err(io::Error::other("stream expired"));
            }
            let mut bytes = header.clone();
            bytes.resize(WINDOW as usize, 0);
            Ok(bytes)
        }))
        .unwrap()
    }

    #[test]
    fn unreadable_range_reopens_once_and_lands_on_the_requested_pcm_frame() {
        let opens = Arc::new(AtomicUsize::new(0));
        let attempts = opens.clone();
        let mut audio = expired_stream();
        let mut bytes = wav_header(4 * 44100 * 2);
        bytes.resize(44 + 4 * 44100 * 2, 0);
        let marker = 44 + 3 * 44100 * 2;
        bytes[marker..marker + 2].copy_from_slice(&16384_i16.to_le_bytes());
        audio.reopen = Some(Arc::new(move || {
            attempts.fetch_add(1, Ordering::Relaxed);
            AudioSource::new(bytes.clone())
        }));
        audio.seek_to(Duration::from_secs(3), &|| false).unwrap();
        assert_eq!(audio.next(), Some(0.5));
        assert_eq!(audio.next(), Some(0.0));
        audio.seek_to(Duration::from_secs(1), &|| false).unwrap();
        assert_eq!(audio.next(), Some(0.0));
        audio.seek_to(Duration::from_secs(3), &|| false).unwrap();
        assert_eq!(audio.next(), Some(0.5));
        assert_eq!(opens.load(Ordering::Relaxed), 1);
        assert_eq!(audio.failure(), None);
    }

    #[test]
    fn recovery_stops_on_cancel_and_never_loops_on_permanent_failure() {
        let opens = Arc::new(AtomicUsize::new(0));
        let attempts = opens.clone();
        let mut audio = expired_stream();
        audio.reopen = Some(Arc::new(move || {
            attempts.fetch_add(1, Ordering::Relaxed);
            Err("stream unavailable".into())
        }));
        assert_eq!(audio.seek_to(Duration::from_secs(3), &|| false), Err("stream unavailable".into()));
        assert_eq!(opens.load(Ordering::Relaxed), 1);

        let mut audio = expired_stream();
        audio.reopen = Some(Arc::new(|| Ok(expired_stream())));
        let checks = AtomicUsize::new(0);
        let cancelled = || checks.fetch_add(1, Ordering::Relaxed) >= 3;
        assert_eq!(audio.seek_to(Duration::from_secs(3), &cancelled), Err("superseded seek".into()));
    }

    #[test]
    fn five_minutes_reach_the_decoder_through_the_bounded_worker() {
        let size = 300 * 8000 * 2;
        let mut header = wav_header(size);
        header[24..28].copy_from_slice(&8000_u32.to_le_bytes());
        header[28..32].copy_from_slice(&16000_u32.to_le_bytes());
        let total = u64::from(size) + 44;
        let stop = Arc::new(AtomicBool::new(false));
        let load = Arc::new(nabytune::loading::Progress::new(stop.clone()));
        let ahead = crate::readahead::Ahead::start(total, Some(128_000), Duration::from_secs(300), load, move |start, end, _| {
            let mut bytes = vec![0; (end + 1 - start) as usize];
            if start == 0 {
                bytes[..44].copy_from_slice(&header);
            }
            Ok(bytes)
        })
        .unwrap();
        let mut decoder = probe(Window::new(total, stop, move |a, _| ahead.block(a))).unwrap();
        let mut packet = Vec::new();
        let mut samples = 0;
        while decoder.read_into(&mut packet) {
            samples += packet.len();
            packet.clear();
        }
        assert_eq!(decoder.failure(), None);
        assert_eq!(samples, 300 * 8000);
    }

    #[test]
    fn decoder_starts_before_the_end_and_seeks_in_both_directions() {
        // 30 seconds of synthetic mono PCM, generated one range at a time.
        let length = 30_u32 * 44_100 * 2;
        let wav = wav_header(length);
        let calls = Arc::new(AtomicUsize::new(0));
        let reads = calls.clone();
        let window = Window::new(length as u64 + 44, Arc::default(), move |start, end| {
            reads.fetch_add(1, Ordering::Relaxed);
            let mut block = vec![0; (end - start + 1) as usize];
            if start == 0 {
                block[..wav.len()].copy_from_slice(&wav);
            }
            Ok(block)
        });
        let mut decoder = probe(window).unwrap();
        assert_eq!(decoder.next(), Some(0.0));
        assert_eq!(calls.load(Ordering::Relaxed), 1);
        for seconds in [20, 2] {
            decoder.try_seek(std::time::Duration::from_secs(seconds)).unwrap();
            assert_eq!(decoder.next(), Some(0.0));
        }
        assert!(calls.load(Ordering::Relaxed) <= 4);
        decoder.set_stream_duration(Duration::from_millis(30_420));
        assert_eq!(decoder.total_duration(), Some(Duration::from_secs(30)));
        decoder.set_stream_duration(Duration::from_secs(120));
        assert_eq!(decoder.total_duration(), Some(Duration::from_secs(120)));
    }
}
