import 'dart:async';
import 'dart:ui' show Color;
import 'package:audio_service/audio_service.dart';
import 'package:flutter/foundation.dart';
import 'package:just_audio/just_audio.dart';
import 'player_service.dart';

const String kPlaybackChannelId = 'com.nabytune.nabytune_flutter.media_v3';

Future<NabyAudioHandler>? _initFuture;
String? lastAudioServiceError;

Future<NabyAudioHandler?> ensureAudioServiceInitialized() async {
  if (NabyAudioHandler.instance != null) {
    return NabyAudioHandler.instance;
  }
  try {
    return await initAudioService();
  } catch (e, st) {
    lastAudioServiceError = e.toString();
    debugPrint('ensureAudioServiceInitialized failed: $e\n$st');
    return null;
  }
}

Future<NabyAudioHandler> initAudioService() {
  final existing = NabyAudioHandler.instance;
  if (existing != null) return Future.value(existing);

  final inFlight = _initFuture;
  if (inFlight != null) return inFlight;

  final future = AudioService.init(
    builder: () => NabyAudioHandler(),
    config: const AudioServiceConfig(
      androidNotificationChannelId: kPlaybackChannelId,
      androidNotificationChannelName: 'NabyTune Playback',
      androidNotificationChannelDescription:
          'Media playback controls on status bar and lock screen',
      androidNotificationIcon: 'drawable/ic_stat_nabytune',
      notificationColor: Color(0xFF1DB954),
      androidNotificationOngoing: true,
      androidStopForegroundOnPause: true,
      androidNotificationClickStartsActivity: true,
      androidResumeOnClick: true,
      preloadArtwork: true,
      fastForwardInterval: Duration(seconds: 10),
      rewindInterval: Duration(seconds: 10),
    ),
  ).then((handler) {
    NabyAudioHandler.instance = handler;
    lastAudioServiceError = null;
    handler._broadcastState();
    return handler;
  }).whenComplete(() {
    _initFuture = null;
  });

  _initFuture = future;
  return future;
}

class NabyAudioHandler extends BaseAudioHandler with SeekHandler {
  static NabyAudioHandler? instance;

  StreamSubscription<PlaybackEvent>? _playbackSub;
  StreamSubscription<PlayerState>? _playerStateSub;

  NabyAudioHandler() {
    _playbackSub = PlayerService.instance.audioPlayer.playbackEventStream.listen(
      (_) => _broadcastState(),
      onError: (_, _) => _broadcastState(),
    );
    _playerStateSub = PlayerService.instance.audioPlayer.playerStateStream.listen(
      (_) => _broadcastState(),
    );
    PlayerService.instance.addListener(_broadcastState);
  }

  void setMediaItem(MediaItem item) {
    try {
      mediaItem.add(item);
      _broadcastState();
    } catch (e) {
      debugPrint('NabyAudioHandler.setMediaItem failed: $e');
    }
  }

  void updateDuration(Duration duration) {
    try {
      final current = mediaItem.value;
      if (current != null &&
          current.duration != duration &&
          duration > Duration.zero) {
        mediaItem.add(current.copyWith(duration: duration));
      }
    } catch (e) {
      debugPrint('NabyAudioHandler.updateDuration failed: $e');
    }
  }

