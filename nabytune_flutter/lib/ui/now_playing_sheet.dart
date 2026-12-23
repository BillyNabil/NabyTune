import 'package:cached_network_image/cached_network_image.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import '../models/track.dart';
import '../services/library_service.dart';
import '../services/player_service.dart';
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
      backgroundColor: NabyColors.surface,
      shape: const RoundedRectangleBorder(
        borderRadius: BorderRadius.vertical(top: Radius.circular(20)),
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
                    title: Text('$mins minutes'),
                    onTap: () {
                      player.setSleepTimer(Duration(minutes: mins));
                      Navigator.of(ctx).pop();
                    },
                  ),
                ListTile(
                  dense: true,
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

        return AnimatedContainer(
          duration: const Duration(milliseconds: 500),
          decoration: BoxDecoration(
            gradient: LinearGradient(
              begin: Alignment.topCenter,
              end: Alignment.bottomCenter,
              stops: const [0.0, 0.55, 1.0],
              colors: [
                ambient.withValues(alpha: 0.28),
                NabyColors.bg.withValues(alpha: 0.96),
                NabyColors.bg,
              ],
            ),
          ),
          child: SafeArea(
            top: false,
            child: Column(
              children: [
                const SizedBox(height: 8),
                Container(
                  width: 38,
                  height: 4,
                  decoration: BoxDecoration(
                    color: Colors.white24,
                    borderRadius: BorderRadius.circular(999),
                  ),
                ),
                // Header bar
                Padding(
                  padding: const EdgeInsets.fromLTRB(8, 4, 8, 4),
                  child: Row(
                    children: [
                      IconButton(
                        icon: const Icon(Icons.keyboard_arrow_down_rounded, size: 30),
                        onPressed: () => Navigator.of(context).pop(),
                      ),
                      Expanded(
                        child: SegmentedButton<int>(
                          showSelectedIcon: false,
                          segments: const [
                            ButtonSegment(value: 0, label: Text('Player')),
                            ButtonSegment(value: 1, label: Text('Lyrics')),
                            ButtonSegment(value: 2, label: Text('Queue')),
                          ],
                          selected: {_mode},
                          onSelectionChanged: (s) {
                            setState(() {
                              _mode = s.first;
                              if (_mode == 1) _lastScrolledIdx = -1;
                            });
                          },
                        ),
                      ),
                      IconButton(
                        tooltip: 'Sleep Timer',
                        onPressed: () => _showSleepTimerSheet(context, player, accent),
                        icon: player.hasSleepTimer
                            ? Badge(
                                backgroundColor: accent,
                                textColor: onAccentColor(accent),
                                label: Text(
                                  player.sleepEndOfTrack
                                      ? '1'
                                      : '${(sleepRem?.inMinutes ?? 0) + 1}m',
                                  style: const TextStyle(fontSize: 10, fontWeight: FontWeight.w700),
                                ),
                                child: Icon(Icons.bedtime_rounded, color: accent),
                              )
                            : const Icon(Icons.bedtime_outlined),
                      ),
                    ],
                  ),
                ),
                Expanded(
                  child: switch (_mode) {
                    0 => _buildPlayer(context, track, player, lib, accent),
                    1 => _buildLyrics(track.videoId, player, lib, accent),
                    _ => _buildQueue(player, accent),
                  },
                ),
              ],
            ),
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
  ) {
    final totalMs = player.duration.inMilliseconds.toDouble();
    final currentMs = (_dragValue ?? player.position.inMilliseconds.toDouble())
        .clamp(0.0, totalMs > 0 ? totalMs : 1.0);
    final liked = lib.isLiked(track.videoId);

    return Padding(
      padding: const EdgeInsets.fromLTRB(24, 8, 24, 16),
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
                  constraints: const BoxConstraints(maxHeight: 320, maxWidth: 320),
                  child: AnimatedSwitcher(
                    duration: const Duration(milliseconds: 280),
                    child: ClipRRect(
                      key: ValueKey(track.videoId),
                      borderRadius: BorderRadius.circular(18),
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
          const SizedBox(height: 16),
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
                      style: const TextStyle(fontSize: 20, fontWeight: FontWeight.w700),
                    ),
                    const SizedBox(height: 4),
                    Text(
                      track.artist,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: const TextStyle(fontSize: 15, color: NabyColors.textSecondary),
                    ),
                  ],
                ),
              ),
              IconButton(
                icon: Icon(
                  liked ? Icons.favorite_rounded : Icons.favorite_border_rounded,
                  color: liked ? accent : NabyColors.textSecondary,
                ),
                onPressed: () => lib.toggleLike(track),
              ),
            ],
          ),
          if (player.error != null) ...[
            const SizedBox(height: 8),
            Text(
              player.error!,
              maxLines: 2,
              style: const TextStyle(color: Colors.redAccent, fontSize: 12.5),
            ),
          ],
          const SizedBox(height: 10),
          SliderTheme(
            data: SliderTheme.of(context).copyWith(
              thumbShape: const RoundSliderThumbShape(enabledThumbRadius: 6),
              trackHeight: 3.5,
            ),
            child: Slider(
              activeColor: accent,
              inactiveColor: Colors.white24,
              value: totalMs > 0 ? currentMs : 0.0,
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
                  style: const TextStyle(fontSize: 12, color: NabyColors.textSecondary),
                ),
                Text(
                  formatDuration(player.duration),
                  style: const TextStyle(fontSize: 12, color: NabyColors.textSecondary),
                ),
              ],
            ),
          ),
          const SizedBox(height: 12),
          Row(
            mainAxisAlignment: MainAxisAlignment.spaceBetween,
            children: [
              IconButton(
                icon: Icon(
                  Icons.shuffle_rounded,
                  color: player.shuffle ? accent : NabyColors.textSecondary,
                ),
                onPressed: player.toggleShuffle,
              ),
              IconButton(
                iconSize: 38,
                icon: const Icon(Icons.skip_previous_rounded),
                onPressed: player.previous,
              ),
              Container(
                width: 68,
                height: 68,
                decoration: BoxDecoration(color: accent, shape: BoxShape.circle),
                child: player.isLoading
                    ? Center(
                        child: SizedBox(
                          width: 26,
                          height: 26,
                          child: CircularProgressIndicator(
                            strokeWidth: 2.8,
                            color: onAccentColor(accent),
                          ),
                        ),
                      )
                    : IconButton(
                        iconSize: 36,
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
                iconSize: 38,
                icon: const Icon(Icons.skip_next_rounded),
                onPressed: player.next,
              ),
              IconButton(
                icon: Icon(
                  player.repeat == NabyRepeatMode.one
                      ? Icons.repeat_one_rounded
                      : Icons.repeat_rounded,
                  color: player.repeat != NabyRepeatMode.off ? accent : NabyColors.textSecondary,
                ),
                onPressed: player.cycleRepeat,
              ),
            ],
          ),
          const SizedBox(height: 10),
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
      return const Center(
        child: Text(
          'No lyrics available for this track',
          style: TextStyle(color: NabyColors.textSecondary),
        ),
      );
    }

    var activeIdx = -1;
    if (data.synced) {
      final pos = player.position + const Duration(milliseconds: 250);
      for (var i = 0; i < data.lines.length; i++) {
        if (data.lines[i].time <= pos) {
          activeIdx = i;
        } else {
          break;
        }
      }
      _syncLyricScroll(videoId, activeIdx, data.lines.length);
    } else if (_lineKeys.length != data.lines.length) {
      _lineKeys = List.generate(data.lines.length, (_) => GlobalKey());
    }

    return NotificationListener<UserScrollNotification>(
      onNotification: (n) {
        _lastUserScroll = DateTime.now();
        return false;
      },
      child: SingleChildScrollView(
        controller: _lyricsScroll,
        padding: const EdgeInsets.fromLTRB(20, 12, 20, 36),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            ...List.generate(data.lines.length, (index) {
            final line = data.lines[index];
            final isActive = index == activeIdx;
            final romaji = lib.showRomaji ? line.romaji : null;

            return InkWell(
              key: _lineKeys[index],
              borderRadius: BorderRadius.circular(10),
              onTap: data.synced
                  ? () {
                      _lastUserScroll = DateTime.fromMillisecondsSinceEpoch(0);
                      player.seek(line.time);
                    }
                  : null,
              child: Padding(
                padding: const EdgeInsets.symmetric(vertical: 10, horizontal: 8),
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    AnimatedDefaultTextStyle(
                      duration: const Duration(milliseconds: 200),
                      style: TextStyle(
                        fontSize: isActive ? 22 : 18,
                        fontWeight: isActive ? FontWeight.w800 : FontWeight.w600,
                        color: isActive
                            ? accent
                            : (!data.synced || index < activeIdx)
                                ? NabyColors.textSecondary
                                : NabyColors.textPrimary,
                      ),
                      child: Text(line.text),
                    ),
                    if (romaji != null && romaji.isNotEmpty) ...[
                      const SizedBox(height: 3),
                      Text(
                        romaji,
                        style: TextStyle(
                          fontSize: 13.5,
                          color: isActive
                              ? accent.withValues(alpha: 0.85)
                              : NabyColors.textTertiary,
                        ),
                      ),
                    ],
                  ],
                ),
              ),
            );
          }),
            Padding(
              padding: const EdgeInsets.only(top: 16, left: 8),
              child: Text(
                '${data.synced ? 'Synced' : 'Plain'} lyrics • ${data.source}',
                style: const TextStyle(fontSize: 12, color: NabyColors.textTertiary),
              ),
            ),
          ],
        ),
      ),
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
          padding: const EdgeInsets.fromLTRB(16, 4, 8, 4),
          child: Row(
            children: [
              Text(
                'Up Next (${queue.length})',
                style: const TextStyle(
                  fontSize: 14,
                  fontWeight: FontWeight.w700,
                  color: NabyColors.textSecondary,
                ),
              ),
              const Spacer(),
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
            padding: const EdgeInsets.only(bottom: 24),
            itemCount: queue.length,
            onReorder: player.reorderQueue,
            itemBuilder: (context, index) {
              final track = queue[index];
              final active = index == player.currentIndex;

              final tile = ListTile(
                key: ValueKey('q_${track.videoId}_$index'),
                onTap: () => player.playAtIndex(index),
                leading: ClipRRect(
                  borderRadius: BorderRadius.circular(6),
                  child: SizedBox(
                    width: 44,
                    height: 44,
                    child: CachedNetworkImage(
                      imageUrl: track.sizedThumbnail(120),
                      fit: BoxFit.cover,
                    ),
                  ),
                ),
                title: Text(
                  track.title,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: TextStyle(
                    color: active ? accent : NabyColors.textPrimary,
                    fontWeight: active ? FontWeight.w700 : FontWeight.w500,
                  ),
                ),
                subtitle: Text(
                  track.artist,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: const TextStyle(color: NabyColors.textSecondary, fontSize: 12.5),
                ),
                trailing: Row(
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    if (active)
                      Padding(
                        padding: const EdgeInsets.only(right: 8),
                        child: Icon(Icons.graphic_eq_rounded, color: accent, size: 20),
                      ),
                    const Icon(Icons.drag_handle_rounded, color: NabyColors.textTertiary),
                  ],
                ),
              );

              if (active) return tile;

              return Dismissible(
                key: ValueKey('d_${track.videoId}_$index'),
                direction: DismissDirection.endToStart,
                background: Container(
                  color: Colors.redAccent.withValues(alpha: 0.2),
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
