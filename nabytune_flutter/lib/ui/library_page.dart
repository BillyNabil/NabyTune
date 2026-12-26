import 'package:cached_network_image/cached_network_image.dart';
import 'package:flutter/material.dart';
import '../models/playlist.dart';
import '../models/track.dart';
import '../services/library_service.dart';
import '../services/player_service.dart';
import 'playlist_detail_page.dart';
import 'playlist_sheets.dart';
import 'settings_page.dart';
import 'theme.dart';
import 'track_tile.dart';

class LibraryPage extends StatefulWidget {
  const LibraryPage({super.key});

  @override
  State<LibraryPage> createState() => _LibraryPageState();
}

class _LibraryPageState extends State<LibraryPage> {
  int _tab = 0; // 0: Liked, 1: Playlists, 2: History

  @override
  Widget build(BuildContext context) {
    final lib = LibraryService.instance;

    return ListenableBuilder(
      listenable: lib,
      builder: (context, _) {
        final accent = lib.accentColor;
        final tracks = _tab == 0 ? lib.liked : (_tab == 2 ? lib.history : const <Track>[]);

        return Scaffold(
          appBar: AppBar(
            title: const Text('Library'),
            actions: [
              if (_tab == 1)
                IconButton(
                  icon: const Icon(Icons.add_rounded),
                  tooltip: 'New Playlist',
                  onPressed: () => showCreatePlaylistDialog(context),
                ),
              if (_tab == 2 && lib.history.isNotEmpty)
                IconButton(
                  icon: const Icon(Icons.delete_sweep_outlined),
                  tooltip: 'Clear History',
                  onPressed: () => lib.clearHistory(),
                ),
              IconButton(
                icon: const Icon(Icons.settings_rounded),
                tooltip: 'Settings',
                onPressed: () => Navigator.of(context).push(
                  MaterialPageRoute(builder: (_) => const SettingsPage()),
                ),
              ),
            ],
          ),
          body: Column(
            children: [
              Padding(
                padding: const EdgeInsets.fromLTRB(16, 4, 16, 10),
                child: SizedBox(
                  width: double.infinity,
                  child: SegmentedButton<int>(
                    segments: [
                      ButtonSegment(value: 0, label: Text('Liked (${lib.liked.length})')),
                      ButtonSegment(value: 1, label: Text('Playlists (${lib.playlists.length})')),
                      ButtonSegment(value: 2, label: Text('History (${lib.history.length})')),
                    ],
                    selected: {_tab},
                    onSelectionChanged: (s) => setState(() => _tab = s.first),
                  ),
                ),
              ),
              if (tracks.isNotEmpty)
                Padding(
                  padding: const EdgeInsets.fromLTRB(16, 0, 16, 8),
                  child: Row(
                    children: [
                      FilledButton.icon(
                        onPressed: () => PlayerService.instance.playTrack(
                          tracks.first,
                          newQueue: List<Track>.from(tracks),
                        ),
                        icon: const Icon(Icons.play_arrow_rounded, size: 20),
                        label: const Text('Play All'),
                      ),
                      const SizedBox(width: 10),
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
                ),
              Expanded(
                child: switch (_tab) {
                  0 => _buildTrackList(
                      lib.liked,
                      Icons.favorite_border_rounded,
                      'No liked songs yet',
                      'Tap the heart icon on any song to save it here',
                      accent,
                    ),
                  1 => _buildPlaylistsTab(context, lib, accent),
                  _ => _buildTrackList(
                      lib.history,
                      Icons.history_rounded,
                      'No listening history',
                      'Songs you play will appear here automatically',
                      accent,
                    ),
                },
              ),
            ],
          ),
        );
      },
    );
  }

  Widget _buildPlaylistsTab(BuildContext context, LibraryService lib, Color accent) {
    final playlists = lib.playlists;
    if (playlists.isEmpty) {
      return Center(
        child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: 32),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            children: [
              Icon(Icons.queue_music_rounded, size: 54, color: accent.withValues(alpha: 0.5)),
              const SizedBox(height: 12),
              const Text(
                'No playlists yet',
                style: TextStyle(fontSize: 16, fontWeight: FontWeight.w700),
              ),
              const SizedBox(height: 6),
              const Text(
                'Create your own playlists and add your favourite songs',
                textAlign: TextAlign.center,
                style: TextStyle(color: NabyColors.textSecondary, fontSize: 13.5),
              ),
              const SizedBox(height: 16),
              FilledButton.icon(
                onPressed: () => showCreatePlaylistDialog(context),
                icon: const Icon(Icons.add_rounded),
                label: const Text('Create Playlist'),
              ),
            ],
          ),
        ),
      );
    }

