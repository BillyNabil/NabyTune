//! What plays: starting a song, loading it, the queue, the transport's actions,
//! volume and seeking, media keys, crossfades and what comes next.

use super::*;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Default)]
pub(crate) struct Playback {
    load: Option<Arc<AtomicBool>>,
    ahead: Option<Arc<AtomicBool>>,
    progress: Option<Arc<loading::Progress>>,
    upcoming: Option<Arc<loading::Progress>>,
    pub(crate) order: transport::Order,
    started: bool,
    terminal: bool,
    media_playing: bool,
    media_told: Option<Instant>,
    restoring: bool,
    retry_from: Option<Duration>,
    failure: Option<(loading::NetworkFault, u8)>,
    autoplay_revision: u64,
    covers: HashSet<String>,
}

fn cancel(request: &mut Option<Arc<AtomicBool>>) {
    if let Some(token) = request.take() {
        token.store(true, Ordering::Release);
    }
}

fn current_request(active: &Option<Arc<AtomicBool>>, request: &Arc<AtomicBool>) -> bool {
    active.as_ref().is_some_and(|active| Arc::ptr_eq(active, request) && !request.load(Ordering::Acquire))
}

impl Playback {
    fn begin(&mut self, resume_at: &mut Option<Duration>) {
        // A restored offset belongs only to its first load. Keep it visible
        // to session saving while that load is outstanding.
        if self.restoring {
            *resume_at = None;
        }
        self.restoring = resume_at.is_some();
        self.retry_from = *resume_at;
        self.failure = None;
        self.progress = None;
        self.upcoming = None;
        self.started = false;
        self.terminal = false;
        cancel(&mut self.load);
        cancel(&mut self.ahead);
    }

    pub(crate) fn invalidate_autoplay(&mut self) {
        self.autoplay_revision = self.autoplay_revision.wrapping_add(1);
    }

    fn finish_once(&mut self) -> bool {
        !std::mem::replace(&mut self.terminal, true)
    }
}

impl NabyTune {
    pub(crate) fn close_profile_queue(&mut self) {
        self.save_session();
        self.listen_flush();
        self.queue_edited();
        self.resume_at = None;
        self.playback.begin(&mut self.resume_at);
        self.generation += 1;
        self.audio.reset(self.generation);
        self.queue.clear();
        self.queue_undo = None;
        self.radio = None;
        self.shuffle_next = None;
        self.playback.order = transport::Order::default();
        self.prefetching = None;
        self.prefetched = None;
        self.index = None;
        self.loading = false;
        self.playing = false;
        self.playback_error = None;
        self.cover = None;
        self.cover_large = None;
        self.ambient = None;
        self.stage_art = None;
        self.lyrics = Lyrics::Idle;
        self.lyric_options.clear();
        self.lyric_tools.reset();
        self.report_media(Duration::ZERO);
    }

    pub(crate) fn tracks_of(&self, source: Source) -> Vec<Track> {
        match (source, &self.feed) {
            (Source::Seeds, _) => self.home.tracks.clone(),
            (Source::Results, _) => self.results.clone(),
            (Source::Shelf(n), Feed::Ready(shelves)) => shelves.get(n).map(|s| s.songs.clone()).unwrap_or_default(),
            (Source::Recommended, _) => self.recommended.clone(),
            (Source::Recent, _) => self.library.history.iter().map(Track::from).collect(),
            (Source::Playlist(n), _) => self.library.playlists.get(n).map(|p| p.tracks.iter().map(Track::from).collect()).unwrap_or_default(),
            (Source::Artist, _) => self.artist_view.as_ref().map(|v| v.songs.clone()).unwrap_or_default(),
            (Source::Collection, _) => self.collection_view.as_ref().map(|v| v.tracks.clone()).unwrap_or_default(),
            (Source::Local, _) => self.local_tracks.iter().map(local::track_of).collect(),
            _ => Vec::new(),
        }
    }

    // ---- Playback -------------------------------------------------------------

    pub(crate) fn play_from(&mut self, list: Vec<Track>, index: usize, cx: &mut Context<Self>) {
        if index >= list.len() {
            return;
        }
        // Music of one's own, listening along: the session goes on without following it.
        self.stop_following(cx);
        // Another list of songs: whatever radio ran is over.
        self.radio = None;
        self.playback.order = transport::Order::default();
        self.queue = list;
        self.index = Some(index);
        self.playing = true;
        self.start(cx);
    }

    /// Keeps a song's big cover for when it plays again, the oldest dropped past a few.
    pub(crate) fn keep_big_cover(&mut self, video_id: String, big: BigCover) {
        self.big_covers.retain(|(id, _)| *id != video_id);
        self.big_covers.push((video_id, big));
        let excess = self.big_covers.len().saturating_sub(BIG_COVERS);
        self.big_covers.drain(..excess);
    }

