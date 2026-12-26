import 'dart:ui';
import 'package:cached_network_image/cached_network_image.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import '../models/track.dart';
import '../services/library_service.dart';
import '../services/player_service.dart';
import 'playlist_sheets.dart';
import 'theme.dart';

class NowPlayingSheet extends StatefulWidget {
  const NowPlayingSheet({super.key});

  @override
  State<NowPlayingSheet> createState() => _NowPlayingSheetState();
}

class _NowPlayingSheetState extends State<NowPlayingSheet> {
  int _mode = 0; // 0: Player, 1: Lyrics, 2: Queue
  double? _dragValue;

  final ScrollController _lyricsScroll = ScrollController();
  String? _lyricsTrackId;
  int _lastScrolledIdx = -1;
  List<GlobalKey> _lineKeys = [];
  DateTime _lastUserScroll = DateTime.fromMillisecondsSinceEpoch(0);

  @override
  void dispose() {
    _lyricsScroll.dispose();
    super.dispose();
  }

  void _syncLyricScroll(String videoId, int activeIdx, int lineCount) {
    if (_lyricsTrackId != videoId || _lineKeys.length != lineCount) {
      _lyricsTrackId = videoId;
      _lastScrolledIdx = -1;
      _lineKeys = List.generate(lineCount, (_) => GlobalKey());
    }
    if (activeIdx < 0 || activeIdx >= _lineKeys.length) return;
    if (activeIdx == _lastScrolledIdx) return;

    if (DateTime.now().difference(_lastUserScroll).inSeconds < 3) return;

    _lastScrolledIdx = activeIdx;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!mounted || _mode != 1) return;
      final ctx = _lineKeys[activeIdx].currentContext;
      if (ctx != null) {
        Scrollable.ensureVisible(
          ctx,
          alignment: 0.35,
          duration: const Duration(milliseconds: 350),
          curve: Curves.easeOutCubic,
        );
      }
    });
  }

  void _showSleepTimerSheet(BuildContext context, PlayerService player, Color accent) {
    showModalBottomSheet<void>(
      context: context,
      backgroundColor: const Color(0xFF1F1F24),
      shape: const RoundedRectangleBorder(
        borderRadius: BorderRadius.vertical(top: Radius.circular(22)),
      ),
      builder: (ctx) {
        final rem = player.sleepRemaining;
        return SafeArea(
          child: Padding(
            padding: const EdgeInsets.fromLTRB(16, 14, 16, 16),
            child: Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Row(
                  children: [
                    Icon(Icons.bedtime_rounded, color: accent),
                    const SizedBox(width: 10),
                    const Text(
                      'Sleep Timer',
                      style: TextStyle(fontSize: 18, fontWeight: FontWeight.w700),
                    ),
                    const Spacer(),
                    if (player.hasSleepTimer)
                      TextButton(
                        onPressed: () {
                          player.setSleepTimer(null);
                          Navigator.of(ctx).pop();
                        },
                        child: Text('Turn off', style: TextStyle(color: accent)),
                      ),
                  ],
                ),
                if (rem != null)
                  Padding(
                    padding: const EdgeInsets.only(top: 2, bottom: 8),
                    child: Text(
                      'Stops in ${(rem.inMinutes + 1)} min',
                      style: TextStyle(color: accent, fontSize: 13),
                    ),
                  )
                else if (player.sleepEndOfTrack)
                  Padding(
                    padding: const EdgeInsets.only(top: 2, bottom: 8),
                    child: Text(
                      'Stops at end of current song',
                      style: TextStyle(color: accent, fontSize: 13),
                    ),
                  ),
                const SizedBox(height: 6),
                for (final mins in [15, 30, 45, 60])
                  ListTile(
                    dense: true,
                    shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(10)),
                    title: Text('$mins minutes'),
                    onTap: () {
                      player.setSleepTimer(Duration(minutes: mins));
                      Navigator.of(ctx).pop();
                    },
                  ),
                ListTile(
                  dense: true,
                  shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(10)),
                  title: const Text('End of current track'),
                  trailing: player.sleepEndOfTrack
                      ? Icon(Icons.check_rounded, color: accent)
                      : null,
                  onTap: () {
                    player.setSleepEndOfTrack(!player.sleepEndOfTrack);
                    Navigator.of(ctx).pop();
                  },
                ),
              ],
            ),
          ),
        );
      },
    );
  }

  @override
  Widget build(BuildContext context) {
    final player = PlayerService.instance;
    final lib = LibraryService.instance;

    return ListenableBuilder(
      listenable: Listenable.merge([player, lib]),
      builder: (context, _) {
        final track = player.currentTrack;
        if (track == null) {
          return const SizedBox.shrink();
        }
        final accent = lib.accentColor;
        final ambient = lib.ambientColor;
        final sleepRem = player.sleepRemaining;

        return ClipRRect(
          borderRadius: const BorderRadius.vertical(top: Radius.circular(24)),
          child: Stack(
            fit: StackFit.expand,
            children: [
              // Desktop-style ambient blurred artwork backdrop
              Positioned.fill(
                child: AnimatedSwitcher(
                  duration: const Duration(milliseconds: 600),
                  child: ImageFiltered(
                    key: ValueKey('bg_${track.videoId}'),
                    imageFilter: ImageFilter.blur(sigmaX: 48, sigmaY: 48),
                    child: CachedNetworkImage(
                      imageUrl: track.sizedThumbnail(300),
                      fit: BoxFit.cover,
                      width: double.infinity,
                      height: double.infinity,
                      errorWidget: (_, _, _) => Container(color: NabyColors.bg),
                    ),
                  ),
                ),
              ),
              // Dark atmospheric scrim for high readability
              Positioned.fill(
                child: DecoratedBox(
                  decoration: BoxDecoration(
                    gradient: LinearGradient(
                      begin: Alignment.topCenter,
                      end: Alignment.bottomCenter,
                      stops: const [0.0, 0.48, 1.0],
                      colors: [
                        Colors.black.withValues(alpha: 0.48),
                        const Color(0xFF141418).withValues(alpha: 0.72),
                        const Color(0xFF0E0E12).withValues(alpha: 0.92),
                      ],
                    ),
                  ),
                ),
              ),
              // Subtle ambient color tint glow at top
              Positioned.fill(
                child: DecoratedBox(
                  decoration: BoxDecoration(
                    gradient: RadialGradient(
                      center: const Alignment(0.0, -0.55),
                      radius: 1.15,
                      colors: [
                        ambient.withValues(alpha: 0.16),
                        Colors.transparent,
                      ],
                    ),
                  ),
                ),
              ),
              SafeArea(
                top: false,
                child: Column(
                  children: [
                    const SizedBox(height: 10),
                    Container(
                      width: 38,
                      height: 4,
                      decoration: BoxDecoration(
                        color: Colors.white.withValues(alpha: 0.28),
                        borderRadius: BorderRadius.circular(999),
                      ),
                    ),
                    const SizedBox(height: 6),
                    // Frosted desktop-style header bar
                    Padding(
                      padding: const EdgeInsets.symmetric(horizontal: 10),
                      child: Row(
                        children: [
                          _GlassIconButton(
                            icon: Icons.keyboard_arrow_down_rounded,
                            iconSize: 26,
                            onTap: () => Navigator.of(context).pop(),
                          ),
                          const SizedBox(width: 10),
                          Expanded(
                            child: _GlassTabSwitcher(
                              selectedIndex: _mode,
                              accent: accent,
                              onChanged: (idx) {
                                HapticFeedback.selectionClick();
                                setState(() {
                                  _mode = idx;
                                  if (_mode == 1) _lastScrolledIdx = -1;
                                });
                              },
                            ),
                          ),
                          const SizedBox(width: 10),
                          _GlassIconButton(
                            icon: player.hasSleepTimer
                                ? Icons.bedtime_rounded
                                : Icons.bedtime_outlined,
                            iconColor: player.hasSleepTimer ? accent : Colors.white,
                            tooltip: 'Sleep Timer',
                            badgeText: player.hasSleepTimer
                                ? (player.sleepEndOfTrack
                                    ? '1'
                                    : '${(sleepRem?.inMinutes ?? 0) + 1}m')
                                : null,
                            badgeColor: accent,
                            onTap: () => _showSleepTimerSheet(context, player, accent),
                          ),
                        ],
                      ),
                    ),
                    const SizedBox(height: 6),
                    Expanded(
                      child: switch (_mode) {
                        0 => _buildPlayer(context, track, player, lib, accent, ambient),
                        1 => _buildLyrics(track.videoId, player, lib, accent),
                        _ => _buildQueue(player, accent),
                      },
                    ),
                  ],
                ),
              ),
            ],
          ),
        );
      },
    );
  }

  Widget _buildPlayer(
    BuildContext context,
    Track track,
    PlayerService player,
    LibraryService lib,
    Color accent,
    Color ambient,
  ) {
    final liked = lib.isLiked(track.videoId);

    return Padding(
      padding: const EdgeInsets.fromLTRB(22, 6, 22, 14),
      child: Column(
        children: [
          Flexible(
            child: Center(
              child: GestureDetector(
                onHorizontalDragEnd: (details) {
                  final v = details.primaryVelocity ?? 0;
                  if (v < -300) {
                    HapticFeedback.lightImpact();
                    player.next();
                  } else if (v > 300) {
                    HapticFeedback.lightImpact();
                    player.previous();
                  }
                },
                child: ConstrainedBox(
                  constraints: const BoxConstraints(maxHeight: 330, maxWidth: 330),
                  child: AnimatedSwitcher(
                    duration: const Duration(milliseconds: 300),
                    child: Container(
                      key: ValueKey(track.videoId),
                      decoration: BoxDecoration(
                        borderRadius: BorderRadius.circular(22),
                        border: Border.all(
                          color: Colors.white.withValues(alpha: 0.14),
                          width: 1,
                        ),
                        boxShadow: [
                          BoxShadow(
                            color: ambient.withValues(alpha: 0.25),
                            blurRadius: 34,
                            spreadRadius: -4,
                            offset: const Offset(0, 14),
                          ),
                          BoxShadow(
                            color: Colors.black.withValues(alpha: 0.55),
                            blurRadius: 24,
                            offset: const Offset(0, 12),
                          ),
                        ],
                      ),
                      child: ClipRRect(
                        borderRadius: BorderRadius.circular(21),
                        child: AspectRatio(
                          aspectRatio: 1,
                          child: CachedNetworkImage(
                            imageUrl: track.sizedThumbnail(544),
                            fit: BoxFit.cover,
                            errorWidget: (_, _, _) => Container(
                              color: NabyColors.card,
                              child: const Icon(Icons.music_note_rounded, size: 72),
                            ),
                          ),
                        ),
                      ),
                    ),
                  ),
                ),
              ),
            ),
          ),
          const SizedBox(height: 20),
          Row(
            children: [
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(
                      track.title,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: const TextStyle(
                        fontSize: 22,
                        fontWeight: FontWeight.w800,
                        letterSpacing: -0.4,
                        color: Colors.white,
                      ),
                    ),
                    const SizedBox(height: 4),
                    Row(
                      children: [
                        Flexible(
                          child: Text(
                            track.artist,
                            maxLines: 1,
                            overflow: TextOverflow.ellipsis,
                            style: TextStyle(
                              fontSize: 15,
                              fontWeight: FontWeight.w500,
                              color: Colors.white.withValues(alpha: 0.78),
                            ),
                          ),
                        ),
                        if (player.isRecovering) ...[
                          const SizedBox(width: 8),
                          Text(
                            '• Reconnecting…',
                            style: TextStyle(
                              fontSize: 12.5,
                              color: accent,
                              fontWeight: FontWeight.w600,
                            ),
                          ),
                        ] else if (player.isBuffering && !player.isLoading) ...[
                          const SizedBox(width: 8),
                          Text(
                            '• Buffering…',
                            style: TextStyle(
                              fontSize: 12.5,
                              color: accent,
                              fontWeight: FontWeight.w600,
                            ),
                          ),
                        ] else if (player.losslessInfo != null) ...[
                          const SizedBox(width: 8),
                          Container(
                            padding: const EdgeInsets.symmetric(horizontal: 7, vertical: 2),
                            decoration: BoxDecoration(
                              color: accent.withValues(alpha: 0.14),
                              borderRadius: BorderRadius.circular(6),
                              border: Border.all(
                                color: accent.withValues(alpha: 0.75),
                                width: 1,
                              ),
                            ),
                            child: Text(
                              player.losslessInfo!.badgeLabel,
                              style: TextStyle(
                                fontSize: 11,
                                fontWeight: FontWeight.w600,
                                color: accent,
                              ),
                            ),
                          ),
                        ],
                      ],
                    ),
                  ],
                ),
              ),
              _GlassIconButton(
                icon: Icons.playlist_add_rounded,
                iconColor: Colors.white.withValues(alpha: 0.85),
                tooltip: 'Add to playlist',
                onTap: () {
                  HapticFeedback.selectionClick();
                  showAddToPlaylistSheet(context, track);
                },
              ),
              const SizedBox(width: 8),
              _GlassIconButton(
                icon: liked ? Icons.favorite_rounded : Icons.favorite_border_rounded,
                iconColor: liked ? accent : Colors.white.withValues(alpha: 0.85),
                onTap: () {
                  HapticFeedback.selectionClick();
                  lib.toggleLike(track);
                },
              ),
            ],
          ),
          if (player.error != null) ...[
            const SizedBox(height: 10),
            Container(
              padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 8),
              decoration: BoxDecoration(
                color: Colors.redAccent.withValues(alpha: 0.16),
                borderRadius: BorderRadius.circular(12),
                border: Border.all(color: Colors.redAccent.withValues(alpha: 0.35)),
              ),
              child: Row(
                children: [
                  const Icon(Icons.error_outline_rounded, size: 18, color: Colors.redAccent),
                  const SizedBox(width: 8),
                  Expanded(
                    child: Text(
                      player.error!,
                      maxLines: 2,
                      overflow: TextOverflow.ellipsis,
                      style: const TextStyle(color: Colors.redAccent, fontSize: 12.5),
                    ),
                  ),
                  TextButton(
                    onPressed: player.togglePlay,
                    child: const Text('Retry'),
                  ),
                ],
              ),
            ),
          ],
          const SizedBox(height: 12),
          ValueListenableBuilder<Duration>(
            valueListenable: player.positionNotifier,
            builder: (context, pos, _) {
              return ValueListenableBuilder<Duration>(
                valueListenable: player.bufferedNotifier,
                builder: (context, buf, _) {
                  final totalMs = player.duration.inMilliseconds.toDouble();
                  final currentMs = (_dragValue ?? pos.inMilliseconds.toDouble())
                      .clamp(0.0, totalMs > 0 ? totalMs : 1.0);
                  final bufferedMs = buf.inMilliseconds
                      .toDouble()
                      .clamp(0.0, totalMs > 0 ? totalMs : 1.0);

                  return Column(
                    children: [
                      SliderTheme(
                        data: SliderTheme.of(context).copyWith(
                          thumbShape: const RoundSliderThumbShape(enabledThumbRadius: 6),
                          overlayShape: const RoundSliderOverlayShape(overlayRadius: 14),
                          trackHeight: 4,
                        ),
                        child: Slider(
                          activeColor: accent,
                          secondaryActiveColor: Colors.white.withValues(alpha: 0.30),
                          inactiveColor: Colors.white.withValues(alpha: 0.14),
                          value: totalMs > 0 ? currentMs : 0.0,
                          secondaryTrackValue: totalMs > 0 ? bufferedMs : null,
                          max: totalMs > 0 ? totalMs : 1.0,
                          onChanged: totalMs > 0 ? (v) => setState(() => _dragValue = v) : null,
                          onChangeEnd: totalMs > 0
                              ? (v) async {
                                  setState(() => _dragValue = null);
                                  await player.seek(Duration(milliseconds: v.round()));
                                }
                              : null,
                        ),
                      ),
                      Padding(
                        padding: const EdgeInsets.symmetric(horizontal: 6),
                        child: Row(
                          mainAxisAlignment: MainAxisAlignment.spaceBetween,
                          children: [
                            Text(
                              formatDuration(Duration(milliseconds: currentMs.round())),
                              style: TextStyle(
                                fontSize: 12,
                                fontFeatures: const [FontFeature.tabularFigures()],
                                color: Colors.white.withValues(alpha: 0.72),
                              ),
                            ),
                            Text(
                              formatDuration(player.duration),
                              style: TextStyle(
                                fontSize: 12,
                                fontFeatures: const [FontFeature.tabularFigures()],
                                color: Colors.white.withValues(alpha: 0.72),
                              ),
                            ),
                          ],
                        ),
                      ),
                    ],
                  );
                },
              );
            },
          ),
          const SizedBox(height: 14),
          // Frosted glass transport dock inspired by NabyTune desktop
          Container(
            padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 10),
            decoration: BoxDecoration(
              color: Colors.white.withValues(alpha: 0.07),
              borderRadius: BorderRadius.circular(28),
              border: Border.all(color: Colors.white.withValues(alpha: 0.10)),
            ),
            child: Row(
              mainAxisAlignment: MainAxisAlignment.spaceEvenly,
              children: [
                IconButton(
                  icon: Icon(
                    Icons.shuffle_rounded,
                    size: 22,
                    color: player.shuffle ? accent : Colors.white.withValues(alpha: 0.72),
                  ),
                  onPressed: () {
                    HapticFeedback.selectionClick();
                    player.toggleShuffle();
                  },
                ),
                IconButton(
                  iconSize: 34,
                  color: Colors.white,
                  icon: const Icon(Icons.skip_previous_rounded),
                  onPressed: () {
                    HapticFeedback.lightImpact();
                    player.previous();
                  },
                ),
                Container(
                  width: 64,
                  height: 64,
                  decoration: BoxDecoration(
                    color: accent,
                    shape: BoxShape.circle,
                    boxShadow: [
                      BoxShadow(
                        color: accent.withValues(alpha: 0.42),
                        blurRadius: 20,
                        offset: const Offset(0, 6),
                      ),
                    ],
                  ),
                  child: (player.isLoading || player.isRecovering)
                      ? Center(
                          child: SizedBox(
                            width: 24,
                            height: 24,
                            child: CircularProgressIndicator(
                              strokeWidth: 2.6,
                              color: onAccentColor(accent),
                            ),
                          ),
                        )
                      : IconButton(
                          iconSize: 34,
                          color: onAccentColor(accent),
                          icon: Icon(
                            player.error != null
                                ? Icons.refresh_rounded
                                : player.isPlaying
                                    ? Icons.pause_rounded
                                    : Icons.play_arrow_rounded,
                          ),
                          onPressed: () {
                            HapticFeedback.selectionClick();
                            player.togglePlay();
                          },
                        ),
                ),
                IconButton(
                  iconSize: 34,
                  color: Colors.white,
                  icon: const Icon(Icons.skip_next_rounded),
                  onPressed: () {
                    HapticFeedback.lightImpact();
                    player.next();
                  },
                ),
                IconButton(
                  icon: Icon(
                    player.repeat == NabyRepeatMode.one
                        ? Icons.repeat_one_rounded
                        : Icons.repeat_rounded,
                    size: 22,
                    color: player.repeat != NabyRepeatMode.off
                        ? accent
                        : Colors.white.withValues(alpha: 0.72),
                  ),
                  onPressed: () {
                    HapticFeedback.selectionClick();
                    player.cycleRepeat();
                  },
                ),
              ],
            ),
          ),
          const SizedBox(height: 6),
        ],
      ),
    );
  }

  Widget _buildLyrics(
    String videoId,
    PlayerService player,
    LibraryService lib,
    Color accent,
  ) {
    if (player.lyricsLoading) {
      return Center(child: CircularProgressIndicator(color: accent));
    }
    final data = player.lyrics;
    if (data == null || data.lines.isEmpty) {
      return Center(
        child: Container(
          margin: const EdgeInsets.symmetric(horizontal: 28),
          padding: const EdgeInsets.all(24),
          decoration: BoxDecoration(
            color: Colors.white.withValues(alpha: 0.06),
            borderRadius: BorderRadius.circular(20),
            border: Border.all(color: Colors.white.withValues(alpha: 0.10)),
          ),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            children: [
              Icon(Icons.music_note_rounded, size: 44, color: accent.withValues(alpha: 0.8)),
              const SizedBox(height: 12),
              const Text(
                'Instrumental or no lyrics',
                style: TextStyle(fontSize: 16, fontWeight: FontWeight.w700),
              ),
              const SizedBox(height: 6),
              Text(
                'No verified lyrics matched this track.',
                textAlign: TextAlign.center,
                style: TextStyle(
                  fontSize: 13,
                  color: Colors.white.withValues(alpha: 0.68),
                ),
              ),
            ],
          ),
        ),
      );
    }

    if (_lineKeys.length != data.lines.length || _lyricsTrackId != videoId) {
      _lyricsTrackId = videoId;
      _lastScrolledIdx = -1;
      _lineKeys = List.generate(data.lines.length, (_) => GlobalKey());
    }

    final offsetMs = player.lyricsOffset.inMilliseconds;
    final offsetSecStr = (offsetMs / 1000).toStringAsFixed(1);

    return Column(
      children: [
        if (data.synced)
          Padding(
            padding: const EdgeInsets.fromLTRB(16, 4, 16, 4),
            child: Container(
              padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 4),
              decoration: BoxDecoration(
                color: Colors.white.withValues(alpha: 0.06),
                borderRadius: BorderRadius.circular(999),
                border: Border.all(color: Colors.white.withValues(alpha: 0.10)),
              ),
              child: Row(
                children: [
                  Text(
                    '${data.source} • Synced',
                    style: TextStyle(
                      fontSize: 12,
                      color: Colors.white.withValues(alpha: 0.68),
                    ),
                  ),
                  const Spacer(),
                  IconButton(
                    visualDensity: VisualDensity.compact,
                    tooltip: 'Lyrics earlier (-0.5s)',
                    icon: const Icon(Icons.remove_circle_outline_rounded, size: 18),
                    onPressed: () =>
                        player.adjustLyricsOffset(const Duration(milliseconds: -500)),
                  ),
                  GestureDetector(
                    onTap: player.resetLyricsOffset,
                    child: Text(
                      '${offsetMs > 0 ? '+' : ''}${offsetSecStr}s',
                      style: TextStyle(
                        fontSize: 12,
                        fontWeight: FontWeight.w700,
                        color: offsetMs != 0 ? accent : Colors.white.withValues(alpha: 0.8),
                      ),
                    ),
                  ),
                  IconButton(
                    visualDensity: VisualDensity.compact,
                    tooltip: 'Lyrics later (+0.5s)',
                    icon: const Icon(Icons.add_circle_outline_rounded, size: 18),
                    onPressed: () =>
                        player.adjustLyricsOffset(const Duration(milliseconds: 500)),
                  ),
                ],
              ),
            ),
          ),
        Expanded(
          child: NotificationListener<UserScrollNotification>(
            onNotification: (n) {
              _lastUserScroll = DateTime.now();
              return false;
            },
            child: ValueListenableBuilder<Duration>(
              valueListenable: player.positionNotifier,
              builder: (context, posValue, _) {
                var activeIdx = -1;
                if (data.synced) {
                  final pos = posValue +
                      const Duration(milliseconds: 250) -
                      player.lyricsOffset;
                  for (var i = 0; i < data.lines.length; i++) {
                    if (data.lines[i].time <= pos) {
                      activeIdx = i;
                    } else {
                      break;
                    }
                  }
                  _syncLyricScroll(videoId, activeIdx, data.lines.length);
                }

                return SingleChildScrollView(
                  controller: _lyricsScroll,
                  padding: const EdgeInsets.fromLTRB(20, 10, 20, 40),
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    children: [
                      ...List.generate(data.lines.length, (index) {
                        final line = data.lines[index];
                        final isActive = index == activeIdx;
                        final romaji = lib.showRomaji ? line.romaji : null;

                        return InkWell(
                          key: _lineKeys[index],
                          borderRadius: BorderRadius.circular(14),
                          onTap: data.synced
                              ? () {
                                  _lastUserScroll = DateTime.fromMillisecondsSinceEpoch(0);
                                  player.seek(line.time);
                                }
                              : null,
                          child: AnimatedContainer(
                            duration: const Duration(milliseconds: 220),
                            padding: const EdgeInsets.symmetric(vertical: 11, horizontal: 12),
                            decoration: BoxDecoration(
                              color: isActive
                                  ? Colors.white.withValues(alpha: 0.07)
                                  : Colors.transparent,
                              borderRadius: BorderRadius.circular(14),
                            ),
                            child: Column(
                              crossAxisAlignment: CrossAxisAlignment.start,
                              children: [
                                AnimatedDefaultTextStyle(
                                  duration: const Duration(milliseconds: 200),
                                  style: TextStyle(
                                    fontSize: isActive ? 23 : 18,
                                    fontWeight: isActive ? FontWeight.w800 : FontWeight.w600,
                                    height: 1.25,
                                    color: isActive
                                        ? accent
                                        : (!data.synced || index < activeIdx)
                                            ? Colors.white.withValues(alpha: 0.50)
                                            : Colors.white.withValues(alpha: 0.85),
                                    shadows: isActive
                                        ? [
                                            Shadow(
                                              color: accent.withValues(alpha: 0.45),
                                              blurRadius: 14,
                                            ),
                                          ]
                                        : null,
                                  ),
                                  child: Text(line.text),
                                ),
                                if (romaji != null && romaji.isNotEmpty) ...[
                                  const SizedBox(height: 4),
                                  Text(
                                    romaji,
                                    style: TextStyle(
                                      fontSize: 13.5,
                                      fontWeight:
                                          isActive ? FontWeight.w600 : FontWeight.w400,
                                      color: isActive
                                          ? Colors.white.withValues(alpha: 0.90)
                                          : Colors.white.withValues(alpha: 0.46),
                                    ),
                                  ),
                                ],
                              ],
                            ),
                          ),
                        );
                      }),
                      Padding(
                        padding: const EdgeInsets.only(top: 18, left: 12),
                        child: Text(
                          '${data.synced ? 'Synced' : 'Plain'} lyrics • ${data.source}',
                          style: TextStyle(
                            fontSize: 12,
                            color: Colors.white.withValues(alpha: 0.45),
                          ),
                        ),
                      ),
                    ],
                  ),
                );
              },
            ),
          ),
        ),
      ],
    );
  }

  Widget _buildQueue(PlayerService player, Color accent) {
    final queue = player.queue;
    if (queue.isEmpty) {
      return const Center(
        child: Text('Queue is empty', style: TextStyle(color: NabyColors.textSecondary)),
      );
    }

    return Column(
      children: [
        Padding(
          padding: const EdgeInsets.fromLTRB(16, 4, 12, 4),
          child: Row(
            children: [
              Text(
                'Up Next (${queue.length})',
                style: TextStyle(
                  fontSize: 14,
                  fontWeight: FontWeight.w700,
                  color: Colors.white.withValues(alpha: 0.78),
                ),
              ),
              const Spacer(),
              Tooltip(
                message: 'Autoplay similar songs when queue ends',
                child: InkWell(
                  borderRadius: BorderRadius.circular(999),
                  onTap: () {
                    HapticFeedback.selectionClick();
                    final lib = LibraryService.instance;
                    lib.setAutoPlay(!lib.autoPlay);
                  },
                  child: Container(
                    padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 5),
                    decoration: BoxDecoration(
                      color: LibraryService.instance.autoPlay
                          ? accent.withValues(alpha: 0.18)
                          : Colors.white.withValues(alpha: 0.06),
                      borderRadius: BorderRadius.circular(999),
                      border: Border.all(
                        color: LibraryService.instance.autoPlay
                            ? accent.withValues(alpha: 0.5)
                            : Colors.white.withValues(alpha: 0.12),
                      ),
                    ),
                    child: Row(
                      mainAxisSize: MainAxisSize.min,
                      children: [
                        Icon(
                          Icons.all_inclusive_rounded,
                          size: 15,
                          color: LibraryService.instance.autoPlay
                              ? accent
                              : Colors.white.withValues(alpha: 0.6),
                        ),
                        const SizedBox(width: 5),
                        Text(
                          'Autoplay',
                          style: TextStyle(
                            fontSize: 12,
                            fontWeight: FontWeight.w600,
                            color: LibraryService.instance.autoPlay
                                ? accent
                                : Colors.white.withValues(alpha: 0.6),
                          ),
                        ),
                      ],
                    ),
                  ),
                ),
              ),
              const SizedBox(width: 4),
              if (queue.length > 1)
                TextButton.icon(
                  onPressed: player.clearUpcomingQueue,
                  icon: const Icon(Icons.clear_all_rounded, size: 18),
                  label: const Text('Clear'),
                  style: TextButton.styleFrom(foregroundColor: accent),
                ),
            ],
          ),
        ),
        Expanded(
          child: ReorderableListView.builder(
            padding: const EdgeInsets.fromLTRB(12, 0, 12, 24),
            itemCount: queue.length,
            onReorderItem: (oldIndex, newIndex) {
              final rawNew = newIndex > oldIndex ? newIndex + 1 : newIndex;
              player.reorderQueue(oldIndex, rawNew);
            },
            itemBuilder: (context, index) {
              final track = queue[index];
              final uid = player.queueItemIdAt(index);
              final active = index == player.currentIndex;

              final tile = Container(
                margin: const EdgeInsets.symmetric(vertical: 3),
                decoration: BoxDecoration(
                  color: active
                      ? Colors.white.withValues(alpha: 0.10)
                      : Colors.white.withValues(alpha: 0.04),
                  borderRadius: BorderRadius.circular(14),
                  border: Border.all(
                    color: active
                        ? accent.withValues(alpha: 0.45)
                        : Colors.white.withValues(alpha: 0.06),
                  ),
                ),
                child: ListTile(
                  dense: true,
                  contentPadding: const EdgeInsets.symmetric(horizontal: 10, vertical: 2),
                  onTap: () => player.playAtIndex(index),
                  leading: ClipRRect(
                    borderRadius: BorderRadius.circular(8),
                    child: SizedBox(
                      width: 44,
                      height: 44,
                      child: CachedNetworkImage(
                        imageUrl: track.sizedThumbnail(120),
                        fit: BoxFit.cover,
                        errorWidget: (_, _, _) => Container(
                          color: NabyColors.card,
                          child: const Icon(Icons.music_note_rounded, size: 20),
                        ),
                      ),
                    ),
                  ),
                  title: Text(
                    track.title,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: TextStyle(
                      color: active ? accent : Colors.white,
                      fontWeight: active ? FontWeight.w700 : FontWeight.w500,
                    ),
                  ),
                  subtitle: Text(
                    track.artist,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: TextStyle(
                      color: Colors.white.withValues(alpha: 0.65),
                      fontSize: 12.5,
                    ),
                  ),
                  trailing: Row(
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      if (active)
                        Padding(
                          padding: const EdgeInsets.only(right: 8),
                          child: Icon(Icons.graphic_eq_rounded, color: accent, size: 20),
                        ),
                      Icon(
                        Icons.drag_handle_rounded,
                        color: Colors.white.withValues(alpha: 0.45),
                      ),
                    ],
                  ),
                ),
              );

              if (active) {
                return KeyedSubtree(key: ValueKey('q_$uid'), child: tile);
              }

              return Dismissible(
                key: ValueKey('q_$uid'),
                direction: DismissDirection.endToStart,
                background: Container(
                  margin: const EdgeInsets.symmetric(vertical: 3),
                  decoration: BoxDecoration(
                    color: Colors.redAccent.withValues(alpha: 0.25),
                    borderRadius: BorderRadius.circular(14),
                  ),
                  alignment: Alignment.centerRight,
                  padding: const EdgeInsets.only(right: 20),
                  child: const Icon(Icons.delete_outline_rounded, color: Colors.redAccent),
                ),
                onDismissed: (_) => player.removeFromQueue(index),
                child: tile,
              );
            },
          ),
        ),
      ],
    );
  }
}

