import 'package:cached_network_image/cached_network_image.dart';
import 'package:flutter/material.dart';
import '../models/playlist.dart';
import '../models/track.dart';
import '../services/library_service.dart';
import '../services/player_service.dart';
import 'theme.dart';

Future<UserPlaylist?> showCreatePlaylistDialog(
  BuildContext context, {
  Track? initialTrack,
  String? renamePlaylistId,
  String? initialName,
}) async {
  final controller = TextEditingController(text: initialName ?? '');
  final isRename = renamePlaylistId != null;

  final result = await showDialog<String>(
    context: context,
    builder: (ctx) {
      return AlertDialog(
        backgroundColor: NabyColors.surface,
        shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(18)),
        title: Text(isRename ? 'Rename Playlist' : 'New Playlist'),
        content: TextField(
          controller: controller,
          autofocus: true,
          textCapitalization: TextCapitalization.sentences,
          decoration: const InputDecoration(
            hintText: 'Playlist name',
          ),
          onSubmitted: (val) {
            if (val.trim().isNotEmpty) {
              Navigator.of(ctx).pop(val.trim());
            }
          },
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.of(ctx).pop(),
            child: const Text('Cancel'),
          ),
          FilledButton(
            onPressed: () {
              final name = controller.text.trim();
              if (name.isEmpty) return;
              Navigator.of(ctx).pop(name);
            },
            child: Text(isRename ? 'Save' : 'Create'),
          ),
        ],
      );
    },
  );

  controller.dispose();
  if (result == null || result.isEmpty) return null;

  final lib = LibraryService.instance;
  if (isRename) {
    await lib.renamePlaylist(renamePlaylistId, result);
    return lib.playlistById(renamePlaylistId);
  }
  return lib.createPlaylist(result, initialTrack: initialTrack);
}