    pub(crate) fn prefetch_next_cover(&mut self, cx: &mut Context<Self>) {
        if let Some(next) = self.next_index().and_then(|i| self.queue.get(i)).cloned() {
            self.fetch_big_cover(&next, cx);
        }
    }

    /// Do not wait for remote artwork or local tag parsing before starting audio.
    fn fetch_big_cover(&mut self, track: &Track, cx: &mut Context<Self>) {
        let id = track.video_id.clone();
        if track.local.is_some() || self.big_covers.iter().any(|(key, _)| *key == id) || !self.playback.covers.insert(id.clone()) {
            return;
        }
        let (url, path) = (track.thumbnail.clone(), local_files::path_of(&id));
        let youtube = self.youtube.clone();
        cx.spawn(async move |this, cx| {
            let big = cx.background_executor().spawn(async move {
                let image = match path {
                    Some(path) => local_files::cover(&path),
                    None => url.and_then(|url| youtube.cover_image(&url).ok()),
                };
                image.map(|img| BigCover::from(&img))
            }).await;
            let _ = this.update(cx, |app, cx| {
                app.playback.covers.remove(&id);
                let Some(big) = big else { return };
                if app.current().is_some_and(|t| t.video_id == id) {
                    app.cover = Some(big.cover.clone());
                    app.cover_large = Some(big.cover_large.clone());
                    app.stage_art = Some(big.art.clone());
                    app.ambient = Some(big.glow.clone());
                    app.cover_sharp = true;
                    appearance::set_cover_colour(big.colour);
                    cx.notify();
                }
                app.keep_big_cover(id, big);
            });
        })
        .detach();
    }

    fn wants_autoplay(&self) -> bool {
        self.autoplay && self.playing && self.playback.started && !self.playback.terminal
            && self.radio.is_none() && !self.following() && !self.shuffle && self.repeat == Repeat::Off
            && self.index.is_some_and(|i| i + 1 == self.queue.len())
            && self.current().is_some_and(|t| youtube::VideoId::parse(&t.video_id).is_some() && !self.library.is_disliked(&t.video_id))
    }

    pub(crate) fn autoplay_changed(&mut self, cx: &mut Context<Self>) {
        self.playback.invalidate_autoplay();
        if self.wants_autoplay() {
            if let Some(track) = self.current() {
                self.extend_with_radio(track.video_id.clone(), cx);
            }
        }
    }

    pub(crate) fn queue_edited(&mut self) {
        self.playback.invalidate_autoplay();
        self.invalidate_radio_request();
    }

    /// Queues songs like `video_id` after the last one (autoplay), none twice.
    pub(crate) fn extend_with_radio(&mut self, video_id: String, cx: &mut Context<Self>) {
        if !self.wants_autoplay() || self.current().is_none_or(|t| t.video_id != video_id) {
            return;
        }
        let revision = self.playback.autoplay_revision;
        let youtube = self.youtube.clone();
        cx.spawn(async move |this, cx| {
            let found = cx.background_executor().spawn(async move { youtube.radio(&video_id) }).await;
            let _ = this.update(cx, |app, cx| {
                if app.playback.autoplay_revision != revision || !app.wants_autoplay() {
                    return;
                }
                let Ok(found) = found else { return };
                let mut added = 0;
                for item in found {
                    if added == 20 {
                        break;
                    }
                    if youtube::VideoId::parse(&item.video_id).is_some() && !app.queue.iter().any(|t| t.video_id == item.video_id) && !app.library.is_disliked(&item.video_id) {
                        let track = Track::from(item);
                        app.fetch_art(&track, cx);
                        app.queue.push(track);
                        added += 1;
                    }
                }
                if added > 0 {
                    app.queue_changed(cx);
                }
            });
        })
        .detach();
    }