class _GlassTabSwitcher extends StatelessWidget {
  const _GlassTabSwitcher({
    required this.selectedIndex,
    required this.accent,
    required this.onChanged,
  });

  final int selectedIndex;
  final Color accent;
  final ValueChanged<int> onChanged;

  static const _labels = ['Player', 'Lyrics', 'Queue'];

  @override
  Widget build(BuildContext context) {
    return Container(
      height: 40,
      padding: const EdgeInsets.all(3),
      decoration: BoxDecoration(
        color: Colors.white.withValues(alpha: 0.08),
        borderRadius: BorderRadius.circular(999),
        border: Border.all(color: Colors.white.withValues(alpha: 0.12)),
      ),
      child: Row(
        children: List.generate(_labels.length, (i) {
          final active = i == selectedIndex;
          return Expanded(
            child: GestureDetector(
              behavior: HitTestBehavior.opaque,
              onTap: () => onChanged(i),
              child: AnimatedContainer(
                duration: const Duration(milliseconds: 220),
                curve: Curves.easeOutCubic,
                alignment: Alignment.center,
                decoration: BoxDecoration(
                  color: active ? accent : Colors.transparent,
                  borderRadius: BorderRadius.circular(999),
                ),
                child: Text(
                  _labels[i],
                  style: TextStyle(
                    fontSize: 13,
                    fontWeight: active ? FontWeight.w700 : FontWeight.w600,
                    color: active
                        ? onAccentColor(accent)
                        : Colors.white.withValues(alpha: 0.78),
                  ),
                ),
              ),
            ),
          );
        }),
      ),
    );
  }
}

