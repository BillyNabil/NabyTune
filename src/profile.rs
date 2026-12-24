//! Only the encrypted account file and the helper pipe contain the full session.
#[derive(Clone)]
pub struct Profile {
    pub cookie: String,
    pub index: String,
    pub page: String,
    pub key: String,
}

impl Profile {
    pub fn parse(raw: &str) -> Option<Self> {
        if !raw.starts_with('{') {
            return Some(Self { cookie: raw.into(), index: "0".into(), page: String::new(), key: String::new() });
        }
        let v: serde_json::Value = serde_json::from_str(raw).ok()?;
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
        Some(Self { cookie: cookie.into(), index: index.into(), page: page.into(), key })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn profile_scope() {
        let parse = |i: &str, p: &str| Profile::parse(&serde_json::json!({"index":i,"id":"123","page":p,"cookie":"test=value"}).to_string());
        let a = parse("0", "").unwrap();
        assert_eq!(a.key, parse("2", "").unwrap().key);
        assert_ne!(a.key, parse("0", "987").unwrap().key);
        assert!(parse("1\n", "").is_none());
        assert!(parse("0", "../").is_none());
        assert_eq!(Profile::parse("test=value").unwrap().index, "0");
    }
}
