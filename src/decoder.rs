//! Symphonia decodes local files, buffered addons and progressive YouTube streams.
//! The first packet describes the signal sent to the output device.

use std::io::Cursor;
use std::time::Duration;

use rodio::source::SeekError;
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{DecoderOptions, CODEC_TYPE_NULL};
use symphonia::core::errors::Error;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo};
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;
use symphonia::core::units::Time;

pub(crate) type Opener = std::sync::Arc<dyn Fn() -> Result<AudioSource, String> + Send + Sync>;

pub struct AudioSource {
    pub(crate) reopen: Option<Opener>,
    at_end: bool,
    format: Box<dyn FormatReader>,
    decoder: Box<dyn symphonia::core::codecs::Decoder>,
    track_id: u32,
    /// The current packet's samples, interleaved.
    buffer: Vec<f32>,
    pos: usize,
    channels: u16,
    rate: u32,
    duration: Option<Duration>,
    failure: Option<String>,
    #[allow(dead_code)] // The standalone decoder examples only inspect samples.
    pub quality: String,
}

/// A track's encoded bytes, shared: the playing decoder reads them, and the audio engine keeps
/// a hold on them to start the track again on another output device.
#[derive(Clone)]
pub struct Bytes(std::sync::Arc<Vec<u8>>);

impl Bytes {
    pub fn new(bytes: Vec<u8>) -> Self {
        Self(std::sync::Arc::new(bytes))
    }
}

impl From<Vec<u8>> for Bytes {
    fn from(bytes: Vec<u8>) -> Self {
        Self::new(bytes)
    }
}