    /// Shows the current track at once with what is at hand, then loads its stream and big cover.
    pub(crate) fn start(&mut self, cx: &mut Context<Self>) {
        let Some(track) = self.index.and_then(|i| self.queue.get(i)).cloned() else { return };
        self.previous_ambient = self.ambient.take();
        self.cover_motion = MotionState::default();
        self.stage_cover_motion = MotionState::default();
        self.ambient_motion = MotionState::default();
        // The row's thumbnail is plenty to work the backdrop out from.
        let source = track.local.clone().or_else(|| self.art.get(&track.video_id).and_then(|a| ambient::rgba_of(&a.small)).map(Arc::new));
        let cached = self.big_covers.iter().find(|(id, _)| *id == track.video_id).map(|(_, b)| b.clone());
        self.cover_sharp = track.local.is_some() || cached.is_some();
        (self.cover, self.cover_large) = match (&track.local, self.art.get(&track.video_id)) {
            (Some(local), _) => (Some(ambient::cover(local, 224)), Some(ambient::cover(local, STAGE_ART))),
            // Until the big one arrives, the row's artwork stands in for both.
            (None, Some(art)) => (Some(art.small.clone()), Some(art.small.clone())),
            _ => (None, None),
        };
        // A thumbnail is plenty for a backdrop blurred this far.
        self.ambient = source.as_ref().map(|s| ambient::ambient(s, 0.85));
        self.stage_art = source.as_ref().map(|s| StageArt { soft: ambient::soft(s), colors: ambient::palette(s) });
        // "Cover" accent: the song's colour, from the artwork at hand (the big cover refines it).
        if let Some(s) = &source {
            appearance::set_cover_colour(ambient::accent_from(s));
        }
        // Its big cover, made ready before (the next song's is fetched ahead): sharp at once.
        if let Some(big) = &cached {
            self.cover = Some(big.cover.clone());
            self.cover_large = Some(big.cover_large.clone());
            self.ambient = Some(big.glow.clone());
            self.stage_art = Some(big.art.clone());
            appearance::set_cover_colour(big.colour);
        }

        self.listen_flush();
        self.queue_edited();
        // Transfer ownership before begin cancels obsolete work. Settings changes
        // invalidate the ticket, even if the next ID stays the same.
        let adopting = self.prefetching.as_deref() == Some(track.video_id.as_str())
            && self.playback.upcoming.as_ref().is_some_and(|p| !p.cancelled())
            && self.playback.ahead.is_some();
        let promoted = adopting.then(|| (self.playback.ahead.take(), self.playback.upcoming.take()));
        self.playback.begin(&mut self.resume_at);
        self.prefetching = None;
        self.generation += 1;
        let generation = self.generation;
        self.shuffle_next = None;
        self.loading = true;
        self.error = None;
        self.playback_error = None;
        self.quality = SharedString::default();
        self.lossless_from = None;
        self.length = Duration::ZERO;
        self.lyric_tools.reset();
        self.lyric_offset = 0;
        self.lyrics_source = SharedString::default();
        self.lyrics_synced = false;
        self.lyrics = Lyrics::Loading;
        self.lyric_options.clear();
        self.lyric_style.edit = None;
        self.queue_undo = None;
        self.lyric_motion = LyricMotion::new(0);
        self.extras = LyricExtras::default();
        let fade = std::mem::take(&mut self.fade_next);
        // A crossfade keeps the last song going under this one; otherwise it stops now.
        let live = self
            .prefetched
            .as_mut()
            .filter(|(id, _)| *id == track.video_id)
            .is_some_and(|(_, next)| self.audio.arm(generation.wrapping_sub(1), &mut next.input, false));
        if !fade && !live {
            self.audio.reset(generation);
        }
        self.report_media(Duration::ZERO);
        self.fetch_big_cover(&track, cx);
        // Fetched ahead while the last song played: it starts at once.
        if let Some((_, loaded)) = self.prefetched.take().filter(|(id, _)| *id == track.video_id) {
            self.loaded(generation, &track, Ok(loaded), fade, cx);
            cx.notify();
            return;
        }
        if let Some((ticket, progress)) = promoted {
            self.playback.load = ticket;
            if let Some(p) = &progress { p.set_standby(false); }
            self.playback.progress = progress;
            audio::log("load promoted in-flight request");
            cx.notify();
            return;
        }
        let request = self.load_request(&track);
        let ticket = request.cancel.clone();
        self.playback.progress = Some(request.progress.clone());
        self.playback.load = Some(ticket.clone());
        let youtube = self.youtube.clone();
        cx.spawn(async move |this, cx| {
            let result = cx.background_executor().spawn(async move { fetch_loaded(&youtube, &request) }).await;
            let _ = this.update(cx, |app, cx| {
                if app.generation != generation || !current_request(&app.playback.load, &ticket) {
                    return;
                }
                app.loaded(generation, &track, result, fade, cx);
            });
        })
        .detach();
        cx.notify();
    }

    /// What fetching `track` takes, with the settings as they are.
    fn load_request(&self, track: &Track) -> LoadRequest {
        let cancel = Arc::new(AtomicBool::new(false));
        LoadRequest {
            video_id: track.video_id.clone(),
            title: track.title.to_string(),
            artist: track.artist.to_string(),
            seconds: clock_seconds(&track.duration),
            progress: Arc::new(loading::Progress::new(cancel.clone())),
            cancel,
            // Lossless first, from the addons in order, when they're on.
            addons: if self.lossless { self.addons.clone() } else { Vec::new() },
            tier: self.tier,
        }
    }

