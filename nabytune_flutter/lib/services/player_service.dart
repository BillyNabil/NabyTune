import 'dart:async';
import 'dart:math';
import 'package:audio_service/audio_service.dart';
import 'package:audio_session/audio_session.dart';
import 'package:flutter/foundation.dart';
import 'package:just_audio/just_audio.dart';
import '../models/track.dart';
import 'audio_handler.dart';
import 'audio_proxy.dart';
import 'library_service.dart';
import 'lossless_service.dart';
import 'lyrics_service.dart';
import 'youtube_service.dart';

enum NabyRepeatMode { off, all, one }

class PlayerService extends ChangeNotifier {
  PlayerService._() {
    _initListeners();
  }

  static final PlayerService instance = PlayerService._();

  final AudioPlayer _audio = AudioPlayer(
    audioLoadConfiguration: AudioLoadConfiguration(
      androidLoadControl: AndroidLoadControl(
        minBufferDuration: const Duration(seconds: 30),
        maxBufferDuration: const Duration(seconds: 120),
        bufferForPlaybackDuration: const Duration(milliseconds: 2500),
        bufferForPlaybackAfterRebufferDuration: const Duration(seconds: 5),
      ),
    ),
  );

  final List<Track> _queue = [];
  final List<int> _queueIds = [];
  final Set<String> _shufflePlayedIds = {};
  final Random _rng = Random();
  int _nextQueueUid = 1;
  int _currentIndex = -1;
  bool _shuffle = false;
  NabyRepeatMode _repeat = NabyRepeatMode.off;
  bool _isLoading = false;
  bool _isBuffering = false;
  bool _isRecovering = false;
  bool _shouldBePlaying = false;
  bool _resumeAfterInterruption = false;
  int _recoveryAttempts = 0;
  String? _error;
  int _loadToken = 0;
  bool _handlingCompletion = false;
  Future<bool>? _radioAppendFuture;
  AudioSession? _audioSession;
  Timer? _bufferingWatchdog;

  LyricsData? _lyrics;
  bool _lyricsLoading = false;
  Duration _lyricsOffset = Duration.zero;

  /// High-frequency notifiers decoupled from `notifyListeners()` so the whole UI
  /// does not rebuild 5 times per second on budget Android / MIUI devices.
  final ValueNotifier<Duration> positionNotifier = ValueNotifier(Duration.zero);
  final ValueNotifier<Duration> bufferedNotifier = ValueNotifier(Duration.zero);

  Duration _duration = Duration.zero;
  bool _isPlaying = false;
  LosslessStreamResult? _losslessInfo;

  Timer? _sleepTimer;
  Timer? _sleepTicker;
  DateTime? _sleepUntil;
  bool _sleepEndOfTrack = false;

  List<Track> get queue => List.unmodifiable(_queue);
  int queueItemIdAt(int index) => _queueIds[index];
  int get currentIndex => _currentIndex;
  Track? get currentTrack =>
      (_currentIndex >= 0 && _currentIndex < _queue.length) ? _queue[_currentIndex] : null;
  bool get shuffle => _shuffle;
  NabyRepeatMode get repeat => _repeat;
  bool get isLoading => _isLoading;
  bool get isBuffering => _isBuffering;
  bool get isRecovering => _isRecovering;
  String? get error => _error;
  LyricsData? get lyrics => _lyrics;
  bool get lyricsLoading => _lyricsLoading;
  Duration get lyricsOffset => _lyricsOffset;
  Duration get position => positionNotifier.value;
  Duration get bufferedPosition => bufferedNotifier.value;
  Duration get duration => _duration;
  bool get isPlaying => _isPlaying;
  LosslessStreamResult? get losslessInfo => _losslessInfo;
  AudioPlayer get audioPlayer => _audio;

  bool get hasSleepTimer => _sleepEndOfTrack || _sleepUntil != null;
  bool get sleepEndOfTrack => _sleepEndOfTrack;
  Duration? get sleepRemaining {
    if (_sleepUntil == null) return null;
    final diff = _sleepUntil!.difference(DateTime.now());
    return diff.isNegative ? Duration.zero : diff;
  }

