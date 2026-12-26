//! Sequential HTTP audio input. A cache miss does not normally cost a round trip.
//! The read-ahead worker owns the body, never the audio callback. A seek drops the old
//! connection, validates the server's offset and starts a new response there.
use std::io::{self, Read};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use nabytune::loading::{self, NetworkFault};
use reqwest::blocking::{Client, Response};

use crate::youtube::Stream;

struct Body {
    next: u64,
    // Exclusive, even for servers that cap each response.
    limit: u64,
    response: Response,
}

pub(crate) struct Delivery {
    client: Client,
    item: Stream,
    body: Option<Body>,
    last_refresh: Option<Instant>,
    failures: Vec<Instant>,
    explicit_ranges: bool,
}

#[derive(Debug, Copy, Clone, PartialEq)]
enum Problem {
    Status(u16),
    Expired,
    Interrupted,
    Timeout,
    Invalid,
    Cancelled,
}

impl Problem {
    fn request(e: &reqwest::Error) -> Self {
        match e.status() {
            Some(status) => Self::Status(status.as_u16()),
            None if e.is_timeout() => Self::Timeout,
            _ => Self::Interrupted,
        }
    }

    fn fault(self) -> NetworkFault {
        match self {
            Self::Status(code) => NetworkFault::from_status(code),
            Self::Expired => NetworkFault::Expired,
            Self::Timeout => NetworkFault::Timeout,
            _ => NetworkFault::Interrupted,
        }
    }
}

fn check(stop: &AtomicBool) -> Result<(), Problem> {
    if stop.load(Ordering::Acquire) || loading::stopped() {
        Err(Problem::Cancelled)
    } else {
        Ok(())
    }
}

// A short or misaligned response must never be interpreted as a clean end of song.
fn limit(header: &str, start: u64, length: u64) -> Option<u64> {
    let (range, total) = header.strip_prefix("bytes ")?.split_once('/')?;
    let (from, to) = range.split_once('-')?;
    let end = to.parse::<u64>().ok()?;
    (from.parse::<u64>().ok()? == start && total.parse::<u64>().ok()? == length && end >= start && end < length).then(|| end + 1)
}

// Small enough to arrive whole while the read-ahead buffer is full and nobody reads.
const WINDOW: u64 = 256 * 1024;

impl Delivery {
    pub(crate) fn new(client: Client, item: Stream) -> Self {
        Self {
            client,
            item,
            body: None,
            last_refresh: None,
            failures: Vec::new(),
            explicit_ranges: false,
        }
    }

    fn connect(&mut self, start: u64) -> Result<(), Problem> {
        self.body = None;
        // Use the blocking client's per-read timeout. A RequestBuilder timeout
        // would also expire the stream while paused or playing a long track.
        let mut get = self.client.get(&self.item.url).header("user-agent", self.item.user_agent);
        // A window at a time: asked for a whole file, YouTube sends it at about the speed it
        // plays (16 KB/s, or nothing for seconds), and a window at megabytes a second.
        let last = (start + WINDOW).min(self.item.content_length) - 1;
        get = get.header("range", format!("bytes={start}-{last}"));
        let response = get.send().map_err(|e| Problem::request(&e))?;
        let code = response.status().as_u16();
        let total = self.item.content_length;
        let limit = match code {
            200 | 206 if response.headers().contains_key("content-range") => {
                let h = response.headers()["content-range"].to_str().map_err(|_| Problem::Invalid)?;
                limit(h, start, total).ok_or(Problem::Invalid)?
            }
            // Some hosts support only the explicit byte-window protocol. Never
            // use byte zero from a 200 as the answer to a nonzero seek.
            200 if start != 0 || response.content_length().is_some_and(|n| n < total) => {
                self.explicit_ranges = true;
                return Ok(());
            }
            200 => total,
            206 => return Err(Problem::Invalid),
            status => return Err(Problem::Status(status)),
        };
        if response.content_length().is_some_and(|n| n != limit - start) {
            return Err(Problem::Invalid);
        }
        self.body = Some(Body {
            next: start,
            limit,
            response,
        });
        Ok(())
    }

