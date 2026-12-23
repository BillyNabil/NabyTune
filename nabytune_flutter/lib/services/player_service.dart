import 'dart:async';
import 'dart:math';
import 'package:audio_session/audio_session.dart';
import 'package:flutter/foundation.dart';
import 'package:just_audio/just_audio.dart';
import 'package:just_audio_background/just_audio_background.dart';
import '../models/track.dart';
import 'audio_proxy.dart';
import 'library_service.dart';
import 'lyrics_service.dart';
import 'youtube_service.dart';

enum NabyRepeatMode { off, all, one }

class PlayerService extends ChangeNotifier {
  PlayerService._() {
    _initListeners();
  }

  static final PlayerService instance = PlayerService._();

  final AudioPlayer _audio = AudioPlayer();
  final List<Track> _queue = [];
  int _currentIndex = -1;
  bool _shuffle = false;
  NabyRepeatMode _repeat = NabyRepeatMode.off;
  bool _isLoading = false;
  String? _error;
  int _loadToken = 0;

  LyricsData? _lyrics;
  bool _lyricsLoading = false;

  Duration _position = Duration.zero;
  Duration _duration = Duration.zero;
  bool _isPlaying = false;

  Timer? _sleepTimer;
  Timer? _sleepTicker;
  DateTime? _sleepUntil;
  bool _sleepEndOfTrack = false;

  List<Track> get queue => List.unmodifiable(_queue);
  int get currentIndex => _currentIndex;
  Track? get currentTrack =>
      (_currentIndex >= 0 && _currentIndex < _queue.length) ? _queue[_currentIndex] : null;
  bool get shuffle => _shuffle;
  NabyRepeatMode get repeat => _repeat;
  bool get isLoading => _isLoading;
  String? get error => _error;
  LyricsData? get lyrics => _lyrics;
  bool get lyricsLoading => _lyricsLoading;
  Duration get position => _position;
  Duration get duration => _duration;
  bool get isPlaying => _isPlaying;

  bool get hasSleepTimer => _sleepEndOfTrack || _sleepUntil != null;
  bool get sleepEndOfTrack => _sleepEndOfTrack;
  Duration? get sleepRemaining {
    if (_sleepUntil == null) return null;
    final diff = _sleepUntil!.difference(DateTime.now());
    return diff.isNegative ? Duration.zero : diff;
  }

  void _initListeners() {
    unawaited(_configureAudioSession());
    _audio.playbackEventStream.listen(
      (_) {},
      onError: (Object e, StackTrace st) {
        _isLoading = false;
        _error = e.toString().replaceFirst('Exception: ', '');
        notifyListeners();
      },
    );
    _audio.positionStream.listen((pos) {
      _position = pos;
      notifyListeners();
    });
    _audio.durationStream.listen((dur) {
      if (dur != null) {
        _duration = dur;
        notifyListeners();
      }
    });
    _audio.playerStateStream.listen((state) {
      _isPlaying = state.playing;
      if (state.processingState == ProcessingState.completed) {
        _handleTrackCompleted();
      }
      notifyListeners();
    });
  }

  Future<void> _configureAudioSession() async {
    try {
      final session = await AudioSession.instance;
      await session.configure(const AudioSessionConfiguration.music());
      session.becomingNoisyEventStream.listen((_) {
        if (_audio.playing) {
          unawaited(_audio.pause());
        }
      });
    } catch (_) {}
  }

  Future<void> playTrack(Track track, {List<Track>? newQueue}) async {
    if (newQueue != null && newQueue.isNotEmpty) {
      _queue
        ..clear()
        ..addAll(newQueue);
      _currentIndex = _queue.indexWhere((t) => t.videoId == track.videoId);
      if (_currentIndex < 0) {
        _queue.insert(0, track);
        _currentIndex = 0;
      }
    } else {
      final existing = _queue.indexWhere((t) => t.videoId == track.videoId);
      if (existing >= 0) {
        _currentIndex = existing;
      } else {
        _queue
          ..clear()
          ..add(track);
        _currentIndex = 0;
      }
    }

    await _loadCurrentTrack();

    // Auto-populate Up Next radio if user started a single track
    if (_queue.length == 1) {
      unawaited(_populateRadio(track.videoId));
    }
  }

