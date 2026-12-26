//! One route for the player, artwork, lyrics, updates and collaboration.
//! New requests use the latest saved clients. Never switch to direct HTTP on a proxy error.
use anyhow::{anyhow, ensure, Context, Result};
use reqwest::blocking::Client;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::{OnceLock, RwLock};
use std::time::Duration;

#[derive(Clone, PartialEq, Eq)]
pub struct Config {
    pub enabled: bool,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub password: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            enabled: false,
            host: "127.0.0.1".into(),
            port: 1080,
            username: String::new(),
            password: String::new(),
        }
    }
}

impl Config {
    pub fn validate(&self) -> Result<()> {
        let host = self.host.as_str();
        let domain = host.len() <= 253
            && host.split('.').all(|s| {
                (1..=63).contains(&s.len())
                    && !s.starts_with('-')
                    && !s.ends_with('-')
                    && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            });
        ensure!(self.port > 0 && (domain || host.parse::<IpAddr>().is_ok()), "Invalid proxy address");
        ensure!(
            self.username.is_empty() == self.password.is_empty()
                && [&self.username, &self.password]
                    .iter()
                    .all(|s| s.len() <= 255 && !s.chars().any(char::is_control)),
            "Invalid proxy credentials"
        );
        Ok(())
    }

    pub fn authority_host(&self) -> String {
        if self.host.contains(':') {
            format!("[{}]", self.host)
        } else {
            self.host.clone()
        }
    }

    fn proxy(&self) -> Result<reqwest::Proxy> {
        self.validate()?;
        let mut url = reqwest::Url::parse(&format!("socks5h://{}:{}", self.authority_host(), self.port))?;
        if !self.username.is_empty() {
            // URL setters escape delimiters, but literal percent signs also need escaping.
            url.set_username(&self.username.replace('%', "%25"))
                .map_err(|_| anyhow!("Invalid proxy username"))?;
            url.set_password(Some(&self.password.replace('%', "%25")))
                .map_err(|_| anyhow!("Invalid proxy password"))?;
        }
        reqwest::Proxy::all(url).map_err(|_| anyhow!("Invalid SOCKS5 proxy"))
    }

    fn client(&self, seconds: u64) -> Result<Client> {
        let mut builder = Client::builder()
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(seconds));
        if self.enabled {
            builder = builder.no_proxy().proxy(self.proxy()?);
        }
        builder.build().map_err(|_| anyhow!("Could not create HTTP client"))
    }

    pub fn check_connection(&self) -> Result<()> {
        ensure!(self.enabled, "Enable the proxy first");
        let response = self
            .client(10)?
            .get("https://music.youtube.com/robots.txt")
            .send()
            .map_err(|_| anyhow!("Proxy connection failed"))?;
        ensure!(response.status().is_success(), "Test returned HTTP {}", response.status().as_u16());
        Ok(())
    }

    fn path() -> Result<PathBuf> {
        Ok(PathBuf::from(std::env::var_os("APPDATA").context("Missing APPDATA")?)
            .join("NabyTune")
            .join("proxy.bin"))
    }

    fn read_at(path: &Path) -> Result<Self> {
        let encrypted = match std::fs::read(path) {
            Ok(data) => data,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e.into()),
        };
        let data = crate::secrets::protect(&encrypted, false)?;
        let (version, enabled, host, port, username, password): (u8, bool, String, u16, String, String) = serde_json::from_slice(&data)?;
        ensure!(version == 1, "Unknown proxy format");
        let config = Self {
            enabled,
            host,
            port,
            username,
            password,
        };
        config.validate()?;
        Ok(config)
    }

    pub fn load() -> Result<Self> {
        Self::read_at(&Self::path()?)
    }

    // A keyring prompt must never run while creating a GPUI window. Until a saved
    // route has been opened, even early artwork and update requests must stay offline.
    #[cfg(target_os = "linux")]
    pub fn needs_unlock() -> bool {
        Self::path().and_then(|p| Ok(p.try_exists()?)).unwrap_or(true)
    }

    #[cfg(target_os = "linux")]
    pub fn restore() -> Result<Self> {
        let config = Self::load()?;
        let clients = Clients::new(&config)?;
        *routes().write().unwrap_or_else(|e| e.into_inner()) = clients;
        Ok(config)
    }

    fn write_at(&self, path: &Path) -> Result<()> {
        self.validate()?;
        let bytes = serde_json::to_vec(&(1u8, self.enabled, &self.host, self.port, &self.username, &self.password))?;
        let encrypted = crate::secrets::protect(&bytes, true)?;
        crate::writer::atomic_write(path, &encrypted)?;
        Ok(())
    }

    pub fn apply(&self) -> Result<()> {
        self.validate()?;
        let clients = Clients::new(self)?;
        // Serialize saves separately from readers while the keyring is prompting.
        static SAVING: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _save = SAVING.lock().unwrap_or_else(|e| e.into_inner());
        let active = routes();
        self.write_at(&Self::path()?)?;
        *active.write().unwrap_or_else(|e| e.into_inner()) = clients;
        Ok(())
    }
}