    fn fetch(&mut self, start: u64, end: u64, stop: &AtomicBool) -> Result<Vec<u8>, Problem> {
        let mut data = vec![0; (end - start + 1) as usize];
        let mut at = start;
        while at <= end {
            check(stop)?;
            if self.explicit_ranges || self.body.as_ref().is_none_or(|b| b.next != at || b.limit <= at) {
                // Finish an open body. Only a new request needs a current link.
                if self.item.expires_at.is_some_and(|expiry| Instant::now() >= expiry) {
                    return Err(Problem::Expired);
                }
                if !self.explicit_ranges {
                    self.connect(at)?;
                    check(stop)?;
                }
            }
            if self.explicit_ranges {
                return self
                    .item
                    .range(&self.client, start, end, stop)
                    .map_err(|e| e.downcast_ref::<reqwest::Error>().map_or(Problem::Interrupted, Problem::request));
            }
            let b = self.body.as_mut().ok_or(Problem::Invalid)?;
            let until = b.limit.min(end + 1);
            let buf = &mut data[(at - start) as usize..(until - start) as usize];
            let n = match b.response.read(buf) {
                Ok(0) => return Err(Problem::Interrupted),
                Ok(n) => n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) if e.kind() == io::ErrorKind::TimedOut => return Err(Problem::Timeout),
                Err(_) => return Err(Problem::Interrupted),
            };
            at += n as u64;
            b.next = at;
        }
        if at == self.item.content_length {
            self.body = None;
        }
        Ok(data)
    }

    /// Containers with late metadata may require a bounded, fully buffered read.
    /// Preserve completed windows and the same renewal budget as the initial probe.
    pub(crate) fn buffered(
        &mut self,
        stop: &AtomicBool,
        mut renew: impl FnMut(&str) -> anyhow::Result<Stream>,
    ) -> Result<Vec<u8>, NetworkFault> {
        let size = self.item.content_length;
        if !(1..=32 * 1024 * 1024).contains(&size) {
            return Err(NetworkFault::Interrupted);
        }
        let mut bytes = Vec::with_capacity(size as usize);
        while (bytes.len() as u64) < size {
            let start = bytes.len() as u64;
            let end = (start + WINDOW).min(size) - 1;
            let data = self.block(start, end, stop, &mut renew)?;
            if data.len() as u64 != end - start + 1 {
                return Err(NetworkFault::Interrupted);
            }
            bytes.extend_from_slice(&data);
        }
        Ok(bytes)
    }

    pub(crate) fn block(
        &mut self,
        start: u64,
        end: u64,
        stop: &AtomicBool,
        mut renew: impl FnMut(&str) -> anyhow::Result<Stream>,
    ) -> Result<Vec<u8>, NetworkFault> {
        if start > end || end >= self.item.content_length || end - start >= 1024 * 1024 {
            return Err(NetworkFault::Interrupted);
        }
        let since = Instant::now();
        let mut retries = 0usize;
        let mut refreshed = false;
        loop {
            let err = match self.fetch(start, end, stop) {
                Ok(bytes) => {
                    if retries != 0 || refreshed {
                        crate::audio::log(format!("audio recovered offset={start} elapsed_ms={}", since.elapsed().as_millis()));
                    }
                    return Ok(bytes);
                }
                Err(e) => e,
            };
            self.body = None;
            if err == Problem::Cancelled || check(stop).is_err() {
                return Err(NetworkFault::Interrupted);
            }
            crate::audio::log(format!(
                "audio transfer {err:?} offset={start} elapsed_ms={}",
                since.elapsed().as_millis()
            ));
            match err {
                // One fresh metadata lookup for a potentially stale URL. No
                // credential changes, client rotation, or replay of a denied URL.
                Problem::Expired | Problem::Status(403 | 410)
                    if !refreshed
                        && self.item.rendition.is_some()
                        && self.last_refresh.is_none_or(|t| t.elapsed() >= Duration::from_secs(120)) =>
                {
                    if err != Problem::Expired && !backoff(stop, 1500) {
                        return Err(NetworkFault::Interrupted);
                    }
                    self.last_refresh = Some(Instant::now());
                    refreshed = true;
                    match renew(&self.item.video_id) {
                        Ok(new)
                            if new.video_id == self.item.video_id
                                && new.content_length == self.item.content_length
                                && new.rendition == self.item.rendition
                                && new.url != self.item.url =>
                        {
                            self.item = new;
                            self.explicit_ranges = false;
                            continue;
                        }
                        Err(e) => {
                            let fault = crate::youtube::playback_fault(&e).unwrap_or(NetworkFault::Interrupted);
                            crate::audio::log(format!("audio renewal failed reason={fault:?} offset={start}"));
                            return Err(fault);
                        }
                        _ => {}
                    }
                }
                // A new interruption later in the song gets its own budget,
                // with a sliding cap to protect slow or overloaded servers.
                Problem::Interrupted | Problem::Timeout | Problem::Status(408 | 500 | 502..=504) => {
                    self.failures.retain(|t| t.elapsed() < Duration::from_secs(60));
                    if retries < 3 && self.failures.len() < 6 && since.elapsed() < Duration::from_secs(24) {
                        let delay = [250, 900, 2200][retries];
                        if !backoff(stop, delay) {
                            return Err(NetworkFault::Interrupted);
                        }
                        self.failures.push(Instant::now());
                        retries += 1;
                        continue;
                    }
                }
                _ => {}
            }
            return Err(err.fault());
        }
    }
}

