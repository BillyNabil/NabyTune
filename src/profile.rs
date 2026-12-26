//! Only the encrypted account file and the helper pipe contain the full session.
use std::sync::{Arc, Mutex};

#[derive(Clone)]
pub struct Profile {
    pub cookie: String,
    pub index: String,
    pub page: String,
    pub key: String,
    handle: String,
    // Shared by all request snapshots for this session only.
    verified: Arc<Mutex<bool>>,
}

impl Profile {
    pub fn verify(&self, lookup: impl FnOnce() -> anyhow::Result<String>) -> anyhow::Result<()> {
        let mut verified = self.verified.lock().unwrap();
        if !*verified {
            anyhow::ensure!(lookup()? == self.handle, "YouTube channel changed");
            *verified = true;
        }
        Ok(())
    }

    pub fn parse(raw: &str) -> Option<Self> {
        if raw.is_empty() || raw.contains(['\r', '\n']) { return None; }
        if !raw.starts_with('{') {
            return Some(Self { cookie: raw.into(), index: "0".into(), page: String::new(), key: String::new(), handle: String::new(), verified: Arc::new(Mutex::new(true)) });
        }
        let v: serde_json::Value = serde_json::from_str(raw).ok()?;
        let handle = v["handle"].as_str()?;
        if !handle.starts_with('@') || handle.len() < 2 || handle.chars().any(char::is_whitespace) { return None; }
        let index = v["index"].as_str()?;
        let page = v["page"].as_str()?;
        let id = v["id"].as_str()?;
        let cookie = v["cookie"].as_str()?;
        let valid = |s: &str| s.len() <= 128 && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'));
        if index.is_empty() || index.len() > 5 || !index.bytes().all(|b| b.is_ascii_digit())
            || id.is_empty() || !valid(id) || !valid(page) || cookie.is_empty() || cookie.contains(['\r', '\n']) {
            return None;
        }
        let key = sha1_smol::Sha1::from(format!("{}:{id}{page}", id.len())).digest().to_string();
        Some(Self { cookie: cookie.into(), index: index.into(), page: page.into(), key, handle: handle.into(), verified: Arc::new(Mutex::new(false)) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn profile_scope() {
        let parse = |i: &str, p: &str| Profile::parse(&serde_json::json!({"index":i,"handle":"@music","id":"123","page":p,"cookie":"test=value"}).to_string());
        let a = parse("0", "").unwrap();
        assert!(a.verify(|| Ok("@wrong".into())).is_err());
        assert!(a.clone().verify(|| Ok("@music".into())).is_ok());
        assert!(a.verify(|| panic!("same session already verified")).is_ok());
        assert!(parse("1", "456").unwrap().verify(|| Ok("@wrong".into())).is_err());
        assert_eq!(a.key, parse("2", "").unwrap().key);
        assert_ne!(a.key, parse("0", "987").unwrap().key);
        assert!(parse("1\n", "").is_none());
        assert!(parse("0", "../").is_none());
        assert_eq!(Profile::parse("test=value").unwrap().index, "0");
    }
}