impl AsRef<[u8]> for Bytes {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

impl AudioSource {
    pub(crate) fn from_opener(open: Opener) -> Result<Self, String> {
        // A malformed container must not take down the worker during a retry.
        let mut source = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| open())).map_err(|_| "decoder probe failed")??;
        source.reopen = Some(open);
        Ok(source)
    }

    pub fn new(bytes: impl Into<Bytes>) -> Result<Self, String> {
        Self::open(Box::new(Cursor::new(bytes.into())))
    }

    pub fn open(input: Box<dyn MediaSource>) -> Result<Self, String> {
        let stream = MediaSourceStream::new(input, Default::default());
        // No hint: the bytes say what they are ("ftyp", "fLaC", "OggS", "ID3"…).
        let hint = Hint::new();
        let probed = symphonia::default::get_probe()
            .format(&hint, stream, &FormatOptions { enable_gapless: true, ..Default::default() }, &MetadataOptions::default())
            .map_err(|e| format!("probe: {e}"))?;
        let format = probed.format;
        let track = format.tracks().iter().find(|t| t.codec_params.codec != CODEC_TYPE_NULL).ok_or("no audio track")?;
        let params = &track.codec_params;
        let decoder = symphonia::default::get_codecs()
            .make(params, &DecoderOptions::default())
            .map_err(|e| format!("codec: {e}"))?;
        let duration = match (params.n_frames, params.time_base) {
            (Some(frames), Some(base)) => {
                let t = base.calc_time(frames);
                Some(Duration::from_secs(t.seconds) + Duration::from_secs_f64(t.frac))
            }
            _ => None,
        }
        // Fragmented MP4 (DASH, HLS) states no length up front: 0 there means "not said".
        .filter(|d| !d.is_zero());
        use symphonia::core::codecs::{CODEC_TYPE_AAC, CODEC_TYPE_ALAC, CODEC_TYPE_FLAC, CODEC_TYPE_MP3, CODEC_TYPE_VORBIS};
        let codec = match params.codec {
            CODEC_TYPE_AAC => "AAC",
            CODEC_TYPE_MP3 => "MP3",
            CODEC_TYPE_VORBIS => "Vorbis",
            CODEC_TYPE_FLAC => "FLAC",
            CODEC_TYPE_ALAC => "ALAC",
            _ => "PCM",
        };
        let quality = match (params.bits_per_sample, params.sample_rate) {
            (Some(bits), Some(rate)) => format!("{codec} {bits}-bit/{} kHz", rate as f64 / 1000.0),
            _ => codec.to_string(),
        };
        let mut source = Self {
            quality,
            reopen: None,
            at_end: false,
            track_id: track.id,
            channels: params.channels.map_or(2, |c| c.count() as u16),
            rate: params.sample_rate.unwrap_or(44_100),
            duration,
            failure: None,
            format,
            decoder,
            buffer: Vec::new(),
            pos: 0,
        };
        // The first packet tells the truth about the layout even when the container doesn't.
        if !source.refill() {
            return Err(source.failure.unwrap_or_else(|| "no audio in the stream".into()));
        }
        Ok(source)
    }

    // A hybrid MP4 may list only its first fragment in the sample table.
    // Preserve precise, complete container metadata when the two agree.
    #[allow(dead_code)] // Standalone file decoders have no stream metadata.
    pub(crate) fn set_stream_duration(&mut self, length: Duration) {
        if !length.is_zero() && self.duration.is_none_or(|d| length.saturating_sub(d) > Duration::from_secs(2)) {
            self.duration = Some(length);
        }
    }

    /// Drop complete PCM frames without emitting them to the playhead. This
    /// also handles unindexed files and fragmented AAC with an unknown duration.
    fn discard_frames(&mut self, mut frames: u64, cancelled: &dyn Fn() -> bool) -> Result<(), String> {
        loop {
            if cancelled() {
                return Err("superseded seek".into());
            }
            if self.pos >= self.buffer.len() && !self.refill() {
                if let Some(error) = self.failure.take() {
                    return Err(error);
                }
                self.at_end = true;
                return Ok(());
            }
            let channels = usize::from(self.channels);
            let available = (self.buffer.len() - self.pos) / channels;
            if available == 0 {
                return Err("incomplete PCM frame".into());
            }
            if frames < available as u64 {
                self.pos += frames as usize * channels;
                return Ok(());
            }
            self.pos = self.buffer.len();
            frames -= available as u64;
        }
    }

    /// Decodes the next packet of our track into `buffer`. False at the end of the stream.
    fn refill(&mut self) -> bool {
        if self.at_end || self.failure.is_some() {
            return false;
        }
        let mut damaged = 0;
        loop {
            let packet = match self.format.next_packet() {
                Ok(packet) => packet,
                // Symphonia signals the normal end with UnexpectedEof. A network
                // short read is converted to InvalidData by the range reader.
                Err(Error::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof && damaged == 0 => return false,
                Err(e) => {
                    self.failure = Some(format!("demux: {e}"));
                    return false;
                }
            };
            if packet.track_id() != self.track_id {
                continue;
            }
            match self.decoder.decode(&packet) {
                Ok(decoded) => {
                    let spec = *decoded.spec();
                    let channels = spec.channels.count() as u16;
                    if channels == 0 || channels > 32 || spec.rate == 0 || spec.rate > 768_000
                        || (!self.buffer.is_empty() && (channels != self.channels || spec.rate != self.rate))
                    {
                        self.failure = Some("invalid or changing output format".into());
                        return false;
                    }
                    self.channels = channels;
                    self.rate = spec.rate;
                    let mut samples = SampleBuffer::<f32>::new(decoded.capacity() as u64, spec);
                    samples.copy_interleaved_ref(decoded);
                    self.buffer.clear();
                    self.buffer.extend_from_slice(samples.samples());
                    self.pos = 0;
                    if !self.buffer.is_empty() {
                        return true;
                    }
                }
                // Skip an isolated damaged packet. A broken stream must not
                // masquerade as the end of the song, or loop forever.
                Err(Error::DecodeError(_)) if damaged < 8 => damaged += 1,
                Err(e) => {
                    self.failure = Some(format!("decode: {e}"));
                    return false;
                }
            }
        }
    }
}

/// AAC overshoots full scale on loud masters (a peak of 1.18 measured on an ordinary
/// track). Hard clipping there crackles; this leaves everything under 0.9 untouched
/// and bends the rest smoothly towards 1.0.
fn soft_limit(x: f32) -> f32 {
    const KNEE: f32 = 0.9;
    let a = x.abs();
    if a <= KNEE {
        x
    } else {
        x.signum() * (KNEE + (1.0 - KNEE) * ((a - KNEE) / (1.0 - KNEE)).tanh())
    }
}