class _GlassIconButton extends StatelessWidget {
  const _GlassIconButton({
    required this.icon,
    required this.onTap,
    this.iconSize = 22,
    this.iconColor = Colors.white,
    this.tooltip,
    this.badgeText,
    this.badgeColor,
  });

  final IconData icon;
  final VoidCallback onTap;
  final double iconSize;
  final Color iconColor;
  final String? tooltip;
  final String? badgeText;
  final Color? badgeColor;

  @override
  Widget build(BuildContext context) {
    final btn = Material(
      color: Colors.white.withValues(alpha: 0.08),
      shape: CircleBorder(
        side: BorderSide(color: Colors.white.withValues(alpha: 0.12)),
      ),
      child: InkWell(
        customBorder: const CircleBorder(),
        onTap: onTap,
        child: SizedBox(
          width: 40,
          height: 40,
          child: Center(
            child: badgeText != null && badgeColor != null
                ? Badge(
                    backgroundColor: badgeColor,
                    textColor: onAccentColor(badgeColor!),
                    label: Text(
                      badgeText!,
                      style: const TextStyle(fontSize: 9.5, fontWeight: FontWeight.w700),
                    ),
                    child: Icon(icon, size: iconSize, color: iconColor),
                  )
                : Icon(icon, size: iconSize, color: iconColor),
          ),
        ),
      ),
    );
    return tooltip != null ? Tooltip(message: tooltip!, child: btn) : btn;
  }
}