    /// The song after this one, as it will come when this one ends (shuffle's pick is made
    /// ahead, so it can be fetched ahead too).
    pub(crate) fn next_index(&self) -> Option<usize> {
        let i = self.index?;
        let n = self.queue.len();
        match self.repeat {
            Repeat::One => Some(i),
            _ if self.shuffle && n > 1 => self.shuffle_next,
            Repeat::All if n > 0 => Some((i + 1) % n),
            _ => (i + 1 < n).then_some(i + 1),
        }
    }

    pub(crate) fn reload_network_audio(&mut self, cx: &mut Context<Self>) {
        cancel(&mut self.playback.ahead);
        self.playback.upcoming = None;
        self.prefetching = None;
        self.prefetched = None;
        if self.current().is_some_and(|song| !crate::local::is_local(&song.video_id)) && !self.playback.terminal {
            self.resume_at = self.resume_at.or_else(|| Some(self.now()));
            self.playback.restoring = false;
            self.start(cx);
        } else {
            self.prefetch_next(cx);
        }
    }

    pub(crate) fn invalidate_prefetch(&mut self, cx: &mut Context<Self>) {
        cancel(&mut self.playback.ahead);
        self.playback.upcoming = None;
        self.prefetching = None;
        self.prefetched = None;
        self.prefetch_next(cx);
    }

    /// Only arm the precise, compatible next recording while the user is playing.
    pub(crate) fn sync_gapless(&mut self) {
        let allowed = self.gapless
            && self.crossfade == 0
            && self.sleep == Sleep::Off
            && self.repeat != Repeat::One
            && !self.following()
            && self.playing
            && !self.loading
            && !self.playback.terminal;
        let target = self.next_index().and_then(|i| self.queue.get(i)).map(|t| t.video_id.as_str());
        if let Some((id, next)) = &mut self.prefetched {
            let on = allowed && Some(id.as_str()) == target && (!self.normalize || (self.track_gain - next.volume).abs() < 0.00001);
            self.audio.arm(self.generation, &mut next.input, on);
        }
    }

    pub(crate) fn prefetch_next(&mut self, cx: &mut Context<Self>) {
        let next = self.next_index().filter(|n| Some(*n) != self.index).and_then(|n| self.queue.get(n)).cloned();
        let id = next.as_ref().map(|t| t.video_id.as_str());
        if id.is_some() && (self.prefetched.as_ref().is_some_and(|(key, _)| Some(key.as_str()) == id) || self.prefetching.as_deref() == id) {
            self.sync_gapless();
            return;
        }
        cancel(&mut self.playback.ahead);
        self.playback.upcoming = None;
        self.prefetching = None;
        self.prefetched = None;
        let Some(next) = next else { return };
        let request = self.load_request(&next);
        request.progress.set_standby(true);
        let ticket = request.cancel.clone();
        self.playback.upcoming = Some(request.progress.clone());
        self.playback.ahead = Some(ticket.clone());
        self.prefetching = Some(next.video_id.clone());
        let youtube = self.youtube.clone();
        cx.spawn(async move |this, cx| {
            let result = cx.background_executor().spawn(async move { fetch_loaded(&youtube, &request) }).await;
            let _ = this.update(cx, |app, cx| {
                if current_request(&app.playback.load, &ticket) && app.loading {
                    app.loaded(app.generation, &next, result, false, cx);
                    return;
                }
                if !current_request(&app.playback.ahead, &ticket) {
                    return;
                }
                app.playback.ahead = None;
                app.playback.upcoming = None;
                app.prefetching = None;
                if app.next_index().and_then(|i| app.queue.get(i)).is_some_and(|t| t.video_id == next.video_id) {
                    if let Ok(loaded) = result {
                        app.prefetched = Some((next.video_id, loaded));
                        app.sync_gapless();
                    }
                }
            });
        })
        .detach();
    }

