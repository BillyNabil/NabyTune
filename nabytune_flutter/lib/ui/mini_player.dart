import 'package:cached_network_image/cached_network_image.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import '../services/library_service.dart';
import '../services/player_service.dart';
import 'now_playing_sheet.dart';
import 'theme.dart';

class MiniPlayer extends StatelessWidget {
  const MiniPlayer({super.key});

  @override
  Widget build(BuildContext context) {
    final player = PlayerService.instance;
    final lib = LibraryService.instance;

    return ListenableBuilder(
      listenable: Listenable.merge([player, lib]),
      builder: (context, _) {
        final track = player.currentTrack;
        if (track == null) return const SizedBox.shrink();

        final accent = lib.accentColor;
        final subtitleText = player.error != null
            ? 'Error: ${player.error}'
            : player.isRecovering
                ? 'Reconnecting…'
                : (player.isBuffering && !player.isLoading)
                    ? 'Buffering…'
                    : track.artist;

        return GestureDetector(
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
          onTap: () => showModalBottomSheet(
            context: context,
            isScrollControlled: true,
            useSafeArea: true,
            backgroundColor: NabyColors.bg,
            builder: (_) => const NowPlayingSheet(),
          ),
          child: Container(
            margin: const EdgeInsets.fromLTRB(10, 0, 10, 8),
            decoration: BoxDecoration(
              color: NabyColors.dock,
              borderRadius: BorderRadius.circular(14),
              border: Border.all(color: accent.withValues(alpha: 0.28)),
              boxShadow: const [
                BoxShadow(
                  color: Colors.black54,
                  blurRadius: 16,
                  offset: Offset(0, 6),
                ),
              ],
            ),
            child: Column(
              mainAxisSize: MainAxisSize.min,
              children: [
                Padding(
                  padding: const EdgeInsets.fromLTRB(10, 8, 6, 8),
                  child: Row(
                    children: [
                      ClipRRect(
                        borderRadius: BorderRadius.circular(8),
                        child: SizedBox(
                          width: 44,
                          height: 44,
                          child: CachedNetworkImage(
                            imageUrl: track.sizedThumbnail(180),
                            fit: BoxFit.cover,
                            errorWidget: (_, _, _) => Container(
                              color: NabyColors.card,
                              child: const Icon(Icons.music_note_rounded),
                            ),
                          ),
                        ),
                      ),
                      const SizedBox(width: 12),
                      Expanded(
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: [
                            Text(
                              track.title,
                              maxLines: 1,
                              overflow: TextOverflow.ellipsis,
                              style: const TextStyle(
                                fontWeight: FontWeight.w600,
                                fontSize: 14,
                              ),
                            ),
                            Text(
                              subtitleText,
                              maxLines: 1,
                              overflow: TextOverflow.ellipsis,
                              style: TextStyle(
                                fontSize: 12,
                                color: player.error != null
                                    ? Colors.redAccent
                                    : (player.isRecovering || player.isBuffering)
                                        ? accent
                                        : NabyColors.textSecondary,
                              ),
                            ),
                          ],
                        ),
                      ),
                      if (player.isLoading || player.isRecovering)
                        Padding(
                          padding: const EdgeInsets.all(10),
                          child: SizedBox(
                            width: 22,
                            height: 22,
                            child: CircularProgressIndicator(strokeWidth: 2.4, color: accent),
                          ),
                        )
                      else
                        IconButton(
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
                      IconButton(
                        icon: const Icon(Icons.skip_next_rounded),
                        onPressed: () {
                          HapticFeedback.selectionClick();
                          player.next();
                        },
                      ),
                    ],
                  ),
                ),
                ClipRRect(
                  borderRadius: const BorderRadius.vertical(bottom: Radius.circular(14)),
                  child: ValueListenableBuilder<Duration>(
                    valueListenable: player.positionNotifier,
                    builder: (context, pos, _) {
                      final totalMs = player.duration.inMilliseconds;
                      final progress = totalMs > 0
                          ? (pos.inMilliseconds / totalMs).clamp(0.0, 1.0)
                          : 0.0;
                      return LinearProgressIndicator(
                        value: progress,
                        minHeight: 2.5,
                        backgroundColor: Colors.white12,
                        valueColor: AlwaysStoppedAnimation(accent),
                      );
                    },
                  ),
                ),
              ],
            ),
          ),
        );
      },
    );
  }
}
