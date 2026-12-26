import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'package:http/http.dart' as http;
import '../models/track.dart';

class StreamInfo {
  const StreamInfo({
    required this.url,
    required this.userAgent,
    required this.mimeType,
    this.contentLength,
    this.duration,
    this.author,
    this.title,
  });

  final String url;
  final String userAgent;
  final String mimeType;
  final int? contentLength;
  final Duration? duration;
  final String? author;
  final String? title;
}

enum SearchFilter {
  all('All', ''),
  songs('Songs', 'EgWKAQIIAWoKEAkQBRAKEAMQBA%3D%3D'),
  artists('Artists', 'EgWKAQIgAWoKEAkQBRAKEAMQBA%3D%3D'),
  albums('Albums', 'EgWKAQIYAWoKEAkQBRAKEAMQBA%3D%3D'),
  playlists('Playlists', 'EgWKAQIoAWoKEAkQBRAKEAMQBA%3D%3D');

  const SearchFilter(this.label, this.params);
  final String label;
  final String params;
}

class SearchResult {
  const SearchResult({
    required this.songs,
    required this.cards,
  });

  final List<Track> songs;
  final List<ShelfCard> cards;
}

class YouTubeService {
  YouTubeService._();
  static final YouTubeService instance = YouTubeService._();

  static const String _webUa =
      'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36';
  static const String _visionOsUa =
      'Mozilla/5.0 (Macintosh; Intel Mac OS X 15_7_3) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15';
  static const String _webRemixVersion = '1.20251020.01.00';

  http.Client _client = http.Client();
  String? _visitorData;

  void _resetClient() {
    _client = http.Client();
  }

  Future<http.Response> _postWithRetry(
    Uri url, {
    required Map<String, String> headers,
    required String body,
  }) async {
    Object? lastError;
    for (var attempt = 0; attempt < 3; attempt++) {
      try {
        return await _client
            .post(url, headers: headers, body: body)
            .timeout(const Duration(seconds: 15));
      } catch (e) {
        lastError = e;
        _resetClient();
        if (attempt < 2) {
          await Future.delayed(Duration(milliseconds: 250 * (attempt + 1)));
        }
      }
    }
    throw lastError ?? const HttpException('Network request failed');
  }

  Future<String> _ensureVisitorData({bool forceRefresh = false}) async {
    if (!forceRefresh && _visitorData != null && _visitorData!.isNotEmpty) {
      return _visitorData!;
    }
    http.Response? res;
    Object? lastError;
    for (var attempt = 0; attempt < 2; attempt++) {
      try {
        res = await _client
            .get(
              Uri.parse('https://music.youtube.com/'),
              headers: {
                'User-Agent': _webUa,
                'Accept-Language': 'en-US,en;q=0.9',
              },
            )
            .timeout(const Duration(seconds: 12));
        break;
      } catch (e) {
        lastError = e;
        _resetClient();
      }
    }
    if (res == null) {
      throw lastError ?? const HttpException('Failed to connect to YouTube Music');
    }
    if (res.statusCode >= 400) {
      throw Exception('Failed to load YouTube Music (${res.statusCode})');
    }
    final match = RegExp(r'"VISITOR_DATA"\s*:\s*"([^"]+)"').firstMatch(res.body);
    final vd = match?.group(1);
    if (vd == null || vd.isEmpty) {
      throw Exception('Could not obtain YouTube visitor ID');
    }
    _visitorData = vd;
    return vd;
  }