  void adjustLyricsOffset(Duration delta) {
    final nextMs = (_lyricsOffset.inMilliseconds + delta.inMilliseconds).clamp(-5000, 5000);
    _lyricsOffset = Duration(milliseconds: nextMs);
    notifyListeners();
  }

  void resetLyricsOffset() {
    if (_lyricsOffset == Duration.zero) return;
    _lyricsOffset = Duration.zero;
    notifyListeners();
  }

  void _initListeners() {
    unawaited(_configureAudioSession());

    _audio.playbackEventStream.listen(
      (_) {},
      onError: (Object e, StackTrace st) {
        unawaited(_handlePlaybackError(e));
      },
    );

    _audio.positionStream.listen((pos) {
      positionNotifier.value = pos;
    });

    _audio.bufferedPositionStream.listen((buf) {
      bufferedNotifier.value = buf;
    });

    _audio.durationStream.listen((dur) {
      if (dur != null && dur != _duration) {
        _duration = dur;
        NabyAudioHandler.instance?.updateDuration(dur);
        notifyListeners();
      }
    });

    _audio.playerStateStream.listen((state) {
      final prevPlaying = _isPlaying;
      final prevBuffering = _isBuffering;
      _isPlaying = state.playing;
      _isBuffering = state.processingState == ProcessingState.buffering ||
          state.processingState == ProcessingState.loading;

      if (state.processingState == ProcessingState.ready && state.playing) {
        _recoveryAttempts = 0;
        _isRecovering = false;
        _cancelBufferingWatchdog();
      } else if (state.processingState == ProcessingState.buffering &&
          _shouldBePlaying &&
          !_isLoading &&
          !_isRecovering) {
        _startBufferingWatchdog();
      } else {
        _cancelBufferingWatchdog();
      }

      if (state.processingState == ProcessingState.idle &&
          _shouldBePlaying &&
          !_isLoading &&
          !_isRecovering &&
          currentTrack != null) {
        unawaited(_handlePlaybackError('Playback interrupted unexpectedly'));
      }

      if (state.processingState == ProcessingState.completed && !_handlingCompletion) {
        _handlingCompletion = true;
        unawaited(_handleTrackCompleted().whenComplete(() {
          _handlingCompletion = false;
        }));
      }

      if (prevPlaying != _isPlaying || prevBuffering != _isBuffering) {
        notifyListeners();
      }
    });
  }

  void _startBufferingWatchdog() {
    if (_bufferingWatchdog != null) return;
    final token = _loadToken;
    _bufferingWatchdog = Timer(const Duration(seconds: 15), () {
      _bufferingWatchdog = null;
      if (token != _loadToken) return;
      if (_shouldBePlaying && !_isLoading && !_isRecovering && currentTrack != null) {
        unawaited(_handlePlaybackError('Buffering stalled'));
      }
    });
  }

  void _cancelBufferingWatchdog() {
    _bufferingWatchdog?.cancel();
    _bufferingWatchdog = null;
  }

  Future<void> _configureAudioSession() async {
    try {
      final session = await AudioSession.instance;
      _audioSession = session;
      await session.configure(const AudioSessionConfiguration.music());
      session.becomingNoisyEventStream.listen((_) {
        _shouldBePlaying = false;
        _resumeAfterInterruption = false;
        if (_audio.playing) {
          unawaited(_audio.pause());
        }
      });
      session.interruptionEventStream.listen((event) {
        if (event.begin) {
          if (event.type == AudioInterruptionType.duck) {
            unawaited(_audio.setVolume(0.3));
          } else {
            if (_audio.playing || _shouldBePlaying) {
              _resumeAfterInterruption = true;
              unawaited(_audio.pause());
            }
          }
        } else {
          if (event.type == AudioInterruptionType.duck) {
            unawaited(_audio.setVolume(1.0));
          } else if (_resumeAfterInterruption) {
            _resumeAfterInterruption = false;
            if (event.type == AudioInterruptionType.pause) {
              _shouldBePlaying = true;
              unawaited(_playWithSession());
            }
          }
        }
      });
    } catch (_) {}
  }

