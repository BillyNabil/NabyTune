import 'package:cached_network_image/cached_network_image.dart';
import 'package:flutter/material.dart';
import '../models/track.dart';
import '../services/library_service.dart';
import '../services/player_service.dart';
import '../services/youtube_service.dart';
import 'browse_page.dart';
import 'theme.dart';
import 'track_tile.dart';

class SearchPage extends StatefulWidget {
  const SearchPage({super.key});

  @override
  State<SearchPage> createState() => _SearchPageState();
}

class _SearchPageState extends State<SearchPage> {
  final TextEditingController _controller = TextEditingController();
  SearchFilter _filter = SearchFilter.all;
  SearchResult? _result;
  bool _loading = false;
  String? _error;

  Future<void> _runSearch(String query, {SearchFilter? filter}) async {
    final activeFilter = filter ?? _filter;
    final q = query.trim();
    if (q.isEmpty) return;
    FocusScope.of(context).unfocus();
    setState(() {
      _filter = activeFilter;
      _loading = true;
      _error = null;
    });
    LibraryService.instance.addSearchQuery(q);
    try {
      final res = await YouTubeService.instance.search(q, filter: activeFilter);
      if (!mounted) return;
      setState(() {
        _result = res;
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

  void _selectFilter(SearchFilter f) {
    if (_filter == f) return;
    setState(() => _filter = f);
    if (_controller.text.trim().isNotEmpty) {
      _runSearch(_controller.text, filter: f);
    }
  }

  @override
  void dispose() {
    _controller.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final accent = LibraryService.instance.accentColor;

    return Scaffold(
      appBar: AppBar(title: const Text('Search')),
      body: Column(
        children: [
          Padding(
            padding: const EdgeInsets.fromLTRB(16, 4, 16, 8),
            child: TextField(
              controller: _controller,
              textInputAction: TextInputAction.search,
              onSubmitted: (q) => _runSearch(q),
              decoration: InputDecoration(
                hintText: 'Songs, artists, albums, playlists…',
                hintStyle: const TextStyle(color: NabyColors.textTertiary),
                prefixIcon: const Icon(Icons.search_rounded),
                suffixIcon: _controller.text.isNotEmpty
                    ? IconButton(
                        icon: const Icon(Icons.close_rounded),
                        onPressed: () {
                          _controller.clear();
                          setState(() => _result = null);
                        },
                      )
                    : null,
                filled: true,
                fillColor: NabyColors.surface,
                enabledBorder: OutlineInputBorder(
                  borderRadius: BorderRadius.circular(14),
                  borderSide: const BorderSide(color: NabyColors.stroke),
                ),
                focusedBorder: OutlineInputBorder(
                  borderRadius: BorderRadius.circular(14),
                  borderSide: BorderSide(color: accent, width: 1.4),
                ),
                border: OutlineInputBorder(
                  borderRadius: BorderRadius.circular(14),
                  borderSide: BorderSide.none,
                ),
              ),
              onChanged: (_) => setState(() {}),
            ),
          ),
          SizedBox(
            height: 40,
            child: ListView.separated(
              padding: const EdgeInsets.symmetric(horizontal: 16),
              scrollDirection: Axis.horizontal,
              itemCount: SearchFilter.values.length,
              separatorBuilder: (_, _) => const SizedBox(width: 8),
              itemBuilder: (context, i) {
                final f = SearchFilter.values[i];
                final selected = f == _filter;
                return ChoiceChip(
                  label: Text(f.label),
                  selected: selected,
                  onSelected: (_) => _selectFilter(f),
                  selectedColor: accent,
                  backgroundColor: NabyColors.card,
                  side: BorderSide(
                    color: selected ? accent : NabyColors.stroke,
                  ),
                  labelStyle: TextStyle(
                    color: selected ? onAccentColor(accent) : NabyColors.textSecondary,
                    fontWeight: selected ? FontWeight.w700 : FontWeight.w500,
                    fontSize: 13,
                  ),
                  showCheckmark: false,
                );
              },
            ),
          ),
          const SizedBox(height: 6),
          Expanded(child: _buildResults(accent)),
        ],
      ),
    );
  }

  Widget _buildResults(Color accent) {
    if (_loading) {
      return Center(child: CircularProgressIndicator(color: accent));
    }
    if (_error != null) {
      return Center(
        child: Padding(
          padding: const EdgeInsets.all(24),
          child: Text(_error!, style: const TextStyle(color: NabyColors.textSecondary)),
        ),
      );
    }
    final res = _result;
    if (res == null) {
      return ListenableBuilder(
        listenable: LibraryService.instance,
        builder: (context, _) {
          final recent = LibraryService.instance.searchHistory;
          if (recent.isEmpty) {
            return const Center(
              child: Column(
                mainAxisSize: MainAxisSize.min,
                children: [
                  Icon(Icons.search_rounded, size: 52, color: NabyColors.textTertiary),
                  SizedBox(height: 10),
                  Text(
                    'Search songs, artists, albums & playlists',
                    style: TextStyle(color: NabyColors.textSecondary),
                  ),
                ],
              ),
            );
          }
          return ListView(
            padding: const EdgeInsets.fromLTRB(16, 12, 16, 110),
            children: [
              Row(
                children: [
                  const Text(
                    'Recent Searches',
                    style: TextStyle(fontSize: 15, fontWeight: FontWeight.w700),
                  ),
                  const Spacer(),
                  TextButton(
                    onPressed: LibraryService.instance.clearSearchHistory,
                    child: Text('Clear', style: TextStyle(color: accent)),
                  ),
                ],
              ),
              const SizedBox(height: 8),
              Wrap(
                spacing: 8,
                runSpacing: 8,
                children: recent.map((q) {
                  return InputChip(
                    label: Text(q),
                    avatar: const Icon(Icons.history_rounded, size: 16),
                    backgroundColor: NabyColors.surface,
                    side: const BorderSide(color: NabyColors.stroke),
                    onPressed: () {
                      _controller.text = q;
                      _controller.selection = TextSelection.collapsed(offset: q.length);
                      _runSearch(q);
                    },
                    onDeleted: () => LibraryService.instance.removeSearchQuery(q),
                  );
                }).toList(),
              ),
            ],
          );
        },
      );
    }
    if (res.songs.isEmpty && res.cards.isEmpty) {
      return const Center(
        child: Text('No results found', style: TextStyle(color: NabyColors.textSecondary)),
      );
    }

    // Grid layout for Artists, Albums, Playlists (matching NabyTune desktop)
    if (_filter != SearchFilter.all &&
        _filter != SearchFilter.songs &&
        res.cards.isNotEmpty) {
      final isArtist = _filter == SearchFilter.artists;
      return GridView.builder(
        padding: const EdgeInsets.fromLTRB(16, 8, 16, 110),
        gridDelegate: const SliverGridDelegateWithFixedCrossAxisCount(
          crossAxisCount: 2,
          crossAxisSpacing: 14,
          mainAxisSpacing: 16,
          childAspectRatio: 0.76,
        ),
        itemCount: res.cards.length,
        itemBuilder: (context, i) => _GridCard(card: res.cards[i], roundImage: isArtist),
      );
    }

    return ListView(
      padding: const EdgeInsets.only(bottom: 110),
      children: [
        if (res.songs.isNotEmpty) ...[
          if (_filter == SearchFilter.all)
            const Padding(
              padding: EdgeInsets.fromLTRB(16, 8, 16, 6),
              child: Text('Songs', style: TextStyle(fontSize: 16, fontWeight: FontWeight.w700)),
            ),
          ...res.songs.map(
            (s) => TrackTile(
              track: s,
              onTap: () => PlayerService.instance.playTrack(s, newQueue: res.songs),
            ),
          ),
        ],
        if (res.cards.isNotEmpty) ...[
          const Padding(
            padding: EdgeInsets.fromLTRB(16, 16, 16, 6),
            child: Text(
              'Artists, Albums & Playlists',
              style: TextStyle(fontSize: 16, fontWeight: FontWeight.w700),
            ),
          ),
          ...res.cards.map(
            (c) => ListTile(
              contentPadding: const EdgeInsets.symmetric(horizontal: 16, vertical: 2),
              leading: ClipRRect(
                borderRadius: BorderRadius.circular(
                  (c.browseId?.startsWith('UC') ?? false) ? 25 : 8,
                ),
                child: SizedBox(
                  width: 50,
                  height: 50,
                  child: c.thumbnail != null
                      ? CachedNetworkImage(imageUrl: c.thumbnail!, fit: BoxFit.cover)
                      : Container(
                          color: NabyColors.card,
                          child: const Icon(Icons.album_rounded),
                        ),
                ),
              ),
              title: Text(c.title, maxLines: 1, overflow: TextOverflow.ellipsis),
              subtitle: Text(
                c.subtitle,
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
                style: const TextStyle(color: NabyColors.textSecondary, fontSize: 13),
              ),
              trailing: const Icon(Icons.chevron_right_rounded),
              onTap: c.browseId == null ? null : () => _openCard(context, c),
            ),
          ),
        ],
      ],
    );
  }

  void _openCard(BuildContext context, ShelfCard c) {
    Navigator.of(context).push(
      MaterialPageRoute(
        builder: (_) => BrowsePage(
          title: c.title,
          subtitle: c.subtitle,
          browseId: c.browseId!,
          thumbnail: c.thumbnail,
        ),
      ),
    );
  }
}

class _GridCard extends StatelessWidget {
  const _GridCard({required this.card, required this.roundImage});

  final ShelfCard card;
  final bool roundImage;

  @override
  Widget build(BuildContext context) {
    final thumb = card.thumbnail ?? '';
    return GestureDetector(
      onTap: card.browseId == null
          ? null
          : () => Navigator.of(context).push(
                MaterialPageRoute(
                  builder: (_) => BrowsePage(
                    title: card.title,
                    subtitle: card.subtitle,
                    browseId: card.browseId!,
                    thumbnail: card.thumbnail,
                  ),
                ),
              ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          AspectRatio(
            aspectRatio: 1,
            child: ClipRRect(
              borderRadius: BorderRadius.circular(roundImage ? 999 : 12),
              child: thumb.isNotEmpty
                  ? CachedNetworkImage(
                      imageUrl: thumb,
                      fit: BoxFit.cover,
                      placeholder: (_, _) => Container(color: NabyColors.card),
                      errorWidget: (_, _, _) => Container(
                        color: NabyColors.card,
                        child: Icon(
                          roundImage ? Icons.person_rounded : Icons.album_rounded,
                          size: 44,
                        ),
                      ),
                    )
                  : Container(
                      color: NabyColors.card,
                      child: Icon(
                        roundImage ? Icons.person_rounded : Icons.album_rounded,
                        size: 44,
                      ),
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
    );
  }
}