Future<void> showAddToPlaylistSheet(BuildContext context, Track track) async {
  await showModalBottomSheet<void>(
    context: context,
    backgroundColor: NabyColors.surface,
    isScrollControlled: true,
    shape: const RoundedRectangleBorder(
      borderRadius: BorderRadius.vertical(top: Radius.circular(22)),
    ),
    builder: (ctx) {
      final lib = LibraryService.instance;
      return ListenableBuilder(
        listenable: lib,
        builder: (context, _) {
          final accent = lib.accentColor;
          final playlists = lib.playlists;
          return SafeArea(
            child: ConstrainedBox(
              constraints: BoxConstraints(
                maxHeight: MediaQuery.of(ctx).size.height * 0.68,
              ),
              child: Column(
                mainAxisSize: MainAxisSize.min,
                children: [
                  const SizedBox(height: 10),
                  Container(
                    width: 36,
                    height: 4,
                    decoration: BoxDecoration(
                      color: Colors.white.withValues(alpha: 0.24),
                      borderRadius: BorderRadius.circular(999),
                    ),
                  ),
                  Padding(
                    padding: const EdgeInsets.fromLTRB(18, 14, 14, 8),
                    child: Row(
                      children: [
                        const Expanded(
                          child: Text(
                            'Add to playlist',
                            style: TextStyle(fontSize: 18, fontWeight: FontWeight.w700),
                          ),
                        ),
                        FilledButton.icon(
                          onPressed: () async {
                            final created = await showCreatePlaylistDialog(
                              ctx,
                              initialTrack: track,
                            );
                            if (created != null && ctx.mounted) {
                              Navigator.of(ctx).pop();
                              ScaffoldMessenger.of(context).showSnackBar(
                                SnackBar(
                                  content: Text(
                                    'Added "${track.title}" to "${created.name}"',
                                  ),
                                  duration: const Duration(seconds: 2),
                                ),
                              );
                            }
                          },
                          icon: const Icon(Icons.add_rounded, size: 18),
                          label: const Text('New'),
                        ),
                      ],
                    ),
                  ),
                  const Divider(color: NabyColors.stroke, height: 1),
                  if (playlists.isEmpty)
                    Padding(
                      padding: const EdgeInsets.symmetric(horizontal: 24, vertical: 32),
                      child: Column(
                        children: [
                          Icon(
                            Icons.queue_music_rounded,
                            size: 44,
                            color: accent.withValues(alpha: 0.5),
                          ),
                          const SizedBox(height: 10),
                          const Text(
                            'No playlists yet',
                            style: TextStyle(fontWeight: FontWeight.w700, fontSize: 15),
                          ),
                          const SizedBox(height: 4),
                          const Text(
                            'Tap "New" above to create your first playlist',
                            textAlign: TextAlign.center,
                            style: TextStyle(color: NabyColors.textSecondary, fontSize: 13),
                          ),
                        ],
                      ),
                    )
                  else
                    Flexible(
                      child: ListView.builder(
                        shrinkWrap: true,
                        padding: const EdgeInsets.symmetric(vertical: 6),
                        itemCount: playlists.length,
                        itemBuilder: (_, index) {
                          final pl = playlists[index];
                          final contains = pl.tracks.any((t) => t.videoId == track.videoId);
                          final cover = pl.coverUrl;
                          return ListTile(
                            leading: ClipRRect(
                              borderRadius: BorderRadius.circular(8),
                              child: SizedBox(
                                width: 46,
                                height: 46,
                                child: cover != null
                                    ? CachedNetworkImage(
                                        imageUrl: cover,
                                        fit: BoxFit.cover,
                                        errorWidget: (_, _, _) => Container(
                                          color: NabyColors.card,
                                          child: const Icon(Icons.music_note_rounded),
                                        ),
                                      )
                                    : Container(
                                        color: NabyColors.card,
                                        child: Icon(
                                          Icons.queue_music_rounded,
                                          color: accent.withValues(alpha: 0.7),
                                        ),
                                      ),
                              ),
                            ),
                            title: Text(
                              pl.name,
                              maxLines: 1,
                              overflow: TextOverflow.ellipsis,
                              style: const TextStyle(fontWeight: FontWeight.w600),
                            ),
                            subtitle: Text(
                              '${pl.tracks.length} ${pl.tracks.length == 1 ? 'song' : 'songs'}',
                              style: const TextStyle(
                                color: NabyColors.textSecondary,
                                fontSize: 12.5,
                              ),
                            ),
                            trailing: Icon(
                              contains
                                  ? Icons.check_circle_rounded
                                  : Icons.add_circle_outline_rounded,
                              color: contains ? accent : NabyColors.textSecondary,
                            ),
                            onTap: () async {
                              if (contains) {
                                await lib.removeTrackFromPlaylist(pl.id, track.videoId);
                                if (ctx.mounted) {
                                  ScaffoldMessenger.of(context).showSnackBar(
                                    SnackBar(
                                      content: Text('Removed from "${pl.name}"'),
                                      duration: const Duration(seconds: 2),
                                    ),
                                  );
                                }
                              } else {
                                await lib.addTrackToPlaylist(pl.id, track);
                                if (ctx.mounted) {
                                  Navigator.of(ctx).pop();
                                  ScaffoldMessenger.of(context).showSnackBar(
                                    SnackBar(
                                      content: Text(
                                        'Added "${track.title}" to "${pl.name}"',
                                      ),
                                      duration: const Duration(seconds: 2),
                                    ),
                                  );
                                }
                              }
                            },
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
    },
  );
}

Future<void> showTrackOptionsSheet(
  BuildContext context,
  Track track, {
  VoidCallback? onRemoveFromPlaylist,
}) async {
  final lib = LibraryService.instance;
  final player = PlayerService.instance;
  final liked = lib.isLiked(track.videoId);

  await showModalBottomSheet<void>(
    context: context,
    backgroundColor: NabyColors.surface,
    shape: const RoundedRectangleBorder(
      borderRadius: BorderRadius.vertical(top: Radius.circular(22)),
    ),
    builder: (ctx) {
      return SafeArea(
        child: Padding(
          padding: const EdgeInsets.fromLTRB(8, 12, 8, 12),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            children: [
              ListTile(
                leading: ClipRRect(
                  borderRadius: BorderRadius.circular(8),
                  child: SizedBox(
                    width: 46,
                    height: 46,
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
                title: Text(
                  track.title,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: const TextStyle(fontWeight: FontWeight.w700),
                ),
                subtitle: Text(
                  track.artist,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: const TextStyle(color: NabyColors.textSecondary),
                ),
              ),
              const Divider(color: NabyColors.stroke, height: 12),
              ListTile(
                leading: const Icon(Icons.playlist_add_rounded),
                title: const Text('Add to playlist'),
                onTap: () {
                  Navigator.of(ctx).pop();
                  showAddToPlaylistSheet(context, track);
                },
              ),
              ListTile(
                leading: const Icon(Icons.playlist_play_rounded),
                title: const Text('Play next'),
                onTap: () {
                  player.playNext(track);
                  Navigator.of(ctx).pop();
                  ScaffoldMessenger.of(context).showSnackBar(
                    SnackBar(
                      content: Text('"${track.title}" will play next'),
                      duration: const Duration(seconds: 2),
                    ),
                  );
                },
              ),
              ListTile(
                leading: const Icon(Icons.queue_music_rounded),
                title: const Text('Add to queue'),
                onTap: () {
                  player.addToQueue(track);
                  Navigator.of(ctx).pop();
                  ScaffoldMessenger.of(context).showSnackBar(
                    SnackBar(
                      content: Text('Added "${track.title}" to queue'),
                      duration: const Duration(seconds: 2),
                    ),
                  );
                },
              ),
              ListTile(
                leading: Icon(
                  liked ? Icons.favorite_rounded : Icons.favorite_border_rounded,
                  color: liked ? lib.accentColor : null,
                ),
                title: Text(liked ? 'Remove from liked' : 'Add to liked'),
                onTap: () {
                  lib.toggleLike(track);
                  Navigator.of(ctx).pop();
                },
              ),
              if (onRemoveFromPlaylist != null)
                ListTile(
                  leading: const Icon(Icons.remove_circle_outline_rounded, color: Colors.redAccent),
                  title: const Text(
                    'Remove from this playlist',
                    style: TextStyle(color: Colors.redAccent),
                  ),
                  onTap: () {
                    Navigator.of(ctx).pop();
                    onRemoveFromPlaylist();
                  },
                ),
            ],
          ),
        ),
      );
    },
  );
}