struct Clients {
    http: Client,
    relay: Client,
}

impl Clients {
    fn new(config: &Config) -> Result<Self> {
        Ok(Self {
            http: config.client(20)?,
            relay: config.client(90)?,
        })
    }

    fn blocked() -> Self {
        // No routable service exists at loopback port 0. Keep offline library and settings usable.
        let blocked = Client::builder()
            .no_proxy()
            .proxy(reqwest::Proxy::all("socks5h://127.0.0.1:0").expect("static blocked route"))
            .timeout(Duration::from_secs(2))
            .build()
            .expect("offline client");
        Self {
            http: blocked.clone(),
            relay: blocked,
        }
    }
}

fn routes() -> &'static RwLock<Clients> {
    static ACTIVE: OnceLock<RwLock<Clients>> = OnceLock::new();
    ACTIVE.get_or_init(|| {
        #[cfg(target_os = "linux")]
        {
            if Config::needs_unlock() {
                return RwLock::new(Clients::blocked());
            }
            RwLock::new(Clients::new(&Config::default()).unwrap_or_else(|_| Clients::blocked()))
        }
        #[cfg(not(target_os = "linux"))]
        RwLock::new(
            Config::load()
                .and_then(|config| Clients::new(&config))
                .unwrap_or_else(|_| Clients::blocked()),
        )
    })
}

pub fn http() -> Client {
    routes().read().unwrap_or_else(|e| e.into_inner()).http.clone()
}
pub fn relay() -> Client {
    routes().read().unwrap_or_else(|e| e.into_inner()).relay.clone()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn malformed_endpoints_and_partial_credentials_are_rejected() {
        for host in [
            "",
            "example.org/path",
            "https://server",
            "user@host",
            "host:123",
            "a b",
            "x\r\n",
            "-foo",
            "a..b",
        ] {
            let config = Config {
                host: host.into(),
                ..Config::default()
            };
            assert!(config.validate().is_err());
        }
        let mut config = Config {
            enabled: true,
            host: "::1".into(),
            ..Config::default()
        };
        assert!(config.proxy().is_ok());
        config.port = 0;
        assert!(config.validate().is_err());
        config.port = 1080;
        config.username = "fixture".into();
        assert!(config.validate().is_err());
        config.password = "x".repeat(256);
        assert!(config.validate().is_err());
    }
    #[test]
    fn protected_settings_roundtrip_and_corruption() {
        let dir = std::env::temp_dir().join(format!("naby-network-{}", std::process::id()));
        let file = dir.join("proxy.bin");
        let mut c = Config {
            enabled: true,
            username: "fixture".into(),
            password: "confidential-%40".into(),
            ..Config::default()
        };
        c.write_at(&file).unwrap();
        assert!(!String::from_utf8_lossy(&std::fs::read(&file).unwrap()).contains("confidential"));
        assert!(Config::read_at(&file).unwrap() == c);
        c.enabled = false;
        c.write_at(&file).unwrap();
        assert!(Config::read_at(&file).unwrap() == c);
        std::fs::write(&file, b"invalid").unwrap();
        assert!(Config::read_at(&file).is_err());
        std::fs::remove_file(file).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }
    #[test]
    fn unreadable_config_never_contacts_the_target() {
        let origin = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        origin.set_nonblocking(true).unwrap();
        let blocked = Clients::blocked();
        assert!(blocked
            .http
            .get(format!("http://{}/", origin.local_addr().unwrap()))
            .send()
            .is_err());
        assert_eq!(origin.accept().unwrap_err().kind(), std::io::ErrorKind::WouldBlock);
    }
}