  Future<void> _playWithSession() async {
    try {
      await _audioSession?.setActive(true);
    } catch (_) {}
    // Do not await `_audio.play()`, as just_audio only completes it when playback stops/ends.
    unawaited(_audio.play().catchError((Object e) {
      unawaited(_handlePlaybackError(e));
    }));
  }

  Future<void> _handlePlaybackError(Object e) async {
    final track = currentTrack;
    final resumeAt = positionNotifier.value;
    final token = _loadToken;

    // Auto-recover mid-song errors up to 5 times by refreshing the stream & resuming
    if (track != null && _recoveryAttempts < 5 && !_isRecovering) {
      _recoveryAttempts++;
      _isRecovering = true;
      _error = null;
      _cancelBufferingWatchdog();
      notifyListeners();

      await Future.delayed(Duration(milliseconds: 450 * _recoveryAttempts));
      if (token != _loadToken) {
        _isRecovering = false;
        return;
      }

      try {
        LosslessStreamResult? lossless;
        if (LosslessAddonService.instance.isReady) {
          lossless = await LosslessAddonService.instance.resolveLosslessStream(track);
        }
        if (token != _loadToken) {
          _isRecovering = false;
          return;
        }

        final stream = lossless?.streamInfo ??
            await YouTubeService.instance.resolveStream(track.videoId);
        if (token != _loadToken) {
          _isRecovering = false;
          return;
        }
        _losslessInfo = lossless;

        final audioUri = await AudioProxyServer.instance.prepareAudioUri(
          track.videoId,
          stream,
          track: track,
          isLossless: lossless != null,
        );
        if (token != _loadToken) {
          _isRecovering = false;
          return;
        }

        final artUrl = track.sizedThumbnail(544);
        final artUri = artUrl.isNotEmpty ? Uri.tryParse(artUrl) : null;
        final handler =
            NabyAudioHandler.instance ?? await ensureAudioServiceInitialized();
        handler?.setMediaItem(
          MediaItem(
            id: track.videoId,
            title: track.title,
            artist: track.artist,
            album: track.album.isNotEmpty ? track.album : 'NabyTune',
            duration: stream.duration ?? track.parsedDuration,
            artUri: artUri,
          ),
        );
        final source = AudioSource.uri(audioUri);

        await _audio.setAudioSource(
          source,
          initialPosition: resumeAt > Duration.zero ? resumeAt : null,
        );
        if (token != _loadToken) {
          _isRecovering = false;
          return;
        }
        _isLoading = false;
        _isRecovering = false;
        notifyListeners();
        if (_shouldBePlaying) {
          unawaited(_playWithSession());
        }
        return;
      } catch (_) {
        _isRecovering = false;
        // Fall through to showing error if all recovery attempts fail
      }
    }

    if (token != _loadToken) return;
    _isLoading = false;
    _isRecovering = false;
    _shouldBePlaying = false;
    _error = e.toString().replaceFirst('Exception: ', '');
    notifyListeners();
  }

  void _setQueueTracks(List<Track> tracks) {
    _shufflePlayedIds.clear();
    _queue
      ..clear()
      ..addAll(tracks);
    _queueIds
      ..clear()
      ..addAll(List.generate(tracks.length, (_) => _nextQueueUid++));
  }

  Future<void> playTrack(Track track, {List<Track>? newQueue}) async {
    if (newQueue != null && newQueue.isNotEmpty) {
      _setQueueTracks(newQueue);
      _currentIndex = _queue.indexWhere((t) => t.videoId == track.videoId);
      if (_currentIndex < 0) {
        _queue.insert(0, track);
        _queueIds.insert(0, _nextQueueUid++);
        _currentIndex = 0;
      }
    } else {
      final existing = _queue.indexWhere((t) => t.videoId == track.videoId);
      if (existing >= 0) {
        _currentIndex = existing;
      } else {
        _setQueueTracks([track]);
        _currentIndex = 0;
      }
    }

    await _loadCurrentTrack();

    if (_queue.length == 1 && LibraryService.instance.autoPlay) {
      unawaited(_appendShuffledRadio(track));
    }
  }

