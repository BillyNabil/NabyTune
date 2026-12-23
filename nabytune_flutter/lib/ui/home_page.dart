import 'package:cached_network_image/cached_network_image.dart';
import 'package:flutter/material.dart';
import '../models/track.dart';
import '../services/library_service.dart';
import '../services/player_service.dart';
import '../services/youtube_service.dart';
import 'browse_page.dart';
import 'settings_page.dart';
import 'theme.dart';
import 'track_tile.dart';

class HomePage extends StatefulWidget {
  const HomePage({super.key});

  @override
  State<HomePage> createState() => _HomePageState();
}

class _HomePageState extends State<HomePage> {
  List<HomeShelf> _shelves = const [];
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
      final shelves = await YouTubeService.instance.getHomeShelves();
      if (!mounted) return;
      setState(() {
        _shelves = shelves;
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
      appBar: AppBar(
        title: Row(
          children: [
            Container(
              width: 28,
              height: 28,
              decoration: BoxDecoration(
                color: accent,
                borderRadius: BorderRadius.circular(8),
              ),
              child: Icon(Icons.music_note_rounded, size: 18, color: onAccentColor(accent)),
            ),
            const SizedBox(width: 10),
            const Text('NabyTune'),
          ],
        ),
        actions: [
          IconButton(
            icon: const Icon(Icons.refresh_rounded),
            tooltip: 'Refresh Home',
            onPressed: _load,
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
      body: RefreshIndicator(
        color: accent,
        onRefresh: _load,
        child: ListenableBuilder(
          listenable: LibraryService.instance,
          builder: (context, _) => _buildBody(accent),
        ),
      ),
    );
  }

  Widget _buildBody(Color accent) {
    if (_loading && _shelves.isEmpty) {
      return Center(child: CircularProgressIndicator(color: accent));
    }
    if (_error != null && _shelves.isEmpty) {
      return ListView(
        children: [
          const SizedBox(height: 120),
          Icon(Icons.wifi_off_rounded, size: 48, color: NabyColors.textTertiary),
          const SizedBox(height: 12),
          Padding(
            padding: const EdgeInsets.symmetric(horizontal: 24),
            child: Text(
              _error!,
              textAlign: TextAlign.center,
              style: const TextStyle(color: NabyColors.textSecondary),
            ),
          ),
          const SizedBox(height: 16),
          Center(
            child: FilledButton.icon(
              onPressed: _load,
              icon: const Icon(Icons.refresh_rounded),
              label: const Text('Retry'),
            ),
          ),
        ],
      );
    }

    final history = LibraryService.instance.history;
    final hasHistory = history.isNotEmpty;

    return ListView.builder(
      padding: const EdgeInsets.only(bottom: 110),
      itemCount: _shelves.length + (hasHistory ? 1 : 0),
      itemBuilder: (context, index) {
        if (hasHistory && index == 0) {
          return _RecentlyPlayedShelf(tracks: history);
        }
        final shelf = _shelves[hasHistory ? index - 1 : index];
        return Padding(
          padding: const EdgeInsets.only(top: 18),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Padding(
                padding: const EdgeInsets.symmetric(horizontal: 16),
                child: Text(
                  shelf.title,
                  style: const TextStyle(
                    fontSize: 18,
                    fontWeight: FontWeight.w700,
                    color: NabyColors.textPrimary,
                  ),
                ),
              ),
              const SizedBox(height: 10),
              if (shelf.songs.isNotEmpty)
                Container(
                  margin: const EdgeInsets.symmetric(horizontal: 14),
                  decoration: BoxDecoration(
                    color: NabyColors.surface,
                    borderRadius: BorderRadius.circular(16),
                    border: Border.all(color: NabyColors.stroke),
                  ),
                  child: Column(
                    children: [
                      for (var i = 0; i < shelf.songs.take(6).length; i++) ...[
                        if (i > 0)
                          const Divider(height: 1, indent: 78, color: NabyColors.stroke),
                        TrackTile(
                          track: shelf.songs[i],
                          onTap: () => PlayerService.instance.playTrack(
                            shelf.songs[i],
                            newQueue: shelf.songs,
                          ),
                        ),
                      ],
                    ],
                  ),
                ),
              if (shelf.cards.isNotEmpty)
                SizedBox(
                  height: 205,
                  child: ListView.separated(
                    padding: const EdgeInsets.symmetric(horizontal: 16),
                    scrollDirection: Axis.horizontal,
                    itemCount: shelf.cards.length,
                    separatorBuilder: (_, _) => const SizedBox(width: 12),
                    itemBuilder: (context, i) => _CardTile(card: shelf.cards[i]),
                  ),
                ),
            ],
          ),
        );
      },
    );
  }
}

class _CardTile extends StatelessWidget {
  const _CardTile({required this.card});