  Future<void> playAtIndex(int index) async {
    if (index < 0 || index >= _queue.length) return;
    _currentIndex = index;
    await _loadCurrentTrack();
  }

  void addToQueue(Track track) {
    if (!_queue.any((t) => t.videoId == track.videoId)) {
      _queue.add(track);
      notifyListeners();
    }
  }

  void removeFromQueue(int index) {
    if (index < 0 || index >= _queue.length) return;
    if (index == _currentIndex) return; // Keep currently playing track
    _queue.removeAt(index);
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
    _queue.insert(newIndex, item);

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
      _currentIndex = -1;
    } else {
      final current = _queue[_currentIndex];
      _queue
        ..clear()
        ..add(current);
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

  Future<void> _populateRadio(String videoId) async {
    try {
      final radio = await YouTubeService.instance.getUpNextRadio(videoId);
      if (_queue.isEmpty || _queue.first.videoId != videoId) return;
      for (final t in radio) {
        if (!_queue.any((q) => q.videoId == t.videoId)) {
          _queue.add(t);
        }
      }
      notifyListeners();
    } catch (_) {}
  }

  Future<void> _loadCurrentTrack() async {
    final track = currentTrack;
    if (track == null) return;

    final token = ++_loadToken;
    _isLoading = true;
    _error = null;
    _position = Duration.zero;
    _duration = track.parsedDuration ?? Duration.zero;
    _lyrics = null;
    _lyricsLoading = true;
    notifyListeners();

    unawaited(_fetchLyricsFor(track, token));
    unawaited(LibraryService.instance.addHistory(track));
    unawaited(LibraryService.instance.updateCoverColorFromUrl(track.sizedThumbnail(180)));

    try {
      await _audio.stop();
      final stream = await YouTubeService.instance.resolveStream(track.videoId);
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

      final proxyUri = await AudioProxyServer.instance.registerStream(activeTrack.videoId, stream);
      if (token != _loadToken) return;

      final source = AudioSource.uri(
        proxyUri,
        tag: MediaItem(
          id: activeTrack.videoId,
          title: activeTrack.title,
          artist: activeTrack.artist,
          album: activeTrack.album.isNotEmpty ? activeTrack.album : 'NabyTune',
          duration: stream.duration ?? activeTrack.parsedDuration,
          artUri: Uri.parse(activeTrack.sizedThumbnail(544)),
        ),
      );

      await _audio.setAudioSource(source);
      if (token != _loadToken) return;
      if (stream.duration != null && _duration == Duration.zero) {
        _duration = stream.duration!;
      }
      _isLoading = false;
      notifyListeners();
      unawaited(_audio.play());
    } catch (e) {
      if (token != _loadToken) return;
      _isLoading = false;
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
    if (_audio.playing) {
      await _audio.pause();
    } else {
      await _audio.play();
    }
  }

  Future<void> seek(Duration pos) async {
    await _audio.seek(pos);
  }

  Future<void> next() async {
    if (_queue.isEmpty) return;
    if (_shuffle && _queue.length > 1) {
      final rnd = Random();
      var nextIdx = _currentIndex;
      while (nextIdx == _currentIndex) {
        nextIdx = rnd.nextInt(_queue.length);
      }
      _currentIndex = nextIdx;
    } else if (_currentIndex + 1 < _queue.length) {
      _currentIndex++;
    } else if (_repeat == NabyRepeatMode.all) {
      _currentIndex = 0;
    } else {
      return;
    }
    await _loadCurrentTrack();
  }

  Future<void> previous() async {
    if (_queue.isEmpty) return;
    if (_position.inSeconds > 3) {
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
    if (_sleepEndOfTrack) {
      _cancelSleepTimer();
      await _audio.pause();
      await _audio.seek(Duration.zero);
      return;
    }
    if (_repeat == NabyRepeatMode.one) {
      await _audio.seek(Duration.zero);
      await _audio.play();
      return;
    }
    if (_currentIndex + 1 < _queue.length || _repeat == NabyRepeatMode.all || (_shuffle && _queue.length > 1)) {
      await next();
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

  @override
  void dispose() {
    _cancelSleepTimer(notify: false);
    _audio.dispose();
    super.dispose();
  }
}