// A skip, seek or shutdown can interrupt a pending recovery.
fn backoff(stop: &AtomicBool, millis: u64) -> bool {
    let end = Instant::now() + Duration::from_millis(millis);
    while let Some(left) = end.checked_duration_since(Instant::now()) {
        if check(stop).is_err() {
            return false;
        }
        std::thread::sleep(left.min(Duration::from_millis(25)));
    }
    check(stop).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::sync::atomic::AtomicUsize;
    use std::time::Duration;

    // A local origin; no live credentials, audio accounts or unreliable external
    // servers in CI. A wrong number of connections fails rather than hanging.
    fn origin(replies: Vec<(String, Vec<u8>)>) -> (String, std::thread::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let url = format!("http://{}/audio", listener.local_addr().unwrap());
        let worker = std::thread::spawn(move || {
            let mut requests = vec![];
            for (headers, data) in replies {
                let deadline = Instant::now() + Duration::from_secs(6);
                let mut socket = loop {
                    if let Ok((socket, _)) = listener.accept() {
                        break socket;
                    }
                    assert!(Instant::now() < deadline, "missing audio request");
                    std::thread::sleep(Duration::from_millis(3));
                };
                socket.set_nonblocking(false).unwrap();
                socket.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
                let mut reader = BufReader::new(&socket);
                let mut request = String::new();
                while !request.ends_with("\r\n\r\n") {
                    assert!(reader.read_line(&mut request).unwrap() > 0);
                }
                requests.push(request.to_ascii_lowercase());
                write!(socket, "HTTP/1.1 {headers}\r\nConnection: close\r\n\r\n").unwrap();
                let _ = socket.write_all(&data);
            }
            requests
        });
        (url, worker)
    }

    fn fixture(url: String, size: u64) -> Delivery {
        let item = Stream {
            url,
            content_length: size,
            video_id: "abcdefghijk".into(),
            rendition: Some((140, "test".into())),
            expires_at: None,
            bitrate: None,
            length: Duration::from_secs(190),
            loudness_db: 0.0,
            user_agent: "NabyTune-Test",
        };
        let http = Client::builder().no_proxy().timeout(Duration::from_secs(4)).build().unwrap();
        Delivery::new(http, item)
    }

    #[test]
    fn three_minutes_of_pcm_cross_two_minutes_in_one_request() {
        const SIZE: usize = 180 * 8000 * 2;
        let data: Vec<_> = (0..SIZE).map(|i| (i % 251) as u8).collect();
        let (url, worker) = origin(vec![(format!("200 OK\r\nContent-Length: {SIZE}"), data.clone())]);
        let mut d = fixture(url, SIZE as u64);
        for start in (0..SIZE).step_by(32768) {
            let until = (start + 32768).min(SIZE);
            let actual = d
                .block(start as u64, until as u64 - 1, &AtomicBool::new(false), |_| panic!())
                .unwrap();
            assert_eq!(actual, data[start..until]);
        }
        assert_eq!(worker.join().unwrap().len(), 1);
        assert!(d.body.is_none());
    }

    #[test]
    fn a_file_is_asked_for_in_windows() {
        let size = WINDOW + 4;
        let data: Vec<_> = (0..size).map(|i| (i % 251) as u8).collect();
        let part = |a: u64, b: u64| {
            (
                format!(
                    "206 Partial Content\r\nContent-Range: bytes {a}-{}/{size}\r\nContent-Length: {}",
                    b - 1,
                    b - a
                ),
                data[a as usize..b as usize].to_vec(),
            )
        };
        let (url, worker) = origin(vec![part(0, WINDOW), part(WINDOW, size)]);
        let mut d = fixture(url, size);
        // One read across the edge between the two.
        let actual = d.block(0, size - 1, &AtomicBool::new(false), |_| panic!()).unwrap();
        assert_eq!(actual, data);
        let requests = worker.join().unwrap();
        assert!(requests[0].contains(&format!("range: bytes=0-{}\r", WINDOW - 1)));
        assert!(requests[1].contains(&format!("range: bytes={WINDOW}-{}\r", size - 1)));
    }

    #[test]
    fn disconnect_resumes_from_the_first_uncommitted_block() {
        let (url, worker) = origin(vec![
            ("200 OK\r\nContent-Length: 8".into(), b"abcdX".to_vec()),
            (
                "206 Partial Content\r\nContent-Range: bytes 4-7/8\r\nContent-Length: 4".into(),
                b"efgh".to_vec(),
            ),
        ]);
        let mut d = fixture(url, 8);
        let stop = AtomicBool::new(false);
        assert_eq!(d.block(0, 3, &stop, |_| panic!()).unwrap(), b"abcd");
        assert_eq!(d.block(4, 7, &stop, |_| panic!()).unwrap(), b"efgh");
        let requests = worker.join().unwrap();
        assert!(requests[1].contains("range: bytes=4-"));
    }

    #[test]
    fn consecutive_interruptions_are_recoverable_without_jumping_bytes() {
        let (url, worker) = origin(vec![
            ("503 Service Unavailable\r\nContent-Length: 0".into(), vec![]),
            ("200 OK\r\nContent-Length: 12".into(), b"abcd!".to_vec()),
            (
                "206 Partial Content\r\nContent-Range: bytes 4-11/12\r\nContent-Length: 8".into(),
                b"efgh!".to_vec(),
            ),
            (
                "206 Partial Content\r\nContent-Range: bytes 8-11/12\r\nContent-Length: 4".into(),
                b"ijkl".to_vec(),
            ),
        ]);
        let mut d = fixture(url, 12);
        let mut bytes = Vec::new();
        for start in [0, 4, 8] {
            bytes.extend(d.block(start, start + 3, &AtomicBool::new(false), |_| panic!()).unwrap());
        }
        assert_eq!(bytes, b"abcdefghijkl");
        let requests = worker.join().unwrap();
        assert_eq!(requests.len(), 4);
        assert!(requests[2].contains("range: bytes=4-"));
        assert!(requests[3].contains("range: bytes=8-"));
    }

    #[test]
    fn long_pause_renews_before_sending_an_expired_request_and_keeps_the_offset() {
        let (url, worker) = origin(vec![(
            "206 Partial Content\r\nContent-Range: bytes 4-7/8\r\nContent-Length: 4".into(),
            b"efgh".to_vec(),
        )]);
        let mut d = fixture(url, 8);
        let mut fresh = d.item.clone();
        fresh.url.push_str("?fresh");
        d.item.expires_at = Some(Instant::now());
        assert_eq!(d.block(4, 7, &AtomicBool::new(false), |_| Ok(fresh.clone())).unwrap(), b"efgh");
        let logs = worker.join().unwrap();
        assert!(logs[0].contains("get /audio?fresh "));
        assert!(logs[0].contains("range: bytes=4-7"));
    }

    #[test]
    fn expired_link_respects_cancellation_and_a_login_decision() {
        let mut d = fixture("http://127.0.0.1:1/audio".into(), 8);
        d.item.expires_at = Some(Instant::now());
        assert_eq!(d.buffered(&AtomicBool::new(true), |_| panic!()), Err(NetworkFault::Interrupted));
        let fault = NetworkFault::LoginRequired;
        assert_eq!(
            d.buffered(&AtomicBool::new(false), |_| Err(crate::youtube::PlaybackDenied(fault).into())),
            Err(fault)
        );
        assert_eq!(d.buffered(&AtomicBool::new(false), |_| panic!()), Err(NetworkFault::Expired));
        d.item.content_length = 32 * 1024 * 1024 + 1;
        assert_eq!(d.buffered(&AtomicBool::new(false), |_| panic!()), Err(NetworkFault::Interrupted));
    }

    #[test]
    fn buffered_renewal_keeps_the_first_window_and_never_replays_it() {
        let size = WINDOW + 4;
        let (url, worker) = origin(vec![
            (
                format!(
                    "206 Partial Content\r\nContent-Range: bytes 0-{}/{size}\r\nContent-Length: {WINDOW}",
                    WINDOW - 1
                ),
                vec![42; WINDOW as usize],
            ),
            ("410 Gone\r\nContent-Length: 0".into(), vec![]),
            (
                format!(
                    "206 Partial Content\r\nContent-Range: bytes {WINDOW}-{}/{size}\r\nContent-Length: 4",
                    size - 1
                ),
                b"abcd".to_vec(),
            ),
        ]);
        let mut d = fixture(url, size);
        let mut fresh = d.item.clone();
        fresh.url.push_str("?fresh");
        let data = d.buffered(&AtomicBool::new(false), |_| Ok(fresh.clone())).unwrap();
        assert!(data[..WINDOW as usize].iter().all(|v| *v == 42));
        assert_eq!(&data[WINDOW as usize..], b"abcd");
        let logs = worker.join().unwrap();
        assert!(logs[1..].iter().all(|r| r.contains(&format!("range: bytes={WINDOW}-"))));
        assert!(logs[2].contains("get /audio?fresh "));
    }

    #[test]
    fn fresh_metadata_can_recover_an_expired_start_link() {
        let (url, worker) = origin(vec![
            ("403 Forbidden\r\nContent-Length: 0".into(), vec![]),
            ("200 OK\r\nContent-Length: 4".into(), b"abcd".to_vec()),
        ]);
        let mut d = fixture(url, 4);
        let mut next = d.item.clone();
        next.url.push_str("?fresh");
        let data = d.block(0, 3, &AtomicBool::new(false), |_| Ok(next.clone())).unwrap();
        assert_eq!(data, b"abcd");
        assert_eq!(worker.join().unwrap().len(), 2);
    }

    #[test]
    fn authorization_errors_and_cancelled_waits_do_not_issue_more_requests() {
        let (url, worker) = origin(vec![("401 Unauthorized\r\nContent-Length: 0".into(), vec![])]);
        let mut d = fixture(url, 8);
        assert_eq!(
            d.block(0, 7, &AtomicBool::new(false), |_| panic!()),
            Err(NetworkFault::Unauthorized)
        );
        assert_eq!(worker.join().unwrap().len(), 1);
        assert!(!backoff(&AtomicBool::new(true), 1500));
    }

    #[test]
    fn expired_link_renews_once_at_same_offset() {
        let (url, worker) = origin(vec![
            ("403 Forbidden\r\nContent-Length: 0".into(), vec![]),
            (
                "206 Partial Content\r\nContent-Range: bytes 524288-524291/524292\r\nContent-Length: 4".into(),
                b"abcd".to_vec(),
            ),
        ]);
        let mut d = fixture(url, 524292);
        let mut fresh = d.item.clone();
        fresh.url.push_str("?new");
        let calls = AtomicUsize::new(0);
        let block = d
            .block(524288, 524291, &AtomicBool::new(false), |id| {
                assert_eq!(id, fresh.video_id);
                calls.fetch_add(1, Ordering::Relaxed);
                Ok(fresh.clone())
            })
            .unwrap();
        assert_eq!(block, b"abcd");
        assert_eq!(calls.load(Ordering::Relaxed), 1);
        assert!(worker.join().unwrap().iter().all(|r| r.contains("range: bytes=524288-")));
    }

    #[test]
    fn persistent_denial_and_changed_rendition_never_loop() {
        for changed in [true, false] {
            let (url, worker) = origin(vec![
                ("403 Forbidden\r\nContent-Length: 0".into(), vec![]);
                if changed { 1 } else { 2 }
            ]);
            let mut d = fixture(url, 8);
            let mut fresh = d.item.clone();
            fresh.url.push_str("?secret");
            if changed {
                fresh.rendition = Some((139, "other".into()));
            }
            let error = d.block(4, 7, &AtomicBool::new(false), |_| Ok(fresh.clone())).unwrap_err();
            assert_eq!(error, NetworkFault::Denied);
            worker.join().unwrap();
        }
    }

    #[test]
    fn rate_limits_cancellation_and_wrong_offsets_are_not_retried() {
        assert_eq!(limit("bytes 4-7/8", 4, 8), Some(8));
        for value in ["bytes 0-3/8", "bytes 4-7/9", "bytes 4-9/8", "bytes 4-3/8", "bytes 4-7/*"] {
            assert_eq!(limit(value, 4, 8), None);
        }
        let (url, worker) = origin(vec![("429 Too Many Requests\r\nContent-Length: 0".into(), vec![])]);
        let mut d = fixture(url, 8);
        assert!(d.block(4, 7, &AtomicBool::new(true), |_| panic!()).is_err());
        assert_eq!(d.block(4, 7, &AtomicBool::new(false), |_| panic!()), Err(NetworkFault::Limited));
        worker.join().unwrap();
    }

    #[test]
    fn denial_at_one_mib_resumes_at_that_byte_and_respects_cooldown() {
        let (url, worker) = origin(vec![
            (
                "206 Partial Content\r\nContent-Range: bytes 1048572-1048575/1048584\r\nContent-Length: 4".into(),
                b"abcd".to_vec(),
            ),
            ("403 Forbidden\r\nContent-Length: 0".into(), vec![]),
            (
                "206 Partial Content\r\nContent-Range: bytes 1048576-1048579/1048584\r\nContent-Length: 4".into(),
                b"efgh".to_vec(),
            ),
            ("403 Forbidden\r\nContent-Length: 0".into(), vec![]),
        ]);
        let mut d = fixture(url, 1048584);
        let stop = AtomicBool::new(false);
        let mut fresh = d.item.clone();
        fresh.url.push_str("?renewed");
        assert_eq!(d.block(1048572, 1048575, &stop, |_| panic!()).unwrap(), b"abcd");
        assert_eq!(d.block(1048576, 1048579, &stop, |_| Ok(fresh.clone())).unwrap(), b"efgh");
        assert_eq!(d.block(1048580, 1048583, &stop, |_| panic!()), Err(NetworkFault::Denied));
        let requests = worker.join().unwrap();
        assert!(requests[1..3].iter().all(|r| r.contains("range: bytes=1048576-")));
        assert!(requests[2].starts_with("get /audio?renewed "));
    }

    #[test]
    fn authentication_and_rate_limits_stop_even_after_a_refresh() {
        for (status, expected) in [
            ("401 Unauthorized", NetworkFault::Unauthorized),
            ("429 Too Many Requests", NetworkFault::Limited),
        ] {
            let (url, worker) = origin(vec![
                ("410 Gone\r\nContent-Length: 0".into(), vec![]),
                (format!("{status}\r\nContent-Length: 0"), vec![]),
            ]);
            let mut d = fixture(url, 4);
            let mut next = d.item.clone();
            next.url.push_str("?renewed");
            assert_eq!(d.block(0, 3, &AtomicBool::new(false), |_| Ok(next.clone())), Err(expected));
            assert_eq!(worker.join().unwrap().len(), 2);
        }
    }

    #[test]
    fn failed_renewal_reports_the_new_failure_instead_of_the_stale_403() {
        for (code, expected) in [
            (429, NetworkFault::Limited),
            (504, NetworkFault::Timeout),
            (503, NetworkFault::Interrupted),
            (401, NetworkFault::Unauthorized),
        ] {
            let (url, worker) = origin(vec![
                ("403 Forbidden\r\nContent-Length: 0".into(), vec![]),
                (format!("{code} Error\r\nContent-Length: 0"), vec![]),
            ]);
            let mut d = fixture(url.clone(), 4);
            let client = d.client.clone();
            let failure = d.block(0, 3, &AtomicBool::new(false), |_| {
                let response = client.get(&url).send()?;
                Err(response.error_for_status().unwrap_err().into())
            });
            assert_eq!(failure, Err(expected));
            assert_eq!(worker.join().unwrap().len(), 2);
        }
    }

    // Run explicitly with --ignored --nocapture. No login, signed URLs in output or saved media.
    #[test]
    #[ignore = "uses live YouTube endpoints"]
    fn live_speech_ranges() {
        let yt = crate::youtube::YouTube::new();
        let mut failures = Vec::new();
        for id in ["jNQXAC9IVRw", "J7DzL2_Na80"] {
            let stream = match yt.resolve(id) {
                Ok(s) => s,
                Err(e) => {
                    let http = e.downcast_ref::<reqwest::Error>();
                    eprintln!(
                        "sample={id} stage=resolve denied={} status={:?} timeout={} connect={}",
                        e.is::<crate::youtube::PlaybackDenied>(),
                        http.and_then(|e| e.status()),
                        http.is_some_and(|e| e.is_timeout()),
                        http.is_some_and(|e| e.is_connect())
                    );
                    failures.push(id);
                    continue;
                }
            };
            let size = stream.content_length;
            let mut reader = Delivery::new(yt.client(), stream);
            let stop = AtomicBool::new(false);
            let offsets = if size > 2 * 1024 * 1024 {
                (0..6).map(|n| n * WINDOW).chain([size / 2, size - 4096]).collect::<Vec<_>>()
            } else {
                (0..size).step_by(WINDOW as usize).collect()
            };
            for start in offsets {
                let end = (start + WINDOW).min(size) - 1;
                let result = reader.block(start, end, &stop, |video| yt.refresh_stream(video));
                eprintln!(
                    "sample={id} stage=read offset={start} length={size} result={:?} refreshed={}",
                    result.as_ref().map(Vec::len),
                    reader.last_refresh.is_some()
                );
                if result.is_err() {
                    failures.push(id);
                    break;
                }
                assert_eq!(result.unwrap().len() as u64, end - start + 1);
            }
        }
        assert!(failures.is_empty(), "live sample failures: {failures:?}");
    }
}