  Future<Map<String, dynamic>> _webRemixPost(
    String endpoint,
    Map<String, dynamic> payload,
  ) async {
    final vd = await _ensureVisitorData();
    final body = {
      ...payload,
      'context': {
        'client': {
          'clientName': 'WEB_REMIX',
          'clientVersion': _webRemixVersion,
          'hl': 'en',
          'gl': 'US',
          'visitorData': vd,
        },
      },
    };
    final res = await _postWithRetry(
      Uri.parse('https://music.youtube.com/youtubei/v1/$endpoint?prettyPrint=false'),
      headers: {
        'Content-Type': 'application/json',
        'User-Agent': _webUa,
        'X-YouTube-Client-Name': '67',
        'X-YouTube-Client-Version': _webRemixVersion,
        'X-Goog-Visitor-Id': vd,
        'Origin': 'https://music.youtube.com',
        'Referer': 'https://music.youtube.com/',
      },
      body: jsonEncode(body),
    );
    if (res.statusCode >= 400) {
      throw Exception('YouTube Music API error (${res.statusCode})');
    }
    return jsonDecode(res.body) as Map<String, dynamic>;
  }

  /// Resolves a direct audio stream URL using the VISIONOS InnerTube client + VISITOR_DATA.
  /// ExoPlayer (just_audio) streams this using standard HTTP Range headers, which avoids
  /// the 403 mid-song cutoff caused by `?range=` query parameters.
  Future<StreamInfo> resolveStream(String videoId) async {
    if (!RegExp(r'^[A-Za-z0-9_-]{11}$').hasMatch(videoId)) {
      throw Exception('Invalid track ID');
    }

    for (var attempt = 0; attempt < 2; attempt++) {
      final vd = await _ensureVisitorData(forceRefresh: attempt > 0);
      final body = {
        'videoId': videoId,
        'context': {
          'client': {
            'clientName': 'VISIONOS',
            'clientVersion': '1.02',
            'visitorData': vd,
            'deviceMake': 'Apple',
            'deviceModel': 'RealityDevice17,1',
            'osName': 'visionOS',
            'osVersion': '26.5.23O471',
          },
        },
      };
      final res = await _postWithRetry(
        Uri.parse('https://www.youtube.com/youtubei/v1/player?prettyPrint=false'),
        headers: {
          'Content-Type': 'application/json',
          'User-Agent': _visionOsUa,
          'X-YouTube-Client-Name': '101',
          'X-YouTube-Client-Version': '1.02',
          'X-Goog-Visitor-Id': vd,
        },
        body: jsonEncode(body),
      );

      if (res.statusCode >= 400) {
        if (attempt == 0) continue;
        throw Exception('Player request failed (${res.statusCode})');
      }

      final data = jsonDecode(res.body) as Map<String, dynamic>;
      final status = data['playabilityStatus']?['status'] as String?;
      if (status != 'OK') {
        final reason = data['playabilityStatus']?['reason'] as String? ?? status ?? 'Unplayable';
        if (attempt == 0 && status == 'LOGIN_REQUIRED') {
          continue;
        }
        throw Exception(reason);
      }

      final streamingData = data['streamingData'] as Map<String, dynamic>?;
      final formats = (streamingData?['adaptiveFormats'] as List?)
              ?.whereType<Map<String, dynamic>>()
              .toList() ??
          [];

      final audioFormats = formats.where((f) {
        final mime = f['mimeType'] as String? ?? '';
        final url = f['url'] as String? ?? '';
        return mime.startsWith('audio/') && url.isNotEmpty;
      }).toList();

      if (audioFormats.isEmpty) {
        throw Exception('No playable audio stream found');
      }

      // Prefer audio/mp4 (AAC) for broad Android ExoPlayer compatibility, highest bitrate first.
      audioFormats.sort((a, b) {
        final aMp4 = (a['mimeType'] as String? ?? '').startsWith('audio/mp4') ? 1 : 0;
        final bMp4 = (b['mimeType'] as String? ?? '').startsWith('audio/mp4') ? 1 : 0;
        if (aMp4 != bMp4) return bMp4.compareTo(aMp4);
        final aBit = (a['bitrate'] as num?)?.toInt() ?? 0;
        final bBit = (b['bitrate'] as num?)?.toInt() ?? 0;
        return bBit.compareTo(aBit);
      });

      final chosen = audioFormats.first;
      final url = chosen['url'] as String;
      final rawMime = (chosen['mimeType'] as String? ?? 'audio/mp4').split(';').first.trim();
      final contentLen = int.tryParse(chosen['contentLength']?.toString() ?? '');
      final details = data['videoDetails'] as Map<String, dynamic>?;
      final lenSec = int.tryParse(details?['lengthSeconds']?.toString() ?? '');
      final rawAuthor = (details?['author'] as String? ?? '').trim();
      final cleanAuthor = rawAuthor.endsWith(' - Topic')
          ? rawAuthor.substring(0, rawAuthor.length - 8).trim()
          : rawAuthor;
      final rawTitle = (details?['title'] as String? ?? '').trim();
      return StreamInfo(
        url: url,
        userAgent: _visionOsUa,
        mimeType: rawMime,
        contentLength: contentLen,
        duration: lenSec != null ? Duration(seconds: lenSec) : null,
        author: cleanAuthor.isNotEmpty ? cleanAuthor : null,
        title: rawTitle.isNotEmpty ? rawTitle : null,
      );
    }

    throw Exception('Could not resolve audio stream');
  }

