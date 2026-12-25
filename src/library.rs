//! What the listener keeps: songs played lately (for Listen again and the recommendations
//! built from them), and their own playlists. Kept in %APPDATA%\NabyTune\library.json.

use std::collections::HashSet;
use std::path::PathBuf;

use serde_json::{json, Value};

/// How many played songs are remembered.
const HISTORY: usize = 100;

/// A song as kept on disk: enough to show it and play it again.
#[derive(Clone, Debug, PartialEq)]
pub struct Saved {
    pub video_id: String,
    pub title: String,
    pub artist: String,
    pub detail: String,
    pub duration: String,
    pub thumbnail: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Playlist {
    pub name: String,
    pub tracks: Vec<Saved>,
}
#[derive(Clone, Default)]
pub struct Library {
    pub(crate) scope: String,
    pub recovery_needed: bool,
    pub save_failed: bool,
    /// Most recent first, each song once.
    pub history: Vec<Saved>,
    pub playlists: Vec<Playlist>,
    /// Songs given a heart, newest first (also sent to YouTube Music when signed in).
    pub liked: Vec<Saved>,
    /// Songs turned down: skipped, and left out of autoplay and recommendations.
    pub disliked: Vec<String>,
    /// The songs liked on the YouTube Music account when its likes were last read (or sent
    /// since): a song that drops off it was unliked there, and is unliked here too.
    pub account_likes: Vec<String>,
    /// Ratings not yet taken by YouTube Music (offline, or turned away): (song, "like",
    /// "unlike" or "dislike"), oldest first. They're sent again on the next sync.
    pub pending_ratings: Vec<(String, String)>,
    // In-memory only. A successful write beats an older, still loading page.
    sent_during_read: Option<HashSet<String>>,
}

/// What played when NabyTune closed, to pick up from next time.
#[derive(Clone, Debug, PartialEq)]
pub struct Session {
    pub queue: Vec<Saved>,
    pub index: usize,
    pub position_ms: u64,
    pub shuffle: bool,
    /// "off", "all" or "one".
    pub repeat: String,
}

fn session_path(scope: &str) -> Option<PathBuf> {
    Some(path(scope)?.with_file_name("session.json"))
}

pub(crate) use nabytune::writer::atomic_write;

fn write_json(path: &std::path::Path, v: &Value) -> std::io::Result<()> {
    atomic_write(path, &serde_json::to_vec(v)?)
}

impl Session {
    fn parse(text: &str) -> Option<Self> {
        Self::from_json(&serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()?)
    }
    pub fn load(scope: &str) -> Option<Self> {
        let path = session_path(scope)?;
        [path.clone(), path.with_extension("json.bak")]
            .into_iter()
            .find_map(|p| std::fs::read_to_string(p).ok().and_then(|s| Self::parse(&s)))
    }
    pub fn save(self, scope: String) {
        nabytune::writer::disk().push(nabytune::writer::SESSION, move || {
            let path = session_path(&scope).ok_or(std::io::ErrorKind::NotFound)?;
            match std::fs::read_to_string(&path) {
                Ok(text) if Self::parse(&text).is_some() => {
                    atomic_write(&path.with_extension("json.bak"), text.as_bytes())?;
                }
                Ok(_) => {} // Keep the known-good backup intact.
                Err(e) if matches!(e.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::InvalidData) => {}
                Err(e) => return Err(e),
            }
            write_json(&path, &self.to_json())
        });
    }

    fn to_json(&self) -> Value {
        json!({
            "queue": self.queue.iter().map(Saved::to_json).collect::<Vec<_>>(),
            "index": self.index,
            "activeId": self.queue.get(self.index).map(|s| &s.video_id),
            "positionMs": self.position_ms,
            "shuffle": self.shuffle,
            "repeat": self.repeat,
        })
    }