  Future<void> playAtIndex(int index) async {
    if (index < 0 || index >= _queue.length) return;
    _currentIndex = index;
    await _loadCurrentTrack();
  }

  void playNext(Track track) {
    if (_queue.isEmpty || _currentIndex < 0) {
      unawaited(playTrack(track));
      return;
    }
    if (currentTrack?.videoId == track.videoId) return;

    final existingIdx = _queue.indexWhere((t) => t.videoId == track.videoId);
    if (existingIdx >= 0) {
      final insertIdx = existingIdx < _currentIndex ? _currentIndex : _currentIndex + 1;
      reorderQueue(existingIdx, insertIdx);
      return;
    }
    final targetIdx = (_currentIndex + 1).clamp(0, _queue.length);
    _queue.insert(targetIdx, track);
    _queueIds.insert(targetIdx, _nextQueueUid++);
    notifyListeners();
    if (targetIdx == _currentIndex + 1) {
      unawaited(AudioProxyServer.instance.prefetchNextTrack(track.videoId));
    }
  }

  void addToQueue(Track track) {
    if (!_queue.any((t) => t.videoId == track.videoId)) {
      _queue.add(track);
      _queueIds.add(_nextQueueUid++);
      notifyListeners();
    }
  }

  void removeFromQueue(int index) {
    if (index < 0 || index >= _queue.length) return;
    if (index == _currentIndex) return;
    _queue.removeAt(index);
    _queueIds.removeAt(index);
    if (index < _currentIndex) {
      _currentIndex--;
    }
    notifyListeners();
  }

  void reorderQueue(int oldIndex, int newIndex) {
    if (oldIndex < 0 || oldIndex >= _queue.length) return;
    if (newIndex > oldIndex) newIndex--;
    if (newIndex < 0 || newIndex >= _queue.length || oldIndex == newIndex) return;

    final item = _queue.removeAt(oldIndex);
    final uid = _queueIds.removeAt(oldIndex);
    _queue.insert(newIndex, item);
    _queueIds.insert(newIndex, uid);

    if (_currentIndex == oldIndex) {
      _currentIndex = newIndex;
    } else if (oldIndex < _currentIndex && newIndex >= _currentIndex) {
      _currentIndex--;
    } else if (oldIndex > _currentIndex && newIndex <= _currentIndex) {
      _currentIndex++;
    }
    notifyListeners();
  }

  void clearUpcomingQueue() {
    if (_currentIndex < 0 || _currentIndex >= _queue.length) {
      _queue.clear();
      _queueIds.clear();
      _currentIndex = -1;
    } else {
      final current = _queue[_currentIndex];
      final uid = _queueIds[_currentIndex];
      _queue
        ..clear()
        ..add(current);
      _queueIds
        ..clear()
        ..add(uid);
      _currentIndex = 0;
    }
    notifyListeners();
  }

  void setSleepTimer(Duration? duration) {
    _cancelSleepTimer(notify: false);
    if (duration != null) {
      _sleepUntil = DateTime.now().add(duration);
      _sleepTimer = Timer(duration, () async {
        _cancelSleepTimer(notify: false);
        _shouldBePlaying = false;
        await _audio.pause();
        notifyListeners();
      });
      _sleepTicker = Timer.periodic(const Duration(seconds: 15), (_) {
        if (_sleepUntil != null) notifyListeners();
      });
    }
    notifyListeners();
  }

  void setSleepEndOfTrack(bool enabled) {
    _cancelSleepTimer(notify: false);
    _sleepEndOfTrack = enabled;
    notifyListeners();
  }

  void _cancelSleepTimer({bool notify = true}) {
    _sleepTimer?.cancel();
    _sleepTimer = null;
    _sleepTicker?.cancel();
    _sleepTicker = null;
    _sleepUntil = null;
    _sleepEndOfTrack = false;
    if (notify) notifyListeners();
  }

