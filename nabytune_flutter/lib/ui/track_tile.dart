import 'package:cached_network_image/cached_network_image.dart';
import 'package:flutter/material.dart';
import '../models/track.dart';
import '../services/library_service.dart';
import '../services/player_service.dart';
import 'theme.dart';

class TrackTile extends StatelessWidget {
  const TrackTile({
    super.key,
    required this.track,
    required this.onTap,
    this.trailing,
  });

  final Track track;
  final VoidCallback onTap;
  final Widget? trailing;

  @override
  Widget build(BuildContext context) {
    final player = PlayerService.instance;
    final lib = LibraryService.instance;

    return ListenableBuilder(
      listenable: Listenable.merge([player, lib]),
      builder: (context, _) {
        final isActive = player.currentTrack?.videoId == track.videoId;
        final accent = lib.accentColor;
        final liked = lib.isLiked(track.videoId);

        return ListTile(
          contentPadding: const EdgeInsets.symmetric(horizontal: 16, vertical: 2),
          onTap: onTap,
          leading: ClipRRect(
            borderRadius: BorderRadius.circular(8),
            child: SizedBox(
              width: 50,
              height: 50,
              child: Stack(
                fit: StackFit.expand,
                children: [
                  CachedNetworkImage(
                    imageUrl: track.sizedThumbnail(180),
                    fit: BoxFit.cover,
                    placeholder: (_, _) => Container(color: NabyColors.card),
                    errorWidget: (_, _, _) => Container(
                      color: NabyColors.card,
                      child: const Icon(Icons.music_note_rounded, color: NabyColors.textTertiary),
                    ),
                  ),
                  if (isActive)
                    Container(
                      color: Colors.black54,
                      child: Icon(
                        player.isPlaying ? Icons.graphic_eq_rounded : Icons.pause_rounded,
                        color: accent,
                      ),
                    ),
                ],
              ),
            ),
          ),
          title: Text(
            track.title,
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
            style: TextStyle(
              color: isActive ? accent : NabyColors.textPrimary,
              fontWeight: isActive ? FontWeight.w700 : FontWeight.w500,
              fontSize: 15,
            ),
          ),
          subtitle: Text(
            [
              track.artist,
              if (track.duration.isNotEmpty) track.duration,
            ].join(' • '),
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
            style: const TextStyle(color: NabyColors.textSecondary, fontSize: 13),
          ),
          trailing: trailing ??
              Row(
                mainAxisSize: MainAxisSize.min,
                children: [
                  IconButton(
                    icon: Icon(
                      liked ? Icons.favorite_rounded : Icons.favorite_border_rounded,
                      color: liked ? accent : NabyColors.textTertiary,
                      size: 20,
                    ),
                    onPressed: () => lib.toggleLike(track),
                  ),
                  IconButton(
                    icon: const Icon(Icons.playlist_add_rounded, color: NabyColors.textTertiary, size: 20),
                    tooltip: 'Add to queue',
                    onPressed: () {
                      player.addToQueue(track);
                      ScaffoldMessenger.of(context).showSnackBar(
                        SnackBar(
                          content: Text('Added "${track.title}" to queue'),
                          duration: const Duration(seconds: 2),
                        ),
                      );
                    },
                  ),
                ],
              ),
        );
      },
    );
  }
}
