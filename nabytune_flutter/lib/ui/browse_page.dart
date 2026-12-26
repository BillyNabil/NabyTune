import 'package:cached_network_image/cached_network_image.dart';
import 'package:flutter/material.dart';
import '../models/track.dart';
import '../services/library_service.dart';
import '../services/player_service.dart';
import '../services/youtube_service.dart';
import 'theme.dart';
import 'track_tile.dart';

class BrowsePage extends StatefulWidget {
  const BrowsePage({
    super.key,
    required this.title,
    required this.subtitle,
    required this.browseId,
    this.thumbnail,
  });

  final String title;
  final String subtitle;
  final String browseId;
  final String? thumbnail;

  @override
  State<BrowsePage> createState() => _BrowsePageState();
}

class _BrowsePageState extends State<BrowsePage> {
  List<Track> _tracks = const [];
  bool _loading = true;
  String? _error;

  @override
  void initState() {
    super.initState();
    _load();
  }

  Future<void> _load() async {
    setState(() {
      _loading = true;
      _error = null;
    });
    try {
      final list = await YouTubeService.instance.getBrowseTracks(
        widget.browseId,
        fallbackSubtitle: widget.subtitle,
        fallbackThumb: widget.thumbnail,
      );
      if (!mounted) return;
      setState(() {
        _tracks = list;
        _loading = false;
      });
    } catch (e) {
      if (!mounted) return;
      setState(() {
        _error = e.toString().replaceFirst('Exception: ', '');
        _loading = false;
      });
    }
  }

  @override
  Widget build(BuildContext context) {
    final accent = LibraryService.instance.accentColor;

    return Scaffold(
      appBar: AppBar(title: Text(widget.title)),
      body: _loading
          ? Center(child: CircularProgressIndicator(color: accent))
          : _error != null
              ? Center(
                  child: Column(
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      Text(_error!, style: const TextStyle(color: NabyColors.textSecondary)),
                      const SizedBox(height: 12),
                      FilledButton(onPressed: _load, child: const Text('Retry')),
                    ],
                  ),
                )
              : ListView.builder(
                  padding: const EdgeInsets.only(bottom: 110),
                  itemCount: _tracks.length + 1,
                  itemBuilder: (context, index) {
                    if (index == 0) {
                      return Padding(
                        padding: const EdgeInsets.all(16),
                        child: Row(
                          children: [
                            ClipRRect(
                              borderRadius: BorderRadius.circular(12),
                              child: SizedBox(
                                width: 88,
                                height: 88,
                                child: widget.thumbnail != null
                                    ? CachedNetworkImage(
                                        imageUrl: widget.thumbnail!,
                                        fit: BoxFit.cover,
                                      )
                                    : Container(
                                        color: NabyColors.card,
                                        child: const Icon(Icons.album_rounded, size: 36),
                                      ),
                              ),
                            ),
                            const SizedBox(width: 16),
                            Expanded(
                              child: Column(
                                crossAxisAlignment: CrossAxisAlignment.start,
                                children: [
                                  Text(
                                    widget.title,
                                    maxLines: 2,
                                    overflow: TextOverflow.ellipsis,
                                    style: const TextStyle(
                                      fontSize: 18,
                                      fontWeight: FontWeight.w700,
                                    ),
                                  ),
                                  if (widget.subtitle.isNotEmpty) ...[
                                    const SizedBox(height: 4),
                                    Text(
                                      widget.subtitle,
                                      maxLines: 2,
                                      overflow: TextOverflow.ellipsis,
                                      style: const TextStyle(color: NabyColors.textSecondary),
                                    ),
                                  ],
                                  const SizedBox(height: 10),
                                  if (_tracks.isNotEmpty)
                                    Wrap(
                                      spacing: 8,
                                      runSpacing: 8,
                                      children: [
                                        FilledButton.icon(
                                          onPressed: () => PlayerService.instance.playTrack(
                                            _tracks.first,
                                            newQueue: _tracks,
                                          ),
                                          icon: const Icon(Icons.play_arrow_rounded),
                                          label: Text('Play All (${_tracks.length})'),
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
                                            final shuffled = List<Track>.from(_tracks)..shuffle();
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
                      );
                    }
                    final track = _tracks[index - 1];
                    return TrackTile(
                      track: track,
                      onTap: () => PlayerService.instance.playTrack(track, newQueue: _tracks),
                    );
                  },
                ),
    );
  }
}