  Future<bool> _appendShuffledRadio(Track seed) {
    final active = _radioAppendFuture;
    if (active != null) return active;

    final future = () async {
      try {
        final related = await YouTubeService.instance.getRelatedTracks(seed);
        if (related.isEmpty) return false;

        final existingIds = _queue.map((q) => q.videoId).toSet();
        var candidates = related.where((t) => !existingIds.contains(t.videoId)).toList();
        if (candidates.isEmpty) {
          candidates = related.where((t) => t.videoId != seed.videoId).toList();
        }
        if (candidates.isEmpty) return false;

        candidates.shuffle(_rng);
        final wasAtEnd = _currentIndex >= _queue.length - 1;
        for (final t in candidates) {
          if (!_queue.any((q) => q.videoId == t.videoId)) {
            _queue.add(t);
            _queueIds.add(_nextQueueUid++);
          }
        }
        notifyListeners();
        if (wasAtEnd && _currentIndex + 1 < _queue.length) {
          unawaited(AudioProxyServer.instance.prefetchNextTrack(_queue[_currentIndex + 1].videoId));
        }
        return true;
      } catch (_) {
        return false;
      }
    }();

    _radioAppendFuture = future;
    future.whenComplete(() {
      if (_radioAppendFuture == future) {
        _radioAppendFuture = null;
      }
    });
    return future;
  }

  Future<void> _loadCurrentTrack() async {
    final track = currentTrack;
    if (track == null) return;

    final token = ++_loadToken;
    _cancelBufferingWatchdog();
    _recoveryAttempts = 0;
    _isRecovering = false;
    _shouldBePlaying = true;
    _resumeAfterInterruption = false;
    _shufflePlayedIds.add(track.videoId);
    _isLoading = true;
    _error = null;
    _losslessInfo = null;
    _lyricsOffset = Duration.zero;
    positionNotifier.value = Duration.zero;
    bufferedNotifier.value = Duration.zero;
    _duration = track.parsedDuration ?? Duration.zero;
    _lyrics = null;
    _lyricsLoading = true;
    notifyListeners();

    unawaited(_fetchLyricsFor(track, token));
    unawaited(LibraryService.instance.addHistory(track));
    unawaited(LibraryService.instance.updateCoverColorFromUrl(track.sizedThumbnail(180)));

    try {
      if (_audio.playing) {
        await _audio.pause();
      }
      StreamInfo stream;
      LosslessStreamResult? lossless;
      if (LosslessAddonService.instance.isReady) {
        lossless = await LosslessAddonService.instance.resolveLosslessStream(track);
        if (token != _loadToken) return;
      }

      if (lossless != null) {
        stream = lossless.streamInfo;
        _losslessInfo = lossless;
      } else {
        try {
          stream = await YouTubeService.instance.resolveStream(track.videoId);
        } catch (_) {
          await Future.delayed(const Duration(milliseconds: 400));
          if (token != _loadToken) return;
          stream = await YouTubeService.instance.resolveStream(track.videoId);
        }
      }
      if (token != _loadToken) return;

      var activeTrack = track;
      if ((track.artist.isEmpty || track.artist == 'YouTube Music') &&
          stream.author != null &&
          stream.author!.isNotEmpty) {
        activeTrack = Track(
          videoId: track.videoId,
          title: track.title.isNotEmpty ? track.title : (stream.title ?? track.title),
          artist: stream.author!,
          album: track.album,
          duration: track.duration,
          thumbnail: track.thumbnail,
        );
        if (_currentIndex >= 0 && _currentIndex < _queue.length) {
          _queue[_currentIndex] = activeTrack;
        }
        unawaited(LibraryService.instance.updateTrackMetadata(activeTrack));
        if (_lyrics == null) {
          _lyricsLoading = true;
          unawaited(_fetchLyricsFor(activeTrack, token));
        }
        notifyListeners();
      }

      var audioUri = await AudioProxyServer.instance.prepareAudioUri(
        activeTrack.videoId,
        stream,
        track: activeTrack,
        isLossless: lossless != null,
      );
      if (token != _loadToken) return;

      final artUrl = activeTrack.sizedThumbnail(544);
      final artUri = artUrl.isNotEmpty ? Uri.tryParse(artUrl) : null;
      final handler =
          NabyAudioHandler.instance ?? await ensureAudioServiceInitialized();
      handler?.setMediaItem(
        MediaItem(
          id: activeTrack.videoId,
          title: activeTrack.title,
          artist: activeTrack.artist,
          album: activeTrack.album.isNotEmpty ? activeTrack.album : 'NabyTune',
          duration: stream.duration ?? activeTrack.parsedDuration,
          artUri: artUri,
        ),
      );
      AudioSource buildSource(Uri uri) => AudioSource.uri(uri);

      try {
        await _audio.setAudioSource(buildSource(audioUri));
      } catch (e) {
        if (lossless != null && token == _loadToken) {
          // Lossless stream failed to load — fall back seamlessly to YouTube
          _losslessInfo = null;
          stream = await YouTubeService.instance.resolveStream(activeTrack.videoId);
          if (token != _loadToken) return;
          audioUri = await AudioProxyServer.instance.prepareAudioUri(
            activeTrack.videoId,
            stream,
          );
          if (token != _loadToken) return;
          handler?.setMediaItem(
            MediaItem(
              id: activeTrack.videoId,
              title: activeTrack.title,
              artist: activeTrack.artist,
              album: activeTrack.album.isNotEmpty ? activeTrack.album : 'NabyTune',
              duration: stream.duration ?? activeTrack.parsedDuration,
              artUri: artUri,
            ),
          );
          await _audio.setAudioSource(buildSource(audioUri));
        } else {
          rethrow;
        }
      }
      if (token != _loadToken) return;
      if (stream.duration != null && _duration == Duration.zero) {
        _duration = stream.duration!;
      }
      _isLoading = false;
      notifyListeners();
      unawaited(_playWithSession());
      // Prefetch next track in queue, or proactively populate & shuffle YT Music radio when at queue end
      if (_currentIndex + 1 < _queue.length) {
        unawaited(AudioProxyServer.instance.prefetchNextTrack(_queue[_currentIndex + 1].videoId));
      } else if (_repeat == NabyRepeatMode.off && LibraryService.instance.autoPlay) {
        unawaited(_appendShuffledRadio(activeTrack));
      }
    } catch (e) {
      if (token != _loadToken) return;
      _isLoading = false;
      _shouldBePlaying = false;
      _error = e.toString().replaceFirst('Exception: ', '');
      notifyListeners();
    }
  }