    fn loaded(&mut self, generation: u64, track: &Track, result: anyhow::Result<Loaded>, fade: bool, cx: &mut Context<Self>) {
        if self.playback.progress.as_ref().is_some_and(|p| p.expired()) {
            if let Some(p) = self.playback.progress.take() {
                p.report("timeout");
            }
            cancel(&mut self.playback.load);
            self.loading = false;
            self.lyrics = Lyrics::Idle;
            self.playback_failed(t("Loading timed out. Press Play to retry."), cx);
            return;
        }
        self.playback.load = None;
        if let Some(p) = &self.playback.progress {
            p.report(if result.is_ok() { "ready" } else { "failed" });
        }
        self.loading = false;
        let resume_at = self.resume_at.take().unwrap_or_default();
        let Ok(loaded) = result else {
            self.lyrics = Lyrics::Idle;
            self.playback_failed(t("Couldn’t load this song. Press Play to retry."), cx);
            return;
        };
        loaded.progress.set_standby(false);
        self.playback.progress = Some(loaded.progress);
        self.length = loaded.length;
        self.track_gain = loaded.volume;
        self.quality = loaded.quality;
        self.lossless_from = loaded.lossless_from;
        let fade = if fade { Duration::from_secs(self.crossfade as u64) } else { Duration::ZERO };
        // A session saved at the very end starts at the beginning on replay.
        let at = if !self.length.is_zero() && resume_at >= self.length { Duration::ZERO } else { resume_at };
        self.audio.load(generation, loaded.input, self.output_volume(), self.playing, fade, at);
        let (title, artist) = (track.title.to_string(), track.artist.to_string());
        if let Some(media) = &mut self.media {
            let cover_url = track.thumbnail.as_ref().map(|url| youtube::sized(url, 544));
            media.track(&title, &artist, cover_url.as_deref(), (!self.length.is_zero()).then_some(self.length));
            media.state(false, at);
        }
        self.update_tray();
        self.fetch_lyrics(generation, track.video_id.clone(), title, artist, self.length, cx);
        cx.notify();
    }

    fn playback_failed(&mut self, message: &str, cx: &mut Context<Self>) {
        if !self.playback.finish_once() {
            return;
        }
        // A failure is not a queue action. Leave Play and Next to the listener.
        audio::log(match self.audio.status().error {
            Some(audio::Fault::Seek) => "playback error seek",
            Some(audio::Fault::Decode) => "playback error decode",
            _ => "playback error load",
        });
        let fault = self.playback.progress.as_ref().and_then(|p| p.network_fault());
        let stage = self.playback.progress.as_ref().map_or(loading::SOURCE, |p| p.stage());
        self.playback.failure = fault.map(|reason| (reason, stage));
        let message = match fault {
            Some(loading::NetworkFault::LoginRequired) => t("Sign in on YouTube Music to play this track."),
            Some(loading::NetworkFault::AgeCheck) => t("Verify your age on YouTube Music."),
            Some(loading::NetworkFault::ContentCheck) => t("Confirm this content on YouTube Music."),
            Some(loading::NetworkFault::Restricted) => t("YouTube restricts this track."),
            Some(loading::NetworkFault::Unavailable) => t("YouTube marked this track unavailable."),
            Some(loading::NetworkFault::Unauthorized) => t("YouTube requires authorization. Open YT Music."),
            Some(loading::NetworkFault::Gone | loading::NetworkFault::Expired) => t("The audio link is no longer available."),
            Some(loading::NetworkFault::Denied) => match stage {
                loading::AUDIO | loading::DECODE => t("YouTube denied the audio stream."),
                _ => t("YouTube denied playback before the track started."),
            },
            Some(loading::NetworkFault::Limited) => t("YouTube is limiting requests. Please retry later."),
            Some(loading::NetworkFault::Timeout) => t("The music server timed out. Press Play to retry."),
            Some(loading::NetworkFault::Interrupted) => t("Audio connection interrupted. Press Play to resume."),
            None => message,
        };
        let status = self.audio.status();
        if status.generation == self.generation && status.error == Some(audio::Fault::Decode) && !status.position.is_zero() {
            self.playback.retry_from = Some(status.position);
        } else if status.error == Some(audio::Fault::Seek) {
            self.playback.retry_from = None;
        }
        self.playback_error = Some(message.to_owned());
        self.playing = false;
        self.playback.progress = None;
        self.sync_gapless();
        self.report_media(self.now());
        cx.notify();
    }