  Future<List<HomeShelf>> getHomeShelves() async {
    final page = await _webRemixPost('browse', {'browseId': 'FEmusic_home'});
    final shelves = <HomeShelf>[];
    final shelfNodes = <Map<String, dynamic>>[];
    _findAll(page, 'musicCarouselShelfRenderer', shelfNodes);

    for (final shelf in shelfNodes) {
      final header = shelf['header']?['musicCarouselShelfBasicHeaderRenderer'];
      final title = _runs(header?['title']);
      if (title.isEmpty) continue;

      final contents = (shelf['contents'] as List?) ?? const [];
      final songs = <Track>[];
      final cards = <ShelfCard>[];

      for (final item in contents) {
        if (item is! Map<String, dynamic>) continue;
        final listItem = item['musicResponsiveListItemRenderer'] as Map<String, dynamic>?;
        if (listItem != null) {
          final track = _parseSong(listItem);
          if (track != null) songs.add(track);
          continue;
        }
        final twoRow = item['musicTwoRowItemRenderer'] as Map<String, dynamic>?;
        if (twoRow != null) {
          final card = _parseCard(twoRow);
          if (card != null) cards.add(card);
        }
      }

      if (songs.isNotEmpty || cards.isNotEmpty) {
        shelves.add(HomeShelf(title: title, songs: songs, cards: cards));
      }
    }
    return shelves;
  }

