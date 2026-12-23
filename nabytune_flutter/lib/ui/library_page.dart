import 'package:flutter/material.dart';
import '../models/track.dart';
import '../services/library_service.dart';
import '../services/player_service.dart';
import 'settings_page.dart';
import 'theme.dart';
import 'track_tile.dart';

class LibraryPage extends StatefulWidget {
  const LibraryPage({super.key});

  @override
  State<LibraryPage> createState() => _LibraryPageState();
}

class _LibraryPageState extends State<LibraryPage> {
  int _tab = 0; // 0: Liked, 1: History

  @override
  Widget build(BuildContext context) {
    final lib = LibraryService.instance;

    return ListenableBuilder(
      listenable: lib,
      builder: (context, _) {
        final accent = lib.accentColor;
        final tracks = _tab == 0 ? lib.liked : lib.history;

        return Scaffold(
          appBar: AppBar(
            title: const Text('Library'),
            actions: [
              if (_tab == 1 && lib.history.isNotEmpty)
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
                      ButtonSegment(value: 1, label: Text('History (${lib.history.length})')),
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
                child: _tab == 0
                    ? _buildTrackList(
                        lib.liked,
                        Icons.favorite_border_rounded,
                        'No liked songs yet',
                        'Tap the heart icon on any song to save it here',
                        accent,
                      )
                    : _buildTrackList(
                        lib.history,
                        Icons.history_rounded,
                        'No listening history',
                        'Songs you play will appear here automatically',
                        accent,
                      ),
              ),
            ],
          ),
        );
      },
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
