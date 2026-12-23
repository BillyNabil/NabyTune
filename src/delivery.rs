//! Sequential HTTP audio input. A cache miss does not normally cost a round trip.
//! The decoder owns the body, never the audio callback. A seek drops the old
//! connection, validates the server's offset and starts a new response there.
use std::io::{self, Read};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::Instant;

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
    progress: Arc<loading::Progress>,
    renewed: bool,
    retried: bool,
    explicit_ranges: bool,
}

#[derive(Debug, Copy, Clone, PartialEq)]
enum Problem {
    Status(u16),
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
            Self::Status(401 | 403 | 410) => NetworkFault::Denied,
            Self::Status(429) => NetworkFault::Limited,
            Self::Timeout | Self::Status(408 | 504) => NetworkFault::Timeout,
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

impl Delivery {
    pub(crate) fn new(client: Client, item: Stream, progress: Arc<loading::Progress>) -> Self {
        Self {
            client,
            item,
            body: None,
            progress,
            renewed: false,
            retried: false,
            explicit_ranges: false,
        }
    }

    fn connect(&mut self, start: u64) -> Result<(), Problem> {
        self.body = None;
        // Use the blocking client's per-read timeout. A RequestBuilder timeout
        // would also expire the stream while paused or playing a long track.
        let mut get = self.client.get(&self.item.url).header("user-agent", self.item.user_agent);
        if start != 0 {
            get = get.header("range", format!("bytes={start}-"));
        }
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
            if !self.explicit_ranges && self.body.as_ref().is_none_or(|b| b.next != at || b.limit <= at) {
                self.connect(at)?;
                check(stop)?;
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

    pub(crate) fn block(
        &mut self,
        start: u64,
        end: u64,
        stop: &AtomicBool,
        mut renew: impl FnMut(&str) -> anyhow::Result<Stream>,
    ) -> io::Result<Vec<u8>> {
        if start > end || end >= self.item.content_length || end - start >= 1024 * 1024 {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "invalid audio block"));
        }
        let since = Instant::now();
        loop {
            let err = match self.fetch(start, end, stop) {
                Ok(bytes) => {
                    self.progress.set_network_fault(None);
                    return Ok(bytes);
                }
                Err(e) => e,
            };
            self.body = None;
            if err == Problem::Cancelled || check(stop).is_err() {
                return Err(io::Error::other("playback cancelled"));
            }
            crate::audio::log(format!(
                "audio transfer {err:?} offset={start} elapsed_ms={}",
                since.elapsed().as_millis()
            ));
            match err {
                // A stale link after a pause may need refreshing. Never splice
                // data from a different upload, bitrate, or encoding revision.
                Problem::Status(401 | 403 | 410) if !self.renewed && self.item.rendition.is_some() => {
                    self.renewed = true;
                    if let Ok(new) = renew(&self.item.video_id) {
                        if new.video_id == self.item.video_id
                            && new.content_length == self.item.content_length
                            && new.rendition == self.item.rendition
                            && new.url != self.item.url
                        {
                            self.item = new;
                            self.explicit_ranges = false;
                            continue;
                        }
                    }
                }
                Problem::Interrupted | Problem::Timeout | Problem::Status(408 | 500 | 502..=504) if !self.retried => {
                    self.retried = true;
                    continue;
                }
                _ => {}
            }
            self.progress.set_network_fault(Some(err.fault()));
            return Err(io::Error::other(format!("audio transfer failed: {err:?}")));
        }
    }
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
            bitrate: None,
            length: Duration::from_secs(190),
            loudness_db: 0.0,
            user_agent: "NabyTune-Test",
        };
        let http = Client::builder().no_proxy().timeout(Duration::from_secs(4)).build().unwrap();
        Delivery::new(http, item, Arc::new(loading::Progress::new(Arc::default())))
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
        assert_eq!(d.progress.network_fault(), None);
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
            assert_eq!(d.progress.network_fault(), Some(NetworkFault::Denied));
            assert!(!error.to_string().contains("secret"));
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
        assert_eq!(d.progress.network_fault(), None);
        assert!(d.block(4, 7, &AtomicBool::new(false), |_| panic!()).is_err());
        assert_eq!(d.progress.network_fault(), Some(NetworkFault::Limited));
        worker.join().unwrap();
    }
}
