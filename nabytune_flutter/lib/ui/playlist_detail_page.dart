import 'package:cached_network_image/cached_network_image.dart';
import 'package:flutter/material.dart';
import '../models/track.dart';
import '../services/library_service.dart';
import '../services/player_service.dart';
import 'playlist_sheets.dart';
import 'theme.dart';
import 'track_tile.dart';

class PlaylistDetailPage extends StatelessWidget {
  const PlaylistDetailPage({
    super.key,
    required this.playlistId,
  });

  final String playlistId;

  Future<void> _confirmDelete(BuildContext context, String name) async {
    final confirmed = await showDialog<bool>(
      context: context,
      builder: (ctx) => AlertDialog(
        backgroundColor: NabyColors.surface,
        shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(18)),
        title: const Text('Delete Playlist'),
        content: Text('Delete "$name"? This cannot be undone.'),
        actions: [
          TextButton(
            onPressed: () => Navigator.of(ctx).pop(false),
            child: const Text('Cancel'),
          ),
          FilledButton(
            style: FilledButton.styleFrom(backgroundColor: Colors.redAccent),
            onPressed: () => Navigator.of(ctx).pop(true),
            child: const Text('Delete'),
          ),
        ],
      ),
    );
    if (confirmed == true && context.mounted) {
      await LibraryService.instance.deletePlaylist(playlistId);
      if (context.mounted) {
        Navigator.of(context).pop();
      }
    }
  }

  @override
  Widget build(BuildContext context) {
    final lib = LibraryService.instance;

    return ListenableBuilder(
      listenable: lib,
      builder: (context, _) {
        final playlist = lib.playlistById(playlistId);
        if (playlist == null) {
          return Scaffold(
            appBar: AppBar(title: const Text('Playlist')),
            body: const Center(
              child: Text(
                'Playlist not found',
                style: TextStyle(color: NabyColors.textSecondary),
              ),
            ),
          );
        }

        final accent = lib.accentColor;
        final tracks = playlist.tracks;
        final cover = playlist.coverUrl;

        return Scaffold(
          appBar: AppBar(
            title: Text(playlist.name),
            actions: [
              IconButton(
                icon: const Icon(Icons.edit_outlined),
                tooltip: 'Rename Playlist',
                onPressed: () => showCreatePlaylistDialog(
                  context,
                  renamePlaylistId: playlist.id,
                  initialName: playlist.name,
                ),
              ),
              IconButton(
                icon: const Icon(Icons.delete_outline_rounded),
                tooltip: 'Delete Playlist',
                onPressed: () => _confirmDelete(context, playlist.name),
              ),
            ],
          ),
          body: tracks.isEmpty
              ? Center(
                  child: Padding(
                    padding: const EdgeInsets.symmetric(horizontal: 32),
                    child: Column(
                      mainAxisSize: MainAxisSize.min,
                      children: [
                        Icon(
                          Icons.queue_music_rounded,
                          size: 56,
                          color: accent.withValues(alpha: 0.5),
                        ),
                        const SizedBox(height: 12),
                        const Text(
                          'This playlist is empty',
                          style: TextStyle(fontSize: 16, fontWeight: FontWeight.w700),
                        ),
                        const SizedBox(height: 6),
                        const Text(
                          'Tap the menu button on any song to add it to this playlist',
                          textAlign: TextAlign.center,
                          style: TextStyle(color: NabyColors.textSecondary, fontSize: 13.5),
                        ),
                      ],
                    ),
                  ),
                )
              : Column(
                  children: [
                    Padding(
                      padding: const EdgeInsets.all(16),
                      child: Row(
                        children: [
                          ClipRRect(
                            borderRadius: BorderRadius.circular(14),
                            child: SizedBox(
                              width: 84,
                              height: 84,
                              child: cover != null
                                  ? CachedNetworkImage(
                                      imageUrl: cover,
                                      fit: BoxFit.cover,
                                      errorWidget: (_, _, _) => Container(
                                        color: NabyColors.card,
                                        child: const Icon(Icons.queue_music_rounded, size: 36),
                                      ),
                                    )
                                  : Container(
                                      color: NabyColors.card,
                                      child: Icon(Icons.queue_music_rounded, color: accent, size: 36),
                                    ),
                            ),
                          ),
                          const SizedBox(width: 16),
                          Expanded(
                            child: Column(
                              crossAxisAlignment: CrossAxisAlignment.start,
                              children: [
                                Text(
                                  playlist.name,
                                  maxLines: 2,
                                  overflow: TextOverflow.ellipsis,
                                  style: const TextStyle(
                                    fontSize: 19,
                                    fontWeight: FontWeight.w800,
                                  ),
                                ),
                                const SizedBox(height: 4),
                                Text(
                                  '${tracks.length} ${tracks.length == 1 ? 'song' : 'songs'}',
                                  style: const TextStyle(
                                    color: NabyColors.textSecondary,
                                    fontSize: 13.5,
                                  ),
                                ),
                                const SizedBox(height: 10),
                                Wrap(
                                  spacing: 8,
                                  runSpacing: 8,
                                  children: [
                                    FilledButton.icon(
                                      onPressed: () => PlayerService.instance.playTrack(
                                        tracks.first,
                                        newQueue: List<Track>.from(tracks),
                                      ),
                                      icon: const Icon(Icons.play_arrow_rounded, size: 20),
                                      label: const Text('Play All'),
                                    ),
                                    OutlinedButton.icon(
                                      style: OutlinedButton.styleFrom(
                                        foregroundColor: NabyColors.textPrimary,
                                        side: const BorderSide(color: NabyColors.stroke),
                                        shape: RoundedRectangleBorder(
                                          borderRadius: BorderRadius.circular(12),
                                        ),
                                      ),
                                      onPressed: () {
                                        final shuffled = List<Track>.from(tracks)..shuffle();
                                        PlayerService.instance.playTrack(
                                          shuffled.first,
                                          newQueue: shuffled,
                                        );
                                      },
                                      icon: const Icon(Icons.shuffle_rounded, size: 18),
                                      label: const Text('Shuffle'),
                                    ),
                                  ],
                                ),
                              ],
                            ),
                          ),
                        ],
                      ),
                    ),
                    Expanded(
                      child: ReorderableListView.builder(
                        padding: const EdgeInsets.only(bottom: 110),
                        itemCount: tracks.length,
                        onReorderItem: (oldIndex, newIndex) {
                          final rawNew = newIndex > oldIndex ? newIndex + 1 : newIndex;
                          lib.reorderPlaylistTrack(playlist.id, oldIndex, rawNew);
                        },
                        itemBuilder: (context, index) {
                          final track = tracks[index];
                          return Dismissible(
                            key: ValueKey('pl_${playlist.id}_${track.videoId}'),
                            direction: DismissDirection.endToStart,
                            background: Container(
                              color: Colors.redAccent.withValues(alpha: 0.2),
                              alignment: Alignment.centerRight,
                              padding: const EdgeInsets.only(right: 20),
                              child: const Icon(
                                Icons.delete_outline_rounded,
                                color: Colors.redAccent,
                              ),
                            ),
                            onDismissed: (_) =>
                                lib.removeTrackFromPlaylist(playlist.id, track.videoId),
                            child: TrackTile(
                              track: track,
                              onTap: () => PlayerService.instance.playTrack(
                                track,
                                newQueue: List<Track>.from(tracks),
                              ),
                              onRemoveFromPlaylist: () =>
                                  lib.removeTrackFromPlaylist(playlist.id, track.videoId),
                            ),
                          );
                        },
                      ),
                    ),
                  ],
                ),
        );
      },
    );
  }
}