    return ListView.builder(
      padding: const EdgeInsets.only(bottom: 110),
      itemCount: playlists.length + 1,
      itemBuilder: (context, index) {
        if (index == 0) {
          return Padding(
            padding: const EdgeInsets.fromLTRB(16, 0, 16, 8),
            child: Row(
              children: [
                FilledButton.icon(
                  onPressed: () => showCreatePlaylistDialog(context),
                  icon: const Icon(Icons.add_rounded, size: 20),
                  label: const Text('New Playlist'),
                ),
              ],
            ),
          );
        }
        final pl = playlists[index - 1];
        return _buildPlaylistTile(context, lib, pl, accent);
      },
    );
  }

  Widget _buildPlaylistTile(
    BuildContext context,
    LibraryService lib,
    UserPlaylist pl,
    Color accent,
  ) {
    final cover = pl.coverUrl;
    return ListTile(
      contentPadding: const EdgeInsets.symmetric(horizontal: 16, vertical: 4),
      onTap: () => Navigator.of(context).push(
        MaterialPageRoute(builder: (_) => PlaylistDetailPage(playlistId: pl.id)),
      ),
      leading: ClipRRect(
        borderRadius: BorderRadius.circular(10),
        child: SizedBox(
          width: 54,
          height: 54,
          child: cover != null
              ? CachedNetworkImage(
                  imageUrl: cover,
                  fit: BoxFit.cover,
                  errorWidget: (_, _, _) => Container(
                    color: NabyColors.card,
                    child: Icon(Icons.queue_music_rounded, color: accent),
                  ),
                )
              : Container(
                  color: NabyColors.card,
                  child: Icon(Icons.queue_music_rounded, color: accent.withValues(alpha: 0.75)),
                ),
        ),
      ),
      title: Text(
        pl.name,
        maxLines: 1,
        overflow: TextOverflow.ellipsis,
        style: const TextStyle(fontWeight: FontWeight.w600, fontSize: 15.5),
      ),
      subtitle: Text(
        '${pl.tracks.length} ${pl.tracks.length == 1 ? 'song' : 'songs'}',
        style: const TextStyle(color: NabyColors.textSecondary, fontSize: 13),
      ),
      trailing: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          if (pl.tracks.isNotEmpty)
            IconButton(
              icon: Icon(Icons.play_arrow_rounded, color: accent),
              tooltip: 'Play playlist',
              onPressed: () => PlayerService.instance.playTrack(
                pl.tracks.first,
                newQueue: List<Track>.from(pl.tracks),
              ),
            ),
          PopupMenuButton<String>(
            icon: const Icon(Icons.more_vert_rounded, color: NabyColors.textTertiary),
            color: NabyColors.surface,
            onSelected: (value) async {
              if (value == 'rename') {
                await showCreatePlaylistDialog(
                  context,
                  renamePlaylistId: pl.id,
                  initialName: pl.name,
                );
              } else if (value == 'delete') {
                await lib.deletePlaylist(pl.id);
              }
            },
            itemBuilder: (_) => const [
              PopupMenuItem(value: 'rename', child: Text('Rename')),
              PopupMenuItem(
                value: 'delete',
                child: Text('Delete', style: TextStyle(color: Colors.redAccent)),
              ),
            ],
          ),
        ],
      ),
    );
  }

  Widget _buildTrackList(
    List<Track> tracks,
    IconData emptyIcon,
    String emptyTitle,
    String emptySub,
    Color accent,
  ) {
    if (tracks.isEmpty) {
      return Center(
        child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: 32),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            children: [
              Icon(emptyIcon, size: 54, color: accent.withValues(alpha: 0.5)),
              const SizedBox(height: 12),
              Text(
                emptyTitle,
                style: const TextStyle(fontSize: 16, fontWeight: FontWeight.w700),
              ),
              const SizedBox(height: 6),
              Text(
                emptySub,
                textAlign: TextAlign.center,
                style: const TextStyle(color: NabyColors.textSecondary, fontSize: 13.5),
              ),
            ],
          ),
        ),
      );
    }
    return ListView.builder(
      padding: const EdgeInsets.only(bottom: 110),
      itemCount: tracks.length,
      itemBuilder: (context, index) {
        final track = tracks[index];
        return TrackTile(
          track: track,
          onTap: () => PlayerService.instance.playTrack(
            track,
            newQueue: List<Track>.from(tracks),
          ),
        );
      },
    );
  }
}
