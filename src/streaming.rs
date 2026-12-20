//! A seekable window onto encoded audio. All reads run on the load or decode
//! worker. The output callback only consumes PCM from the bounded ring.

use std::io::{self, Read, Seek, SeekFrom};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use symphonia::core::io::MediaSource;

use crate::decoder::AudioSource;
use crate::youtube::Stream;

/// About eight seconds at 128 kbps. A skip wastes at most one in-flight window.
const WINDOW: u64 = 128 * 1024;

struct Window<F> {
    length: u64,
    at: u64,
    start: u64,
    bytes: Vec<u8>,
    fetch: F,
    seekable: Arc<AtomicBool>,
    cancel: Arc<AtomicBool>,
}

impl<F> Window<F> {
    fn new(length: u64, cancel: Arc<AtomicBool>, fetch: F) -> Self {
        Self {
            length,
            at: 0,
            start: 0,
            bytes: Vec::new(),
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
        if self.at < self.start || self.at - self.start >= self.bytes.len() as u64 {
            let start = self.at / WINDOW * WINDOW;
            let count = WINDOW.min(self.length - start);
            let bytes = (self.fetch)(start, start + count - 1)?;
            if bytes.len() as u64 != count {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "incorrect audio range length"));
            }
            self.start = start;
            self.bytes = bytes;
        }
        let offset = (self.at - self.start) as usize;
        let n = target.len().min(self.bytes.len() - offset);
        target[..n].copy_from_slice(&self.bytes[offset..offset + n]);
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

pub fn open(http: &reqwest::blocking::Client, stream: &Stream, cancel: &Arc<AtomicBool>) -> Result<AudioSource, String> {
    let (client, item, stop) = (http.clone(), stream.clone(), cancel.clone());
    let window = Window::new(item.content_length, stop.clone(), move |start, end| {
        item.range(&client, start, end, &stop).map_err(io::Error::other)
    });
    match probe(window) {
        Ok(source) => Ok(source),
        Err(e) if cancel.load(Ordering::Acquire) => Err(e),
        Err(_) => {
            // Missing early metadata, or a host that ignored byte ranges.
            let bytes = stream.download(http, cancel).map_err(|e| e.to_string())?;
            AudioSource::new(bytes)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rodio::Source;
    use std::sync::atomic::AtomicUsize;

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
        cancel.store(true, Ordering::Release);
        assert!(source.read(&mut data).is_err());
        assert_eq!(calls.load(Ordering::Relaxed), 2);
        for size in [0, 3, 5] {
            let mut invalid = Window::new(4, Arc::default(), move |_, _| Ok(vec![0; size]));
            assert_eq!(invalid.read(&mut data).unwrap_err().kind(), io::ErrorKind::InvalidData);
        }
    }

    #[test]
    fn decoder_starts_before_the_end_and_seeks_in_both_directions() {
        // 30 seconds of synthetic mono PCM, generated one range at a time.
        let length = 30_u32 * 44_100 * 2;
        let mut wav = b"RIFF____WAVEfmt \x10\0\0\0\x01\0\x01\0\x44\xac\0\0\x88\x58\x01\0\x02\0\x10\0data____".to_vec();
        wav[4..8].copy_from_slice(&(length + 36).to_le_bytes());
        wav[40..44].copy_from_slice(&length.to_le_bytes());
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
    }
}