#[cfg(test)]
mod proxy_tests {
    // SOCKS5h integration for both application clients. All data and credentials are synthetic.
    // The loopback server terminates the HTTP exchange, with no external target.
    use super::*;
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::time::Duration;

    fn take(socket: &mut TcpStream, n: usize) -> Vec<u8> {
        let mut b = vec![0; n];
        socket.read_exact(&mut b).unwrap();
        b
    }
    fn short_string(socket: &mut TcpStream) -> Vec<u8> {
        let n = take(socket, 1)[0];
        take(socket, n as usize)
    }
    fn probe(auth: bool, relay: bool) {
        let socket = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = socket.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            socket.set_nonblocking(true).unwrap();
            let deadline = std::time::Instant::now() + Duration::from_secs(8);
            let mut s = loop {
                if let Ok((s, _)) = socket.accept() {
                    break s;
                }
                assert!(std::time::Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(5));
            };
            s.set_nonblocking(false).unwrap();
            s.set_read_timeout(Some(Duration::from_secs(4))).unwrap();
            assert_eq!(take(&mut s, 1), [5]);
            let methods = short_string(&mut s);
            let method = if auth { 2 } else { 0 };
            assert!(methods.contains(&method));
            s.write_all(&[5, method]).unwrap();
            if auth {
                assert_eq!(take(&mut s, 1), [1]);
                assert_eq!(short_string(&mut s), b"test@user");
                assert_eq!(short_string(&mut s), b"t%40:e#st");
                s.write_all(&[1, 0]).unwrap();
            }
            assert_eq!(take(&mut s, 4), [5, 1, 0, 3]);
            assert_eq!(short_string(&mut s), b"audio.invalid");
            assert_eq!(take(&mut s, 2), [0, 80]);
            s.write_all(&[5, 0, 0, 1, 127, 0, 0, 1, 0, 80]).unwrap();
            let mut buf = Vec::new();
            while !buf.ends_with(b"\r\n\r\n") && buf.len() < 4096 {
                buf.extend(take(&mut s, 1));
            }
            assert!(String::from_utf8(buf).unwrap().to_ascii_lowercase().contains("range: bytes=4-7"));
            s.write_all(
                b"HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 4-7/8\r\nContent-Length: 4\r\nConnection: close\r\n\r\nABCD",
            )
            .unwrap();
        });
        let mut cfg = Config {
            enabled: true,
            port: address.port(),
            ..Config::default()
        };
        if auth {
            cfg.username = "test@user".into();
            cfg.password = "t%40:e#st".into();
        }
        let clients = Clients::new(&cfg).unwrap();
        let http = if relay { clients.relay } else { clients.http };
        let r = http.get("http://audio.invalid/file").header("range", "bytes=4-7").send().unwrap();
        assert_eq!(r.status().as_u16(), 206);
        assert_eq!(r.bytes().unwrap().as_ref(), b"ABCD");
        server.join().unwrap();
    }

    #[test]
    fn socks_without_auth() {
        probe(false, false);
        probe(false, true);
    }

    #[test]
    fn socks_with_auth() {
        probe(true, false);
        probe(true, true);
    }
}