    fn from_json(v: &Value) -> Option<Self> {
        let selected = usize::try_from(v["index"].as_u64()?).ok()?;
        let (queue, index) = nabytune::transport::restore_index(v["queue"].as_array()?.iter().map(Saved::from_json), selected)?;
        if let Some(id) = v["activeId"].as_str() {
            if queue[index].video_id != id {
                return None;
            }
        }
        Some(Self {
            queue,
            index,
            position_ms: v["positionMs"].as_u64().unwrap_or(0),
            shuffle: v["shuffle"].as_bool().unwrap_or(false),
            repeat: v["repeat"].as_str().unwrap_or("off").to_string(),
        })
    }
}

fn path(scope: &str) -> Option<PathBuf> {
    let root = PathBuf::from(std::env::var_os("APPDATA")?).join("NabyTune");
    let dir = if scope.is_empty() { root } else { root.join("profiles").join(scope) };
    Some(dir.join("library.json"))
}

impl Saved {
    fn to_json(&self) -> Value {
        json!({
            "videoId": self.video_id,
            "title": self.title,
            "artist": self.artist,
            "detail": self.detail,
            "duration": self.duration,
            "thumbnail": self.thumbnail,
        })
    }

    fn from_json(v: &Value) -> Option<Self> {
        let text = |k: &str| v[k].as_str().unwrap_or("").to_string();
        let video_id = v["videoId"].as_str().filter(|s| !s.is_empty())?.to_string();
        Some(Self {
            video_id,
            title: text("title"),
            artist: text("artist"),
            detail: text("detail"),
            duration: text("duration"),
            thumbnail: v["thumbnail"].as_str().map(str::to_string),
        })
    }
}

impl Library {
    fn decode(text: &str) -> Option<Self> {
        let v: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()?;
        if v.get("version").is_some_and(|x| x.as_u64() != Some(1)) { return None; }
        // Accept legacy libraries but never silently discard malformed records.
        let keys = ["history", "playlists", "liked", "disliked", "accountLikes", "pendingRatings"];
        if !keys.iter().any(|k| v.get(k).is_some()) { return None; }
        let lib = Self::from_json(&v);
        let lengths = [lib.history.len(), lib.playlists.len(), lib.liked.len(), lib.disliked.len(),
            lib.account_likes.len(), lib.pending_ratings.len()];
        for (k, size) in keys.iter().zip(lengths) {
            if let Some(records) = v.get(k) {
                if records.as_array()?.len() != size { return None; }
            }
        }
        for (i, p) in lib.playlists.iter().enumerate() {
            v["playlists"][i]["name"].as_str()?;
            if v["playlists"][i]["tracks"].as_array()?.len() != p.tracks.len() { return None; }
        }
        Some(lib)
    }

    fn read_at(p: &std::path::Path) -> Self {
        let backup = p.with_extension("json.bak");
        match std::fs::read_to_string(p) {
            Ok(text) => if let Some(lib) = Self::decode(&text) { return lib; },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && matches!(backup.try_exists(), Ok(false)) => return Self::default(),
            Err(_) => {}
        }
        let mut lib = std::fs::read_to_string(backup).ok().and_then(|t| Self::decode(&t)).unwrap_or_default();
        lib.recovery_needed = true;
        lib
    }

    pub fn load(scope: &str) -> Self {
        let mut lib = path(scope).map(|p| Self::read_at(&p)).unwrap_or_else(|| Self { recovery_needed: true, ..Self::default() });
        lib.scope = scope.to_owned();
        lib
    }

    fn restore_at(&mut self, p: &std::path::Path) -> std::io::Result<()> {
        let backup = std::fs::read_to_string(p.with_extension("json.bak"))?;
        let mut restored = Self::decode(&backup).ok_or(std::io::ErrorKind::InvalidData)?;
        // A backup may predate sign-out. Keep local hearts but never replay writes
        // or infer removals using the previous account's snapshot.
        restored.forget_account();
        // Keep the damaged original for manual recovery. Never overwrite an earlier rescue.
        if p.try_exists()? {
            let data = std::fs::read(p)?;
            if std::str::from_utf8(&data).ok().and_then(Self::decode).is_some() {
                return Err(std::io::ErrorKind::AlreadyExists.into());
            }
            let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
            atomic_write(&p.with_extension(format!("{stamp}.original")), &data)?;
        }
        write_json(p, &restored.to_json())?;
        restored.scope.clone_from(&self.scope);
        *self = restored;
        Ok(())
    }

    pub fn restore(&mut self) -> std::io::Result<()> {
        nabytune::writer::disk().flush();
        let _ = nabytune::writer::disk().result(nabytune::writer::LIBRARY);
        self.restore_at(&path(&self.scope).ok_or(std::io::ErrorKind::NotFound)?)
    }