  final ShelfCard card;

  @override
  Widget build(BuildContext context) {
    final thumb = card.thumbnail ?? '';
    return GestureDetector(
      onTap: () {
        if (card.videoId != null) {
          PlayerService.instance.playTrack(
            Track(
              videoId: card.videoId!,
              title: card.title,
              artist: card.subtitle.isNotEmpty ? card.subtitle : 'YouTube Music',
              thumbnail: card.thumbnail,
            ),
          );
        } else if (card.browseId != null) {
          Navigator.of(context).push(
            MaterialPageRoute(
              builder: (_) => BrowsePage(
                title: card.title,
                subtitle: card.subtitle,
                browseId: card.browseId!,
                thumbnail: card.thumbnail,
              ),
            ),
          );
        }
      },
      child: SizedBox(
        width: 144,
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            ClipRRect(
              borderRadius: BorderRadius.circular(10),
              child: SizedBox(
                width: 144,
                height: 144,
                child: thumb.isNotEmpty
                    ? CachedNetworkImage(
                        imageUrl: thumb,
                        fit: BoxFit.cover,
                        placeholder: (_, _) => Container(color: NabyColors.card),
                        errorWidget: (_, _, _) => Container(
                          color: NabyColors.card,
                          child: const Icon(Icons.album_rounded, size: 42),
                        ),
                      )
                    : Container(
                        color: NabyColors.card,
                        child: const Icon(Icons.album_rounded, size: 42),
                      ),
              ),
            ),
            const SizedBox(height: 8),
            Text(
              card.title,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: const TextStyle(
                fontWeight: FontWeight.w600,
                fontSize: 13.5,
                color: NabyColors.textPrimary,
              ),
            ),
            if (card.subtitle.isNotEmpty)
              Text(
                card.subtitle,
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
                style: const TextStyle(
                  fontSize: 12,
                  color: NabyColors.textSecondary,
                ),
              ),
          ],
        ),
      ),
    );
  }
}

class _RecentlyPlayedShelf extends StatelessWidget {
  const _RecentlyPlayedShelf({required this.tracks});

  final List<Track> tracks;

  @override
  Widget build(BuildContext context) {
    final items = tracks.take(15).toList();
    return Padding(
      padding: const EdgeInsets.only(top: 14),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          const Padding(
            padding: EdgeInsets.symmetric(horizontal: 16),
            child: Text(
              'Recently Played',
              style: TextStyle(
                fontSize: 18,
                fontWeight: FontWeight.w700,
                color: NabyColors.textPrimary,
              ),
            ),
          ),
          const SizedBox(height: 10),
          SizedBox(
            height: 182,
            child: ListView.separated(
              padding: const EdgeInsets.symmetric(horizontal: 16),
              scrollDirection: Axis.horizontal,
              itemCount: items.length,
              separatorBuilder: (_, _) => const SizedBox(width: 12),
              itemBuilder: (context, i) {
                final track = items[i];
                return GestureDetector(
                  onTap: () => PlayerService.instance.playTrack(
                    track,
                    newQueue: items,
                  ),
                  child: SizedBox(
                    width: 128,
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        ClipRRect(
                          borderRadius: BorderRadius.circular(10),
                          child: SizedBox(
                            width: 128,
                            height: 128,
                            child: CachedNetworkImage(
                              imageUrl: track.sizedThumbnail(256),
                              fit: BoxFit.cover,
                              placeholder: (_, _) => Container(color: NabyColors.card),
                              errorWidget: (_, _, _) => Container(
                                color: NabyColors.card,
                                child: const Icon(Icons.music_note_rounded, size: 36),
                              ),
                            ),
                          ),
                        ),
                        const SizedBox(height: 6),
                        Text(
                          track.title,
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          style: const TextStyle(
                            fontWeight: FontWeight.w600,
                            fontSize: 13,
                            color: NabyColors.textPrimary,
                          ),
                        ),
                        Text(
                          track.artist,
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          style: const TextStyle(
                            fontSize: 11.5,
                            color: NabyColors.textSecondary,
                          ),
                        ),
                      ],
                    ),
                  ),
                );
              },
            ),
          ),
        ],
      ),
    );
  }
}