  Future<SearchResult> search(String query, {SearchFilter filter = SearchFilter.all}) async {
    final trimmed = query.trim();
    if (trimmed.isEmpty) return const SearchResult(songs: [], cards: []);

    final payload = <String, dynamic>{'query': trimmed};
    if (filter.params.isNotEmpty) {
      payload['params'] = filter.params;
    }

    final page = await _webRemixPost('search', payload);
    final items = <Map<String, dynamic>>[];
    _findAll(page, 'musicResponsiveListItemRenderer', items);

    final songs = <Track>[];
    final cards = <ShelfCard>[];
    final seenSongs = <String>{};
    final seenCards = <String>{};

    final prefix = switch (filter) {
      SearchFilter.artists => 'UC',
      SearchFilter.albums => 'MPRE',
      SearchFilter.playlists => 'VL',
      _ => '',
    };

    if (filter == SearchFilter.all || filter == SearchFilter.songs) {
      for (final item in items) {
        final track = _parseSong(item);
        if (track != null && seenSongs.add(track.videoId)) {
          songs.add(track);
        }
      }
    }

    if (filter != SearchFilter.songs) {
      // Hero card if present (e.g. top artist result)
      final heroes = <Map<String, dynamic>>[];
      _findAll(page, 'musicCardShelfRenderer', heroes);
      for (final hero in heroes) {
        final title = _runs(hero['title']);
        final id = (hero['title']?['runs'] as List?)
                ?.firstOrNull?['navigationEndpoint']?['browseEndpoint']?['browseId'] as String? ??
            hero['onTap']?['browseEndpoint']?['browseId'] as String?;
        if (title.isNotEmpty &&
            id != null &&
            (prefix.isEmpty || id.startsWith(prefix)) &&
            seenCards.add(id)) {
          cards.add(ShelfCard(
            title: title,
            subtitle: _runs(hero['subtitle']),
            browseId: id,
            thumbnail: _lastThumb(hero['thumbnail']?['musicThumbnailRenderer']?['thumbnail']),
          ));
        }
      }

      for (final item in items) {
        final browseId = item['navigationEndpoint']?['browseEndpoint']?['browseId'] as String?;
        if (browseId == null) continue;
        final validType = browseId.startsWith('MPRE') ||
            browseId.startsWith('VL') ||
            browseId.startsWith('UC');
        if (!validType) continue;
        if (prefix.isNotEmpty && !browseId.startsWith(prefix)) continue;
        if (!seenCards.add(browseId)) continue;

        final cols = (item['flexColumns'] as List?) ?? const [];
        final title = _colText(cols, 0);
        final sub = _colText(cols, 1);
        if (title.isNotEmpty) {
          cards.add(ShelfCard(
            title: title,
            subtitle: sub,
            browseId: browseId,
            thumbnail: _lastThumb(item['thumbnail']?['musicThumbnailRenderer']?['thumbnail']),
          ));
        }
      }

      final twoRows = <Map<String, dynamic>>[];
      _findAll(page, 'musicTwoRowItemRenderer', twoRows);
      for (final twoRow in twoRows) {
        final card = _parseCard(twoRow);
        if (card == null || card.browseId == null) continue;
        if (prefix.isNotEmpty && !card.browseId!.startsWith(prefix)) continue;
        if (seenCards.add(card.browseId!)) {
          cards.add(card);
        }
      }
    }

    return SearchResult(songs: songs, cards: cards);
  }

  Future<List<Track>> getBrowseTracks(String browseId, {String? fallbackSubtitle, String? fallbackThumb}) async {
    final page = await _webRemixPost('browse', {'browseId': browseId});
    final items = <Map<String, dynamic>>[];
    final playlists = <Map<String, dynamic>>[];
    _findAll(page, 'musicPlaylistShelfRenderer', playlists);
    final root = playlists.isNotEmpty ? playlists.first : page;
    _findAll(root, 'musicResponsiveListItemRenderer', items);

    final tracks = <Track>[];
    final seen = <String>{};
    for (final item in items) {
      final track = _parseSong(
        item,
        fallbackArtist: fallbackSubtitle,
        fallbackThumb: fallbackThumb,
      );
      if (track != null && seen.add(track.videoId)) {
        tracks.add(track);
      }
    }
    return tracks;
  }

  Future<List<Track>> getUpNextRadio(String videoId) async {
    final page = await _webRemixPost('next', {
      'videoId': videoId,
      'enablePersistentPlaylistPanel': true,
      'isAudioOnly': true,
    });
    final panels = <Map<String, dynamic>>[];
    _findAll(page, 'playlistPanelVideoRenderer', panels);
    final tracks = <Track>[];
    final seen = <String>{videoId};
    for (final p in panels) {
      final vid = p['videoId'] as String?;
      if (vid == null || !seen.add(vid)) continue;
      final title = _runs(p['title']);
      if (title.isEmpty) continue;
      final byline = _runs(p['longBylineText']).isNotEmpty
          ? _runs(p['longBylineText'])
          : _runs(p['shortBylineText']);
      final parts = byline.split(' • ');
      final artist = parts.isNotEmpty && parts[0].isNotEmpty ? parts[0] : 'YouTube Music';
      final album = parts.length > 1 ? parts[1] : '';
      final duration = _runs(p['lengthText']);
      final thumb = _lastThumb(p['thumbnail']);
      tracks.add(Track(
        videoId: vid,
        title: title,
        artist: artist,
        album: album,
        duration: duration,
        thumbnail: thumb,
      ));
    }
    return tracks;
  }