impl Iterator for AudioSource {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        if self.pos >= self.buffer.len() && !self.refill() {
            return None;
        }
        let sample = self.buffer[self.pos];
        self.pos += 1;
        Some(soft_limit(sample))
    }
}

impl crate::prefetch::Decode for AudioSource {
    /// The rest of the current packet, then the next one each call.
    fn read_into(&mut self, out: &mut Vec<f32>) -> bool {
        if self.pos >= self.buffer.len() && !self.refill() {
            return false;
        }
        out.extend(self.buffer[self.pos..].iter().map(|s| soft_limit(*s)));
        self.pos = self.buffer.len();
        true
    }

    fn failure(&self) -> Option<String> {
        self.failure.clone()
    }

    fn seek_to(&mut self, to: Duration, cancelled: &dyn Fn() -> bool) -> Result<(), String> {
        let Err(error) = self.seek_native(to, cancelled) else { return Ok(()) };
        if cancelled() {
            return Err("superseded seek".into());
        }
        let Some(open) = self.reopen.clone() else { return Err(error.to_string()) };
        // A failed demuxer seek can leave the atom iterator in the middle of a
        // fragment. Reopen this exact recording once, on the decoder thread,
        // and advance from the beginning without trusting the broken index.
        #[cfg(windows)]
        crate::prefetch::log(format!("seek at {} ms: retrying from a fresh decoder", to.as_millis()));
        let mut fresh = Self::from_opener(open)?;
        if (fresh.channels, fresh.rate) != (self.channels, self.rate) {
            return Err("audio format changed during seek".into());
        }
        let frames = (to.as_secs_f64() * f64::from(fresh.rate)).round() as u64;
        fresh.discard_frames(frames, cancelled)?;
        *self = fresh;
        #[cfg(windows)]
        crate::prefetch::log(format!("seek at {} ms: {}", to.as_millis(), if self.at_end { "end of audio" } else { "recovered" }));
        Ok(())
    }
}

impl rodio::Source for AudioSource {
    /// None: the layout never changes within a track. A frame length here makes rodio
    /// rebuild its sample-rate converter at every frame's end, which with a packet-sized
    /// frame is some 43 seams a second when the device runs at 48 kHz: the crackle.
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
    fn try_seek(&mut self, pos: Duration) -> Result<(), SeekError> {
        self.seek_native(pos, &|| false)
    }
}

impl AudioSource {
    fn seek_native(&mut self, pos: Duration, cancelled: &dyn Fn() -> bool) -> Result<(), SeekError> {
        // Some fragmented MP4 files report only the first fragment's duration.
        // Trust a successful seek beyond that value. If the demuxer confirms
        // the boundary, EOF itself is a valid position with no packet to read.
        let landed = match self.format.seek(SeekMode::Accurate, SeekTo::Time {
            time: Time::from(pos.as_secs_f64()), track_id: Some(self.track_id),
        }) {
            Ok(landed) => landed,
            Err(e) => {
                let boundary = matches!(&e, Error::IoError(io) if io.kind() == std::io::ErrorKind::UnexpectedEof)
                    || matches!(e, Error::SeekError(symphonia::core::errors::SeekErrorKind::OutOfRange));
                if !boundary || self.duration.is_none_or(|length| pos < length) {
                    return Err(SeekError::Other(Box::new(e)));
                }
                self.buffer.clear();
                self.pos = 0;
                self.failure = None;
                self.at_end = true;
                return Ok(());
            }
        };
        self.decoder.reset();
        self.failure = None;
        self.at_end = false;
        self.buffer.clear();
        self.pos = 0;
        // The index identifies a packet, not necessarily the requested frame.
        // Read the first packet now so a failed range fetch is recoverable here.
        let ticks = landed.required_ts.saturating_sub(landed.actual_ts);
        let frames = self.format.tracks().iter().find(|t| t.id == self.track_id)
            .and_then(|t| t.codec_params.time_base)
            .map(|base| {
                let delta = base.calc_time(ticks);
                ((delta.seconds as f64 + delta.frac) * f64::from(self.rate)).round() as u64
            }).unwrap_or(0);
        self.discard_frames(frames, cancelled)
            .map_err(|e| SeekError::Other(Box::new(std::io::Error::other(e))))
    }
}