    pub fn export(&self, dest: &std::path::Path) -> std::io::Result<()> {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(dest)?;
        f.write_all(&serde_json::to_vec_pretty(&self.to_json())?)?;
        f.sync_all()
    }

    fn from_json(v: &Value) -> Self {
        let songs = |v: &Value| v.as_array().map(|a| a.iter().filter_map(Saved::from_json).collect()).unwrap_or_default();
        let ids = |v: &Value| v.as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default();
        Self {
            scope: String::new(),
            recovery_needed: false,
            save_failed: false,
            sent_during_read: None,
            history: songs(&v["history"]),
            playlists: v["playlists"]
                .as_array()
                .map(|a| a.iter().map(|p| Playlist { name: p["name"].as_str().unwrap_or("Playlist").to_string(), tracks: songs(&p["tracks"]) }).collect())
                .unwrap_or_default(),
            liked: songs(&v["liked"]),
            disliked: ids(&v["disliked"]),
            account_likes: ids(&v["accountLikes"]),
            pending_ratings: v["pendingRatings"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|p| Some((p["videoId"].as_str()?.to_string(), p["rating"].as_str()?.to_string())))
                        .collect()
                })
                .unwrap_or_default(),
        }
    }

    fn persist(&self, p: &std::path::Path) -> std::io::Result<()> {
        if self.recovery_needed { return Err(std::io::ErrorKind::InvalidData.into()); }
        let backup = p.with_extension("json.bak");
        if p.try_exists()? {
            let previous = std::fs::read_to_string(p)?;
            Self::decode(&previous).ok_or(std::io::ErrorKind::InvalidData)?;
            atomic_write(&backup, previous.as_bytes())?;
        } else if backup.try_exists()? {
            return Err(std::io::ErrorKind::NotFound.into());
        } else {
            write_json(&backup, &self.to_json())?;
        }
        write_json(p, &self.to_json())
    }

    pub fn save(&mut self) {
        if self.recovery_needed { return; }
        let snapshot = self.clone();
        nabytune::writer::disk().push(nabytune::writer::LIBRARY, move || {
            let p = path(&snapshot.scope).ok_or(std::io::ErrorKind::NotFound)?;
            snapshot.persist(&p)
        });
    }
    pub fn poll_save(&mut self) -> bool {
        let Some(result) = nabytune::writer::disk().result(nabytune::writer::LIBRARY) else { return false };
        let before = self.save_failed;
        self.save_failed = result.is_err();
        if let Err(kind) = result {
            if kind == std::io::ErrorKind::InvalidData {
                self.recovery_needed = true;
            }
            crate::audio::log(format!("Library save failed: {kind:?}"));
        }
        self.save_failed != before || self.recovery_needed
    }

    fn to_json(&self) -> Value {
        json!({
            "version": 1,
            "history": self.history.iter().map(Saved::to_json).collect::<Vec<_>>(),
            "playlists": self.playlists.iter().map(|p| json!({
                "name": p.name,
                "tracks": p.tracks.iter().map(Saved::to_json).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
            "liked": self.liked.iter().map(Saved::to_json).collect::<Vec<_>>(),
            "disliked": self.disliked,
            "accountLikes": self.account_likes,
            "pendingRatings": self.pending_ratings.iter().map(|(id, r)| json!({ "videoId": id, "rating": r })).collect::<Vec<_>>(),
        })
    }

    pub fn is_liked(&self, video_id: &str) -> bool {
        self.liked.iter().any(|s| s.video_id == video_id)
    }

    pub fn is_disliked(&self, video_id: &str) -> bool {
        self.disliked.iter().any(|id| id == video_id)
    }

    /// Hearts a song (or takes the heart back). Whether it's liked now. Liking undoes a dislike.
    pub fn set_liked(&mut self, song: Saved, liked: bool) {
        self.liked.retain(|s| s.video_id != song.video_id);
        if liked {
            self.disliked.retain(|id| *id != song.video_id);
            self.liked.insert(0, song);
        }
    }

    /// Turns a song down (or takes that back). Disliking takes away a heart.
    pub fn set_disliked(&mut self, video_id: &str, disliked: bool) {
        self.disliked.retain(|id| id != video_id);
        if disliked {
            self.liked.retain(|s| s.video_id != video_id);
            self.disliked.push(video_id.to_string());
        }
    }

    /// A rating to send to YouTube Music; it replaces one for the same song still waiting.
    pub fn queue_rating(&mut self, video_id: &str, rating: &str) {
        self.pending_ratings.retain(|(id, _)| id != video_id);
        self.pending_ratings.push((video_id.to_string(), rating.to_string()));
    }

    pub fn begin_likes_read(&mut self) {
        self.sent_during_read = Some(HashSet::new());
    }

    pub fn cancel_likes_read(&mut self) {
        self.sent_during_read = None;
    }

    /// YouTube Music took `rating` for the song: it's no longer waiting (unless a newer one
    /// came meanwhile), and the account's likes are as it says now.
    pub fn rating_sent(&mut self, video_id: &str, rating: &str) {
        if let Some(changed) = &mut self.sent_during_read {
            changed.insert(video_id.to_owned());
        }
        self.pending_ratings.retain(|(id, r)| !(id == video_id && r == rating));
        self.account_likes.retain(|id| id != video_id);
        if rating == "like" {
            self.account_likes.push(video_id.to_string());
        }
    }

    /// The account's likes as just read from YouTube Music (`complete`: every page of them
    /// came), merged with the hearts here: likes made there show here; a song unliked there
    /// since the last read is unliked here, unless a newer rating from here waits to go. Songs
    /// liked here that the account doesn't have are left for `unsynced_likes` (sent on Sync).
    /// How many hearts were added and taken away.
    pub fn merge_account_likes(&mut self, fresh: Vec<Saved>, complete: bool) -> (usize, usize) {
        let changed = self.sent_during_read.take().unwrap_or_default();
        let pending: HashSet<_> = self.pending_ratings.iter().map(|(id, _)| id.as_str()).collect();
        let mut existing: HashSet<_> = self.liked.iter().map(|s| s.video_id.clone()).collect();
        let disliked: HashSet<_> = self.disliked.iter().map(String::as_str).collect();
        let mut fresh_ids = HashSet::new();
        let mut additions = Vec::new();
        for song in fresh {
            let id = song.video_id.as_str();
            if changed.contains(id) { continue; }
            fresh_ids.insert(song.video_id.clone());
            if !pending.contains(id) && !disliked.contains(id) && existing.insert(id.to_owned()) {
                additions.push(song);
            }
        }
        let added = additions.len();
        let before = self.liked.len();
        if complete {
            let previous: HashSet<_> = self.account_likes.iter().map(String::as_str).collect();
            self.liked.retain(|song| {
                let id = song.video_id.as_str();
                !previous.contains(id) || changed.contains(id) || pending.contains(id) || fresh_ids.contains(id)
            });
        }
        let removed = before - self.liked.len();
        self.liked.splice(0..0, additions);
        // Retain the confirmed value of any concurrent write, even if that ID
        // wasn't on the pages. A partial response only adds to our snapshot.
        fresh_ids.extend(self.account_likes.drain(..).filter(|id| !complete || changed.contains(id)));
        self.account_likes = fresh_ids.into_iter().collect();
        (added, removed)
    }

    /// Keep pending ratings in the confirmed profile's own file during a switch.
    /// Explicit sign-out and unscoped legacy sessions must still discard them.
    pub(crate) fn leave_profile(&mut self, signing_out: bool) {
        if signing_out || self.scope.is_empty() {
            self.forget_account();
        } else {
            self.cancel_likes_read();
        }
    }

    /// Signed out: what was known of that account is forgotten, so another account starts
    /// afresh (and takes no hearts away).
    pub fn forget_account(&mut self) {
        self.cancel_likes_read();
        self.account_likes.clear();
        self.pending_ratings.clear();
    }

    /// Songs hearted here that the account doesn't have and that aren't on their way: this
    /// PC's own files left out, as YouTube Music can't know them.
    pub fn unsynced_likes(&self) -> Vec<String> {
        self.liked
            .iter()
            .map(|s| &s.video_id)
            .filter(|id| !crate::local::is_local(id))
            .filter(|id| !self.account_likes.contains(id) && !self.pending_ratings.iter().any(|(p, _)| p == *id))
            .cloned()
            .collect()
    }

    /// A song started playing: first in the history, once.
    pub fn played(&mut self, song: Saved) {
        self.history.retain(|s| s.video_id != song.video_id);
        self.history.insert(0, song);
        self.history.truncate(HISTORY);
    }

    /// Two anonymous Blends often share the same title. Keep the older playlist,
    /// including any edits made since the first session.
    pub fn available_playlist_name(&self, base: &str) -> String {
        let taken = |name: &str| self.playlists.iter().any(|p| p.name == name);
        if !taken(base) { return base.to_owned(); }
        (2..).map(|n| format!("{base} ({n})")).find(|name| !taken(name)).unwrap()
    }

    /// A new playlist named "Playlist N" (the first N not taken); its index.
    pub fn new_playlist(&mut self) -> usize {
        let name = (1..).map(|n| format!("{} {n}", nabytune::i18n::t("Playlist"))).find(|name| !self.playlists.iter().any(|p| &p.name == name)).unwrap();
        self.playlists.push(Playlist { name, tracks: Vec::new() });
        self.playlists.len() - 1
    }

    /// Adds a song to playlist `i`, unless it's there already. Whether it was added.
    pub fn add(&mut self, i: usize, song: Saved) -> bool {
        match self.playlists.get_mut(i) {
            Some(p) if !p.tracks.iter().any(|s| s.video_id == song.video_id) => {
                p.tracks.push(song);
                true
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(id: &str) -> Saved {
        Saved { video_id: id.into(), title: id.into(), artist: "A".into(), detail: "A".into(), duration: "3:00".into(), thumbnail: None }
    }

    #[test]
    fn pending_unlike_survives_a_confirmed_profile_switch() {
        let root = std::env::temp_dir().join(format!("naby-switch-{}", std::process::id()));
        let a = root.join("a/library.json");
        let b = root.join("b/library.json");
        let id = "abc12345678";
        let mut lib = Library { scope: "a".into(), ..Library::default() };
        lib.merge_account_likes(vec![song(id)], true);
        lib.set_liked(song(id), false);
        lib.queue_rating(id, "unlike");
        lib.begin_likes_read();
        lib.leave_profile(false);
        assert!(lib.sent_during_read.is_none());
        lib.persist(&a).unwrap();
        assert!(Library::read_at(&b).pending_ratings.is_empty());
        let mut restored = Library::read_at(&a);
        std::fs::remove_dir_all(root).unwrap();
        assert_eq!(restored.pending_ratings, vec![(id.into(), "unlike".into())]);
        assert_eq!(restored.account_likes, vec![id.to_string()]);
        restored.merge_account_likes(vec![song(id)], true);
        assert!(!restored.is_liked(id));
    }

    #[test]
    fn sign_out_and_legacy_switch_still_clear_account_state() {
        for (scope, signing_out) in [("a", true), ("", false), ("", true)] {
            let mut lib = Library { scope: scope.into(), ..Library::default() };
            lib.merge_account_likes(vec![song("a")], true);
            lib.queue_rating("a", "dislike");
            lib.leave_profile(signing_out);
            assert!(lib.pending_ratings.is_empty() && lib.account_likes.is_empty());
        }
    }

    #[test]
    fn account_files_are_separate() {
        let root = std::env::temp_dir().join(format!("naby-scopes-{}", std::process::id()));
        let a = root.join("a/library.json");
        let b = root.join("b/library.json");
        let mut lib = Library::default();
        lib.played(song("private"));
        lib.set_liked(song("private"), true);
        lib.queue_rating("private", "like");
        lib.persist(&a).unwrap();
        let other = Library::read_at(&b);
        assert!(other.history.is_empty() && other.liked.is_empty() && other.pending_ratings.is_empty());
        assert!(Library::read_at(&a).is_liked("private"));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn keeps_history_recent_and_unique() {
        let mut lib = Library::default();
        lib.played(song("a"));
        lib.played(song("b"));
        lib.played(song("a"));
        let ids: Vec<&str> = lib.history.iter().map(|s| s.video_id.as_str()).collect();
        assert_eq!(ids, ["a", "b"]);
    }

    #[test]
    fn a_large_playlist_survives_migration_in_order() {
        let mut lib = Library::default();
        let p = lib.new_playlist();
        lib.playlists[p].tracks = (0..10_000).map(|n| song(&format!("{n:011}"))).collect();
        let mut legacy = lib.to_json();
        legacy.as_object_mut().unwrap().remove("version");
        let upgraded = Library::decode(&legacy.to_string()).unwrap();
        assert_eq!(upgraded.playlists[p].tracks.len(), 10_000);
        assert!(upgraded.playlists[p].tracks.iter().enumerate().all(|(n,t)| t.video_id == format!("{n:011}")));
        assert_eq!(upgraded.to_json()["version"], 1);
    }

    #[test]
    fn names_and_fills_playlists() {
        let mut lib = Library::default();
        let first = lib.new_playlist();
        let second = lib.new_playlist();
        assert_eq!(lib.available_playlist_name("Playlist 1"), "Playlist 1 (2)");
        assert_eq!(lib.playlists[first].name, "Playlist 1");
        assert_eq!(lib.playlists[second].name, "Playlist 2");
        assert!(lib.add(first, song("a")));
        assert!(!lib.add(first, song("a")));
        assert_eq!(lib.playlists[first].tracks.len(), 1);
    }

    #[test]
    fn session_recovery_keeps_the_original_selection() {
        let mut value = json!({"queue":[{},{"videoId":"B"},{"videoId":"C"}],"index":1,"positionMs":51000});
        let loaded = Session::from_json(&value).unwrap();
        assert_eq!(loaded.queue[loaded.index].video_id, "B");
        assert_eq!(loaded.position_ms, 51000);
        value["index"] = json!(0);
        assert!(Session::from_json(&value).is_none());
        value["index"] = json!(2);
        value["activeId"] = json!("B");
        assert!(Session::from_json(&value).is_none());
        let original = Session {
            queue: (0..1000).map(|n| song(&format!("song-{n}"))).collect(),
            index: 500,
            position_ms: 21000,
            shuffle: true,
            repeat: "off".into(),
        };
        assert_eq!(Session::from_json(&original.to_json()), Some(original));
    }

    #[test]
    fn round_trips_through_json() {
        let s = song("x");
        assert_eq!(Saved::from_json(&s.to_json()), Some(s));
        let session = Session { queue: vec![song("a"), song("b")], index: 1, position_ms: 61_500, shuffle: true, repeat: "all".into() };
        assert_eq!(Session::from_json(&session.to_json()), Some(session));
        // An index past the queue is no session.
        assert_eq!(Session::from_json(&json!({ "queue": [], "index": 0 })), None);
        // The library, with what's waiting for YouTube Music.
        let mut lib = Library::default();
        lib.set_liked(song("a"), true);
        lib.set_disliked("b", true);
        lib.account_likes = vec!["a".into()];
        lib.queue_rating("c", "like");
        lib.queue_rating("b", "dislike");
        let back = Library::from_json(&lib.to_json());
        assert_eq!(back.liked, lib.liked);
        assert_eq!(back.disliked, lib.disliked);
        assert_eq!(back.account_likes, lib.account_likes);
        assert_eq!(back.pending_ratings, lib.pending_ratings);
        // A library from before these were kept reads as none waiting.
        assert!(Library::from_json(&json!({ "liked": [] })).pending_ratings.is_empty());
    }

    #[test]
    fn account_likes_merge_both_ways() {
        let mut lib = Library::default();
        // Liked here, and on the account: both kept, and the account's one shows here.
        lib.set_liked(song("here"), true);
        let (added, removed) = lib.merge_account_likes(vec![song("there"), song("both")], true);
        assert_eq!((added, removed), (2, 0));
        assert!(lib.is_liked("there") && lib.is_liked("both") && lib.is_liked("here"));
        assert_eq!(lib.unsynced_likes(), vec!["here".to_string()]);
        // "there" unliked on YouTube Music: it goes here too; "both" stays.
        let (_, removed) = lib.merge_account_likes(vec![song("both")], true);
        assert_eq!(removed, 1);
        assert!(!lib.is_liked("there") && lib.is_liked("both"));
        // A partial read never takes anything away.
        let (_, removed) = lib.merge_account_likes(vec![], false);
        assert_eq!(removed, 0);
        assert!(lib.is_liked("both"));
        // A like waiting to go isn't undone by a read that doesn't have it yet.
        lib.set_liked(song("new"), true);
        lib.queue_rating("new", "like");
        lib.account_likes.push("new".into());
        lib.merge_account_likes(vec![song("both")], true);
        assert!(lib.is_liked("new"));
        assert_eq!(lib.unsynced_likes(), vec!["here".to_string()]);
        // Sent: no longer waiting, and on the account.
        lib.rating_sent("new", "like");
        assert!(lib.pending_ratings.is_empty() && lib.account_likes.contains(&"new".to_string()));
        // A newer rating isn't cleared by an older one's answer.
        lib.queue_rating("both", "like");
        lib.queue_rating("both", "unlike");
        lib.rating_sent("both", "like");
        assert_eq!(lib.pending_ratings, vec![("both".to_string(), "unlike".to_string())]);
    }

    #[test]
    fn confirmed_ratings_beat_stale_pages_without_losing_other_changes() {
        for complete in [false, true] {
            let mut lib = Library::default();
            lib.merge_account_likes(vec![song("before"), song("removed-elsewhere")], true);
            lib.begin_likes_read();
            lib.set_liked(song("before"), false);
            lib.queue_rating("before", "unlike");
            lib.rating_sent("before", "unlike");
            lib.set_liked(song("after"), true);
            lib.queue_rating("after", "like");
            lib.rating_sent("after", "like");
            lib.merge_account_likes(vec![song("before"), song("remote")], complete);
            assert!(lib.is_liked("after") && lib.is_liked("remote"));
            assert!(!lib.is_liked("before"));
            assert!(lib.account_likes.contains(&"after".to_owned()));
            assert!(!lib.account_likes.contains(&"before".to_owned()));
            assert_eq!(lib.is_liked("removed-elsewhere"), !complete);
            lib.begin_likes_read();
            lib.merge_account_likes(vec![song("before")], true);
            assert!(lib.is_liked("before") && !lib.is_liked("after"));
        }
    }

    #[test]
    fn likes_and_dislikes_exclude_each_other() {
        let mut lib = Library::default();
        lib.set_liked(song("a"), true);
        assert!(lib.is_liked("a"));
        lib.set_disliked("a", true);
        assert!(!lib.is_liked("a") && lib.is_disliked("a"));
        lib.set_liked(song("a"), true);
        assert!(lib.is_liked("a") && !lib.is_disliked("a"));
        lib.set_liked(song("a"), false);
        assert!(!lib.is_liked("a"));
    }
}

#[cfg(test)]
mod recovery_tests {
    use super::*;
    #[test]
    fn damaged_library_never_overwrites_the_previous_copy() {
        let p = std::env::temp_dir().join(format!("nabytune-recovery-{}-{}.json", std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir(&p).unwrap();
        let p = p.join("library.json");
        let mut lib = Library::read_at(&p);
        assert!(!lib.recovery_needed);
        lib.new_playlist();
        lib.account_likes.push("old-account".into());
        lib.queue_rating("aaaaaaaaaaa", "like");
        lib.persist(&p).unwrap();
        std::fs::write(&p, "{bad").unwrap();
        let mut lib = Library::read_at(&p);
        assert!(lib.recovery_needed);
        assert!(lib.persist(&p).is_err());
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "{bad");
        lib.restore_at(&p).unwrap();
        let restored = Library::read_at(&p);
        assert_eq!(restored.playlists.len(), 1);
        assert!(restored.account_likes.is_empty() && restored.pending_ratings.is_empty());
        assert!(!lib.recovery_needed);
        assert!(lib.export(&p).is_err());
        for f in std::fs::read_dir(p.parent().unwrap()).unwrap().flatten() {
            if f.file_name().to_string_lossy().starts_with(p.file_stem().unwrap().to_str().unwrap()) {
                std::fs::remove_file(f.path()).unwrap();
            }
        }
        std::fs::remove_dir(p.parent().unwrap()).unwrap();
    }

    #[test]
    fn accepts_legacy_but_never_drops_bad_rows() {
        assert!(Library::decode(r#"{"liked":[]}"#).is_some());
        for bad in ["null", "{}", r#"{"version":2,"liked":[]}"#, r#"{"playlists":[{}]}"#, r#"{"liked":[{}]}"#] {
            assert!(Library::decode(bad).is_none());
        }
    }
}