  /// Fetches related/similar tracks for YT Music-style radio & autoplay,
  /// falling back to a song search if the Up Next panel is empty.
  Future<List<Track>> getRelatedTracks(Track seed) async {
    try {
      final radio = await getUpNextRadio(seed.videoId);
      if (radio.isNotEmpty) return radio;
    } catch (_) {}

    try {
      final query = '${seed.artist} ${seed.title}'.trim();
      if (query.isNotEmpty) {
        final res = await search(query, filter: SearchFilter.songs);
        return res.songs.where((t) => t.videoId != seed.videoId).toList();
      }
    } catch (_) {}

    return const [];
  }

  /// Fetches synced or plain lyrics directly from YouTube Music's Lyrics tab.
  Future<LyricsData?> getNativeLyrics(String videoId) async {
    try {
      final nextPage = await _webRemixPost('next', {
        'videoId': videoId,
        'enablePersistentPlaylistPanel': true,
        'isAudioOnly': true,
      });
      final browseIds = <String>[];
      _findStrings(nextPage, 'browseId', browseIds);
      final lyricsId = browseIds.firstWhere(
        (id) => id.startsWith('MPLYt') && id.length > 5,
        orElse: () => '',
      );
      if (lyricsId.isEmpty) return null;

      final page = await _webRemixPost('browse', {'browseId': lyricsId});
      final timedGroups = <dynamic>[];
      _findValues(page, 'timedLyricsData', timedGroups);
      for (final group in timedGroups) {
        if (group is! List) continue;
        final lines = <LyricLine>[];
        for (final row in group) {
          if (row is! Map<String, dynamic>) continue;
          final text = (row['lyricLine'] as String? ?? '').trim();
          if (text.isEmpty) continue;
          final msRaw = row['cueRange']?['startTimeMilliseconds'];
          final ms = int.tryParse(msRaw?.toString() ?? '') ?? 0;
          lines.add(LyricLine(
            time: Duration(milliseconds: ms),
            text: text,
          ));
        }
        if (lines.isNotEmpty) {
          return LyricsData(source: 'YouTube Music', synced: true, lines: lines);
        }
      }

      final descNodes = <Map<String, dynamic>>[];
      _findAll(page, 'musicDescriptionShelfRenderer', descNodes);
      for (final node in descNodes) {
        final text = _runs(node['description']);
        if (text.trim().isNotEmpty) {
          final lines = text
              .split('\n')
              .map((l) => l.trim())
              .where((l) => l.isNotEmpty)
              .map((l) => LyricLine(time: Duration.zero, text: l))
              .toList();
          if (lines.isNotEmpty) {
            return LyricsData(source: 'YouTube Music', synced: false, lines: lines);
          }
        }
      }
    } catch (_) {}
    return null;
  }

  static void _findStrings(dynamic node, String key, List<String> out) {
    if (node is Map<String, dynamic>) {
      for (final entry in node.entries) {
        if (entry.key == key && entry.value is String) {
          out.add(entry.value as String);
        } else {
          _findStrings(entry.value, key, out);
        }
      }
    } else if (node is List) {
      for (final item in node) {
        _findStrings(item, key, out);
      }
    }
  }

  static void _findValues(dynamic node, String key, List<dynamic> out) {
    if (node is Map<String, dynamic>) {
      for (final entry in node.entries) {
        if (entry.key == key) {
          out.add(entry.value);
        } else {
          _findValues(entry.value, key, out);
        }
      }
    } else if (node is List) {
      for (final item in node) {
        _findValues(item, key, out);
      }
    }
  }