  Future<void> _fetchLyricsFor(Track track, int token) async {
    final data = await LyricsService.instance.fetchLyrics(track);
    if (token != _loadToken) return;
    _lyrics = data;
    _lyricsLoading = false;
    notifyListeners();
  }

  Future<void> togglePlay() async {
    if (_error != null) {
      await _loadCurrentTrack();
      return;
    }
    try {
      if (_audio.playing) {
        _shouldBePlaying = false;
        _cancelBufferingWatchdog();
        await _audio.pause();
      } else {
        _shouldBePlaying = true;
        await _playWithSession();
      }
    } catch (e) {
      await _handlePlaybackError(e);
    }
  }

  Future<void> playFromSystem() async {
    if (currentTrack == null) return;
    if (_error != null) {
      await _loadCurrentTrack();
      return;
    }
    try {
      _shouldBePlaying = true;
      await _playWithSession();
    } catch (e) {
      await _handlePlaybackError(e);
    }
  }

  Future<void> pauseFromSystem() async {
    _shouldBePlaying = false;
    _cancelBufferingWatchdog();
    await _audio.pause();
  }

  Future<void> stopFromSystem() async {
    _shouldBePlaying = false;
    _cancelBufferingWatchdog();
    await _audio.stop();
  }

  Future<void> seek(Duration pos) async {
    try {
      positionNotifier.value = pos;
      await _audio.seek(pos);
    } catch (_) {}
  }

  Future<void> seekBy(Duration delta) async {
    final targetMs = positionNotifier.value.inMilliseconds + delta.inMilliseconds;
    final maxMs = _duration > Duration.zero ? _duration.inMilliseconds : targetMs;
    final clampedMs = targetMs.clamp(0, maxMs < 0 ? 0 : maxMs);
    await seek(Duration(milliseconds: clampedMs));
  }