  void _broadcastState() {
    try {
      final playerService = PlayerService.instance;
      final player = playerService.audioPlayer;
      final playing = player.playing;
      final repeatMode = playerService.repeat;

      final repeatControl = MediaControl.custom(
        androidIcon: switch (repeatMode) {
          NabyRepeatMode.off => 'drawable/ic_media_repeat_off',
          NabyRepeatMode.all => 'drawable/ic_media_repeat_all',
          NabyRepeatMode.one => 'drawable/ic_media_repeat_one',
        },
        label: switch (repeatMode) {
          NabyRepeatMode.off => 'Repeat Off',
          NabyRepeatMode.all => 'Repeat All',
          NabyRepeatMode.one => 'Repeat One',
        },
        name: 'cycle_repeat',
      );

      final forward10Control = MediaControl.custom(
        androidIcon: 'drawable/ic_media_forward_10',
        label: 'Forward 10s',
        name: 'forward_10',
      );

      final processingState = switch (player.processingState) {
        ProcessingState.idle => AudioProcessingState.idle,
        ProcessingState.loading => AudioProcessingState.loading,
        ProcessingState.buffering => AudioProcessingState.buffering,
        ProcessingState.ready => AudioProcessingState.ready,
        ProcessingState.completed => AudioProcessingState.completed,
      };

      playbackState.add(
        PlaybackState(
          controls: [
            repeatControl,
            MediaControl.skipToPrevious,
            playing ? MediaControl.pause : MediaControl.play,
            MediaControl.skipToNext,
            forward10Control,
          ],
          systemActions: const {
            MediaAction.seek,
            MediaAction.seekForward,
            MediaAction.seekBackward,
            MediaAction.play,
            MediaAction.pause,
            MediaAction.playPause,
            MediaAction.skipToPrevious,
            MediaAction.skipToNext,
            MediaAction.stop,
          },
          // AudioService places custom actions in PlaybackStateCompat.CustomAction
          // and only the 3 native actions (previous, play/pause, next) in nativeActions.
          // Passing [1, 2, 3] causes IndexOutOfBounds on Android < 13.
          androidCompactActionIndices: const [0, 1, 2],
          processingState: processingState,
          playing: playing,
          updatePosition: player.position,
          bufferedPosition: player.bufferedPosition,
          speed: playing ? player.speed : 0.0,
          repeatMode: switch (repeatMode) {
            NabyRepeatMode.off => AudioServiceRepeatMode.none,
            NabyRepeatMode.all => AudioServiceRepeatMode.all,
            NabyRepeatMode.one => AudioServiceRepeatMode.one,
          },
        ),
      );
    } catch (e) {
      debugPrint('NabyAudioHandler._broadcastState failed: $e');
    }
  }

  @override
  Future<void> play() => PlayerService.instance.playFromSystem();

  @override
  Future<void> pause() => PlayerService.instance.pauseFromSystem();

  @override
  Future<void> stop() async {
    await PlayerService.instance.stopFromSystem();
    await super.stop();
  }

  @override
  Future<void> seek(Duration position) => PlayerService.instance.seek(position);

  @override
  Future<void> skipToNext() => PlayerService.instance.next();

  @override
  Future<void> skipToPrevious() => PlayerService.instance.previous();

  @override
  Future<void> fastForward() =>
      PlayerService.instance.seekBy(const Duration(seconds: 10));

  @override
  Future<void> rewind() =>
      PlayerService.instance.seekBy(const Duration(seconds: -10));

  @override
  Future<void> setRepeatMode(AudioServiceRepeatMode repeatMode) async {
    PlayerService.instance.setRepeatMode(
      switch (repeatMode) {
        AudioServiceRepeatMode.none => NabyRepeatMode.off,
        AudioServiceRepeatMode.one => NabyRepeatMode.one,
        AudioServiceRepeatMode.all ||
        AudioServiceRepeatMode.group => NabyRepeatMode.all,
      },
    );
  }

  @override
  Future<dynamic> customAction(String name, [Map<String, dynamic>? extras]) async {
    switch (name) {
      case 'cycle_repeat':
        PlayerService.instance.cycleRepeat();
        return null;
      case 'forward_10':
        await PlayerService.instance.seekBy(const Duration(seconds: 10));
        return null;
      default:
        return super.customAction(name, extras);
    }
  }

  @override
  Future<void> onTaskRemoved() async {
    await stop();
  }

  void dispose() {
    PlayerService.instance.removeListener(_broadcastState);
    unawaited(_playbackSub?.cancel());
    unawaited(_playerStateSub?.cancel());
  }
}