  Track? _parseSong(
    Map<String, dynamic> item, {
    String? fallbackArtist,
    String? fallbackThumb,
  }) {
    final videoId = item['playlistItemData']?['videoId'] as String? ??
        item['navigationEndpoint']?['watchEndpoint']?['videoId'] as String? ??
        item['overlay']?['musicItemThumbnailOverlayRenderer']?['content']
            ?['musicPlayButtonRenderer']?['playNavigationEndpoint']
            ?['watchEndpoint']?['videoId'] as String?;
    if (videoId == null || !RegExp(r'^[A-Za-z0-9_-]{11}$').hasMatch(videoId)) {
      return null;
    }
    final cols = (item['flexColumns'] as List?) ?? const [];
    final title = _colText(cols, 0);
    if (title.isEmpty) return null;

    final col1 = _colText(cols, 1);
    final parts = col1.split(' • ').map((e) => e.trim()).where((e) => e.isNotEmpty).toList();
    // Skip leading type label like "Song", "Video"
    if (parts.isNotEmpty && (parts[0] == 'Song' || parts[0] == 'Video')) {
      parts.removeAt(0);
    }
    String duration = '';
    if (parts.isNotEmpty && RegExp(r'^\d+:\d{2}(:\d{2})?$').hasMatch(parts.last)) {
      duration = parts.removeLast();
    }
    if (duration.isEmpty) {
      final fixedCols = (item['fixedColumns'] as List?) ?? const [];
      if (fixedCols.isNotEmpty) {
        duration = _runs(fixedCols[0]?['musicResponsiveListItemFixedColumnRenderer']?['text']);
      }
    }
    final artist = parts.isNotEmpty ? parts[0] : (fallbackArtist ?? 'YouTube Music');
    final album = parts.length > 1 ? parts[1] : '';
    final thumb =
        _lastThumb(item['thumbnail']?['musicThumbnailRenderer']?['thumbnail']) ?? fallbackThumb;

    return Track(
      videoId: videoId,
      title: title,
      artist: artist,
      album: album,
      duration: duration,
      thumbnail: thumb,
    );
  }

  ShelfCard? _parseCard(Map<String, dynamic> twoRow) {
    final title = _runs(twoRow['title']);
    if (title.isEmpty) return null;
    final subtitle = _runs(twoRow['subtitle']);
    final nav = twoRow['navigationEndpoint'] as Map<String, dynamic>?;
    final browseId = nav?['browseEndpoint']?['browseId'] as String?;
    final videoId = nav?['watchEndpoint']?['videoId'] as String?;
    if (browseId == null && videoId == null) return null;

    return ShelfCard(
      title: title,
      subtitle: subtitle,
      thumbnail: _lastThumb(twoRow['thumbnailRenderer']?['musicThumbnailRenderer']?['thumbnail']),
      browseId: browseId,
      videoId: videoId,
    );
  }

  static String _colText(List cols, int index) {
    if (index >= cols.length) return '';
    return _runs(cols[index]?['musicResponsiveListItemFlexColumnRenderer']?['text']);
  }

  static String _runs(dynamic v) {
    if (v is! Map<String, dynamic>) return '';
    final runs = v['runs'];
    if (runs is! List) return '';
    return runs.map((r) => (r is Map ? r['text']?.toString() ?? '' : '')).join();
  }

  static String? _lastThumb(dynamic v) {
    if (v is! Map<String, dynamic>) return null;
    final list = v['thumbnails'];
    if (list is! List || list.isEmpty) return null;
    final last = list.last;
    return last is Map ? last['url'] as String? : null;
  }

  static void _findAll(dynamic node, String key, List<Map<String, dynamic>> out) {
    if (node is Map<String, dynamic>) {
      for (final entry in node.entries) {
        if (entry.key == key && entry.value is Map<String, dynamic>) {
          out.add(entry.value as Map<String, dynamic>);
        } else {
          _findAll(entry.value, key, out);
        }
      }
    } else if (node is List) {
      for (final item in node) {
        _findAll(item, key, out);
      }
    }
  }
}