    pub(crate) fn loading_label(&self) -> &'static str {
        match self.playback.progress.as_ref().map(|p| p.stage()) {
            Some(loading::ADDON) => t("Checking lossless sources…"),
            Some(loading::ALTERNATE) => t("Checking another upload…"),
            Some(loading::AUDIO) => t("Receiving audio…"),
            Some(loading::DECODE) => t("Preparing decoder…"),
            _ => t("Finding audio…"),
        }
    }

    pub(crate) fn playback_active(&self) -> bool {
        let status = self.audio.status();
        self.playing && !self.loading && status.generation == self.generation && status.ready
            && !status.buffering && !status.ended && status.error.is_none() && !status.progress.is_zero()
    }

    pub(crate) fn engine_tick(&mut self, cx: &mut Context<Self>) {
        if self.loading && self.playback.progress.as_ref().is_some_and(|p| p.expired()) {
            if let Some(p) = self.playback.progress.take() {
                p.report("timeout");
            }
            cancel(&mut self.playback.load);
            self.loading = false;
            self.lyrics = Lyrics::Idle;
            self.playback_failed(t("Loading timed out. Press Play to retry."), cx);
            return;
        }
        let status = self.audio.status();
        if status.generation != self.generation || self.loading || self.playback.terminal || self.index.is_none() {
            return;
        }
        if let Some(length) = status.duration {
            self.length = length;
        }
        if self.playing && !self.playback.started && !status.progress.is_zero() {
            self.playback.started = true;
            if let Some(p) = self.playback.progress.as_ref() {
                // The deadline is only for startup. Retain the per-track diagnostic
                // channel so an HTTP refusal later in the song is not a generic decoder error.
                p.report("first-samples");
            }
            if let Some(song) = self.index.and_then(|i| self.queue.get(i)) {
                self.playback.order.started(&song.video_id);
            }
            // Going back only populates the forward history after the new
            // track actually plays. Pick the next song before prefetching it.
            self.shuffle_next = if self.shuffle { self.pick_shuffle() } else { None };
            if let Some(saved) = self.current().filter(|_| settings::get("keep_history").as_deref() != Some("0")).map(library::Saved::from) {
                self.library.played(saved);
                self.library.save();
            }
            self.on_track_changed(cx);
            self.prefetch_next_cover(cx);
            self.autoplay_changed(cx);
        }
        match status.error {
            Some(audio::Fault::Decode) => return self.playback_failed(t("Couldn’t play this song. Press Play to retry."), cx),
            Some(audio::Fault::Seek) => return self.playback_failed(t("Couldn’t seek. Press Play to restart."), cx),
            Some(audio::Fault::Output) if self.playback_error.is_none() => {
                self.playback_error = Some(t("No audio output. Waiting for a device…").into());
                cx.notify();
            }
            None if status.ready && self.playback_error.take().is_some() => cx.notify(),
            _ => {}
        }
        // MPRIS is asked where the song is, and answers with what it was last told.
        #[cfg(not(windows))]
        let stale = self.playback_active() && self.playback.media_told.is_none_or(|at| at.elapsed() >= Duration::from_secs(1));
        #[cfg(windows)]
        let stale = false;
        if stale || self.playback.media_playing != self.playback_active() {
            self.report_media(status.position);
            cx.notify();
        }
        if status.ended && self.playback.finish_once() {
            if self.playing {
                self.track_ended(cx);
            }
            cx.notify();
        } else if self.playback_active() {
            self.maybe_crossfade(cx);
        }
    }

    pub(crate) fn now(&self) -> Duration {
        let status = self.audio.status();
        if status.generation == self.generation && !self.loading { status.position } else { Duration::ZERO }
    }

    // Only an explicit click can leave the app. Never send a signed URL.
    pub(crate) fn official_playback(&self) -> Option<String> {
        let (fault, _) = self.playback.failure?;
        if !fault.stops_playback() || !self.retryable_error() { return None; }
        let id = youtube::VideoId::parse(&self.current()?.video_id)?;
        Some(crate::share::song_link(id.get()))
    }

    pub(crate) fn playback_details(&self, video_id: &str) -> Option<String> {
        let (fault, stage) = self.playback.failure?;
        if !self.retryable_error() || self.current()?.video_id != video_id { return None; }
        Some(fault.diagnostics(stage))
    }

    pub(crate) fn retryable_error(&self) -> bool {
        self.index.is_some() && self.playback.terminal && self.playback_error.is_some()
    }

    pub(crate) fn toggle(&mut self, cx: &mut Context<Self>) {
        if self.index.is_none() {
            let list = if self.tab == Tab::Search && !self.results.is_empty() { &self.results } else { &self.home.tracks };
            if !list.is_empty() {
                self.play_from(list.clone(), 0, cx);
            }
            return;
        }
        if self.playback.terminal {
            if self.retryable_error() {
                self.playback.restoring = false;
                self.resume_at = self.playback.retry_from.take();
            }
            self.playing = true;
            self.start(cx);
            return;
        }
        self.playing = !self.playing;
        self.sync_gapless();
        if self.playing {
            self.audio.play();
            if self.playback.started && self.prefetched.is_none() && self.prefetching.is_none() {
                self.prefetch_next(cx);
            }
        } else {
            self.audio.pause();
        }
        self.autoplay_changed(cx);
        self.report_media(self.now());
        cx.notify();
    }

    /// What the audio engine plays at: the listener's volume (on a squared curve, as ears
    /// hear loudness), times the track's normalising gain when normalisation is on.
    pub(crate) fn output_volume(&self) -> f32 {
        (if self.normalize { self.track_gain } else { 1.0 }) * self.volume * self.volume
    }

    /// Sets the listener's volume (0 to 1) and unmutes, as moving a volume slider does.
    pub(crate) fn set_volume(&mut self, volume: f32) {
        self.volume = volume.clamp(0.0, 1.0);
        if self.muted && self.volume > 0.0 {
            self.muted = false;
            self.audio.mute(false);
        }
        self.audio.set_volume(self.output_volume());
        settings::set("volume", &format!("{:.2}", self.volume));
    }

    pub(crate) fn seek(&mut self, fraction: f32) {
        self.seek_to(self.length.mul_f32(fraction.clamp(0.0, 1.0)));
    }

    pub(crate) fn seek_to(&mut self, to: Duration) {
        if !self.loading && self.length > Duration::ZERO {
            let to = to.min(self.length);
            self.audio.seek(to);
            self.report_media(to);
        }
    }

    /// Tells Windows' media controls where playback stands.
    pub(crate) fn report_media(&mut self, position: Duration) {
        let playing = self.playback_active();
        self.playback.media_playing = playing;
        self.playback.media_told = Some(Instant::now());
        if let Some(media) = &mut self.media {
            media.state(playing, position);
        }
    }

    /// A media key, or a button in Windows' media flyout.
    pub(crate) fn media_event(&mut self, event: media::Event, cx: &mut Context<Self>) {
        use media::{Event, SeekDirection};
        let step = |this: &Self, direction: SeekDirection, by: Duration| match direction {
            SeekDirection::Forward => this.now() + by,
            SeekDirection::Backward => this.now().saturating_sub(by),
        };
        match event {
            Event::Toggle => self.toggle(cx),
            Event::Play if !self.playing => self.toggle(cx),
            Event::Pause if self.playing => self.toggle(cx),
            Event::Stop => {
                self.queue_edited();
                if self.playing {
                    self.toggle(cx);
                }
            }
            Event::Next => self.skip(1, cx),
            Event::Previous => self.skip(-1, cx),
            Event::Seek(direction) => self.seek_to(step(self, direction, Duration::from_secs(10))),
            Event::SeekBy(direction, by) => self.seek_to(step(self, direction, by)),
            Event::SetPosition(position) => self.seek_to(position.0),
            _ => {}
        }
        cx.notify();
    }

    /// Next or previous; with shuffle on, next is any other track in the queue.
    pub(crate) fn skip(&mut self, by: isize, cx: &mut Context<Self>) {
        audio::log(if by > 0 { "queue next" } else { "queue previous" });
        let (Some(i), n) = (self.index, self.queue.len()) else { return };
        if n == 0 {
            return;
        }
        if self.playback.terminal && self.playback_error.is_some() {
            self.playing = true;
        }
        let next = if self.shuffle && by < 0 {
            let ids = self.queue.iter().map(|t| t.video_id.as_str()).collect::<Vec<_>>();
            let Some(previous) = self.playback.order.previous(&ids, i) else {
                self.seek_to(Duration::ZERO);
                return;
            };
            previous
        } else if self.shuffle && by > 0 && n > 1 {
            self.shuffle_next.filter(|p| *p < n && *p != i).or_else(|| self.pick_shuffle()).unwrap_or((i + 1) % n)
        } else {
            ((i as isize + by).rem_euclid(n as isize)) as usize
        };
        self.index = Some(next);
        self.start(cx);
    }

    pub(crate) fn skip_disliked(&mut self, cx: &mut Context<Self>) {
        let Some(i) = self.index else { return };
        let next = (i + 1..self.queue.len()).find(|&n| !self.library.is_disliked(&self.queue[n].video_id));
        if let Some(next) = next {
            self.index = Some(next);
            self.start(cx);
            return;
        }
        // Do not wrap to the rejected track when it was the last one.
        self.listen_flush();
        self.queue_edited();
        self.playback.begin(&mut self.resume_at);
        self.playback.terminal = true;
        self.generation += 1;
        self.loading = false;
        self.playing = false;
        self.playback_error = None;
        self.prefetched = None;
        self.prefetching = None;
        self.audio.reset(self.generation);
        self.report_media(Duration::ZERO);
        cx.notify();
    }

    /// A random other song of the queue, for shuffle.
    pub(crate) fn pick_shuffle(&mut self) -> Option<usize> {
        let i = self.index?;
        let ids = self.queue.iter().map(|t| t.video_id.as_str()).collect::<Vec<_>>();
        let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos() as usize);
        self.playback.order.next(&ids, i, seed ^ (self.generation as usize).wrapping_mul(2_654_435_761))
    }

    /// Near the end of a song with crossfade on: the next one starts, fading in over it.
    pub(crate) fn maybe_crossfade(&mut self, cx: &mut Context<Self>) {
        if self.following()
            || self.crossfade == 0
            || !self.playing
            || self.loading
            || self.length.is_zero()
            || self.crossfaded == self.generation
        {
            return;
        }
        let left = self.length.saturating_sub(self.now());
        if left > Duration::from_secs(self.crossfade as u64) || self.now().is_zero() {
            return;
        }
        // Only into a song that's here already, and never past a sleep timer or Repeat One.
        let Some(next) = self.next_index().filter(|n| Some(*n) != self.index) else { return };
        let ready = self.queue.get(next).is_some_and(|t| self.prefetched.as_ref().is_some_and(|(id, _)| *id == t.video_id));
        if !ready || self.sleep == Sleep::EndOfSong || self.repeat == Repeat::One {
            return;
        }
        audio::log("queue crossfade");
        self.crossfaded = self.generation;
        self.fade_next = true;
        self.index = Some(next);
        self.start(cx);
    }

    pub(crate) fn track_ended(&mut self, cx: &mut Context<Self>) {
        audio::log("queue end of track");
        // Listening along: on to the host's next song (it's queued), or wait for their news.
        if self.following() {
            if self.index.is_some_and(|i| i + 1 < self.queue.len()) {
                self.index = self.index.map(|i| i + 1);
                self.start(cx);
            } else {
                self.playing = false;
            }
            return;
        }
        // Sleep timer set to the end of the song: stop here, whatever comes next.
        if self.sleep == Sleep::EndOfSong {
            self.sleep = Sleep::Off;
            self.playing = false;
            self.report_media(self.length);
            cx.notify();
            return;
        }
        match (self.repeat, self.index) {
            (Repeat::One, Some(_)) => self.start(cx),
            (Repeat::All, Some(_)) => self.skip(1, cx),
            (Repeat::Off, Some(i)) if (self.shuffle && self.queue.len() > 1) || i + 1 < self.queue.len() => self.skip(1, cx),
            _ => self.playing = false,
        }
    }

    pub(crate) fn current(&self) -> Option<&Track> {
        self.index.and_then(|i| self.queue.get(i))
    }

    /// Takes a colour (or "system") as the accent, or "cover" to follow each song's cover.
    pub(crate) fn pick_accent(&mut self, key: &str) {
        let cover = key == "cover";
        appearance::set_follow_cover(cover);
        settings::set("accent_cover", if cover { "1" } else { "0" });
        if !cover {
            appearance::set_accent(key);
            settings::set("accent", key);
            self.accent_choice = key.to_string();
        }
    }

    pub(crate) fn open_panel(&mut self, panel: Panel) {
        self.panel = if self.panel == panel { Panel::None } else { panel };
        self.panel_motion = MotionState::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restore_is_bound_to_one_generation_and_end_is_consumed_once() {
        let mut playback = Playback::default();
        let mut resume = Some(Duration::from_secs(75));
        playback.begin(&mut resume);
        assert_eq!(resume, Some(Duration::from_secs(75)));
        let first = Arc::new(AtomicBool::new(false));
        playback.load = Some(first.clone());
        playback.begin(&mut resume);
        assert_eq!(resume, None);
        assert!(first.load(Ordering::Acquire));
        assert!(playback.finish_once());
        assert!(!playback.finish_once());
        playback.failure = Some((loading::NetworkFault::LoginRequired, loading::SOURCE));
        playback.begin(&mut resume);
        assert!(playback.failure.is_none());
        assert!(playback.finish_once());
    }

    #[test]
    fn off_then_on_cannot_revive_an_earlier_autoplay_request() {
        let mut playback = Playback::default();
        let ticket = playback.autoplay_revision;
        playback.invalidate_autoplay();
        playback.invalidate_autoplay();
        assert_ne!(ticket, playback.autoplay_revision);
    }

    #[test]
    fn cancelled_prefetch_cannot_replace_a_newer_request_for_the_same_track() {
        let first = Arc::new(AtomicBool::new(false));
        let mut active = Some(first.clone());
        assert!(current_request(&active, &first));
        cancel(&mut active);
        let second = Arc::new(AtomicBool::new(false));
        active = Some(second.clone());
        assert!(!current_request(&active, &first));
        assert!(current_request(&active, &second));
        cancel(&mut active);
        assert!(!current_request(&active, &second));
    }
}
