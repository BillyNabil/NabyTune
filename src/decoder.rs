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

pub struct AudioSource {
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

    /// Decodes the next packet of our track into `buffer`. False at the end of the stream.
    fn refill(&mut self) -> bool {
        if self.failure.is_some() {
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

    fn seek_to(&mut self, to: Duration) -> Result<(), String> {
        rodio::Source::try_seek(self, to).map_err(|e| e.to_string())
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
        self.format
            .seek(SeekMode::Accurate, SeekTo::Time { time: Time::from(pos.as_secs_f64()), track_id: Some(self.track_id) })
            .map_err(|e| SeekError::Other(Box::new(e)))?;
        self.decoder.reset();
        self.failure = None;
        self.buffer.clear();
        self.pos = 0;
        Ok(())
    }
}