  Future<void> next() async {
    if (_queue.isEmpty) return;
    if (_shuffle && _queue.length > 1) {
      final unplayed = <int>[];
      for (var i = 0; i < _queue.length; i++) {
        if (i != _currentIndex && !_shufflePlayedIds.contains(_queue[i].videoId)) {
          unplayed.add(i);
        }
      }
      if (unplayed.isNotEmpty) {
        _currentIndex = unplayed[_rng.nextInt(unplayed.length)];
      } else if (_repeat == NabyRepeatMode.off &&
          LibraryService.instance.autoPlay &&
          currentTrack != null) {
        final prevLen = _queue.length;
        final added = await _appendShuffledRadio(currentTrack!);
        if (added && _queue.length > prevLen) {
          _currentIndex = prevLen;
        } else {
          _shufflePlayedIds.clear();
          var nextIdx = _currentIndex;
          while (nextIdx == _currentIndex) {
            nextIdx = _rng.nextInt(_queue.length);
          }
          _currentIndex = nextIdx;
        }
      } else {
        _shufflePlayedIds.clear();
        var nextIdx = _currentIndex;
        while (nextIdx == _currentIndex) {
          nextIdx = _rng.nextInt(_queue.length);
        }
        _currentIndex = nextIdx;
      }
    } else if (_currentIndex + 1 < _queue.length) {
      _currentIndex++;
    } else if (_repeat == NabyRepeatMode.all) {
      _currentIndex = 0;
    } else if (LibraryService.instance.autoPlay && currentTrack != null) {
      final prevLen = _queue.length;
      final added = await _appendShuffledRadio(currentTrack!);
      if (added && _queue.length > prevLen) {
        _currentIndex = prevLen;
      } else {
        return;
      }
    } else {
      return;
    }
    await _loadCurrentTrack();
  }

  Future<void> previous() async {
    if (_queue.isEmpty) return;
    if (positionNotifier.value.inSeconds > 3) {
      await seek(Duration.zero);
      return;
    }
    if (_currentIndex > 0) {
      _currentIndex--;
    } else if (_repeat == NabyRepeatMode.all) {
      _currentIndex = _queue.length - 1;
    } else {
      await seek(Duration.zero);
      return;
    }
    await _loadCurrentTrack();
  }

  Future<void> _handleTrackCompleted() async {
    // Guard against premature mid-song stream EOF reported as completed by ExoPlayer
    if (_duration > const Duration(seconds: 15) &&
        positionNotifier.value < _duration - const Duration(seconds: 5) &&
        _recoveryAttempts < 5 &&
        _shouldBePlaying &&
        currentTrack != null) {
      await _handlePlaybackError('Stream ended unexpectedly');
      return;
    }

    if (_sleepEndOfTrack) {
      _cancelSleepTimer();
      _shouldBePlaying = false;
      await _audio.pause();
      await _audio.seek(Duration.zero);
      return;
    }
    if (_repeat == NabyRepeatMode.one) {
      await _audio.seek(Duration.zero);
      unawaited(_playWithSession());
      return;
    }
    if (_currentIndex + 1 < _queue.length ||
        _repeat == NabyRepeatMode.all ||
        (_shuffle && _queue.length > 1) ||
        LibraryService.instance.autoPlay) {
      await next();
    } else {
      _shouldBePlaying = false;
    }
  }

  void toggleShuffle() {
    _shuffle = !_shuffle;
    notifyListeners();
  }

  void cycleRepeat() {
    _repeat = switch (_repeat) {
      NabyRepeatMode.off => NabyRepeatMode.all,
      NabyRepeatMode.all => NabyRepeatMode.one,
      NabyRepeatMode.one => NabyRepeatMode.off,
    };
    notifyListeners();
  }

  void setRepeatMode(NabyRepeatMode mode) {
    if (_repeat == mode) return;
    _repeat = mode;
    notifyListeners();
  }

  @override
  void dispose() {
    _cancelSleepTimer(notify: false);
    _cancelBufferingWatchdog();
    positionNotifier.dispose();
    bufferedNotifier.dispose();
    _audio.dispose();
    super.dispose();
  }
}
