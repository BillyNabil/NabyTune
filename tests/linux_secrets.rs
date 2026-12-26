#![cfg(target_os = "linux")]

use nabytune::network::Config;
use std::{fs, process::Command};

// Run against the real Secret Service client with a deliberately unavailable
// session bus. Never access the developer's keyring or network settings.
#[test]
fn missing_bus_never_downgrades_saved_credentials() {
    const CHILD: &str = "NABYTUNE_KEYRING_TEST_DIR";
    if let Some(dir) = std::env::var_os(CHILD) {
        let path = std::path::PathBuf::from(dir).join("NabyTune/proxy.bin");
        assert!(Config::needs_unlock());
        assert!(Config::restore().is_err());
        let proxy = Config {
            enabled: true,
            username: "fixture".into(),
            password: "synthetic test value".into(),
            ..Config::default()
        };
        assert!(proxy.apply().is_err());
        assert_eq!(fs::read(&path).unwrap(), b"previous settings");
        assert!(nabytune::secrets::protect(b"test session", true).is_err());

        let origin = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        origin.set_nonblocking(true).unwrap();
        let address = format!("http://{}/", origin.local_addr().unwrap());
        for client in [nabytune::network::http(), nabytune::network::relay()] {
            assert!(client.get(&address).send().is_err());
        }
        assert_eq!(origin.accept().unwrap_err().kind(), std::io::ErrorKind::WouldBlock);
        return;
    }

    let dir = std::env::temp_dir().join(format!("nabytune-bus-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    fs::create_dir(dir.join("NabyTune")).unwrap();
    fs::write(dir.join("NabyTune/proxy.bin"), b"previous settings").unwrap();
    let exit = Command::new(std::env::current_exe().unwrap())
        .env(CHILD, &dir)
        .env("APPDATA", &dir)
        .env("DBUS_SESSION_BUS_ADDRESS", format!("unix:path={}/missing.sock", dir.display()))
        .args(["--exact", "missing_bus_never_downgrades_saved_credentials"])
        .status()
        .unwrap();
    fs::remove_file(dir.join("NabyTune/proxy.bin")).unwrap();
    fs::remove_dir(dir.join("NabyTune")).unwrap();
    fs::remove_dir(dir).unwrap();
    assert!(exit.success());
}
