import 'dart:convert';
import 'package:http/http.dart' as http;
import '../models/track.dart';
import '../utils/romaji.dart';
import 'youtube_service.dart';

class LyricsService {
  LyricsService._();
  static final LyricsService instance = LyricsService._();

  final http.Client _client = http.Client();
  final Map<String, LyricsData> _cache = {};

  static final RegExp _instrumentalTitle = RegExp(
    r'\b(instrumental|off\s*vocal|karaoke|minus\s*one|no\s*vocal|bgm)\b',
    caseSensitive: false,
  );

  Future<LyricsData?> fetchLyrics(Track track) async {
    final cached = _cache[track.videoId];
    if (cached != null) return cached;

    // Never show lyrics for explicitly instrumental / off-vocal tracks
    if (_instrumentalTitle.hasMatch(track.title)) {
      return null;
    }

    final artist = track.artist == 'YouTube Music' ? '' : track.artist.trim();
    final titles = _titleCandidates(track.title);
    LyricsData? result;

    // 1. Try LRCLIB exact/search with strict title + artist + duration validation
    if (artist.isNotEmpty) {
      for (final t in titles) {
        final exact = await _fromLrclibGet(t, artist, track);
        if (exact != null) {
          if (exact.isInstrumental) return null;
          result = exact.data;
          break;
        }

        final searched = await _fromLrclibSearch(
          '$t $artist',
          expectedTitles: titles,
          expectedArtist: artist,
          expectedDurationSec: track.parsedDuration?.inSeconds,
        );
        if (searched != null) {
          if (searched.isInstrumental) return null;
          result = searched.data;
          break;
        }
      }
    }

    // 2. Fallback: YouTube Music's own native timed/plain lyrics (always tied to this videoId)
    result ??= await YouTubeService.instance.getNativeLyrics(track.videoId);

    // Note: We intentionally DO NOT fall back to title-only LRCLIB searches because
    // that matches unrelated vocal songs when playing instrumental/OST tracks.

    if (result != null) {
      result = await _withRomaji(result);
      if (result != null) {
        _cache[track.videoId] = result;
      }
    }
    return result;
  }

  Future<LyricsData?> _withRomaji(LyricsData? data) async {
    if (data == null) return null;
    final lines = <LyricLine>[];
    for (final l in data.lines) {
      lines.add(LyricLine(
        time: l.time,
        text: l.text,
        romaji: l.romaji ?? await RomajiConverter.romanizeAsync(l.text),
      ));
    }
    return LyricsData(source: data.source, synced: data.synced, lines: lines);
  }

  List<String> _titleCandidates(String rawTitle) {
    final cleaned = _cleanTitle(rawTitle);
    final out = <String>[];
    void add(String s) {
      final t = s.trim();
      if (t.isNotEmpty && !out.contains(t)) out.add(t);
    }

    add(cleaned);
    if (cleaned.contains(' - ')) {
      for (final part in cleaned.split(' - ')) {
        add(part);
      }
    }
    if (cleaned.contains(' / ')) {
      for (final part in cleaned.split(' / ')) {
        add(part);
      }
    }
    return out;
  }

  static String _norm(String s) => s
      .toLowerCase()
      .replaceAll(RegExp(r'[^\p{L}\p{N}]+', unicode: true), ' ')
      .trim();

  static bool _matchesTitle(String candidateTitle, List<String> expectedTitles) {
    final cand = _norm(candidateTitle);
    if (cand.isEmpty) return false;
    for (final expRaw in expectedTitles) {
      final exp = _norm(expRaw);
      if (exp.isEmpty) continue;
      if (cand == exp || cand.contains(exp) || exp.contains(cand)) {
        return true;
      }
    }
    return false;
  }

  static bool _matchesArtist(String candidateArtist, String expectedArtist) {
    final cand = _norm(candidateArtist);
    final exp = _norm(expectedArtist);
    if (cand.isEmpty || exp.isEmpty) return false;
    if (cand == exp || cand.contains(exp) || exp.contains(cand)) {
      return true;
    }
    // Split multi-artist strings like "Kegani & Keita Haga" or "A, B feat. C"
    final parts = expectedArtist
        .split(RegExp(r'\s*(?:&|,|/|×|\bfeat\.?|\bft\.?|\bx\b|\band\b)\s*', caseSensitive: false))
        .map(_norm)
        .where((p) => p.length >= 2)
        .toList();
    for (final p in parts) {
      if (cand.contains(p)) return true;
    }
    return false;
  }

  static bool _matchesDuration(dynamic candDuration, int? expectedSec) {
    if (expectedSec == null || expectedSec <= 0) return true;
    final candSec = (candDuration is num) ? candDuration.round() : int.tryParse('$candDuration');
    if (candSec == null || candSec <= 0) return true;
    return (candSec - expectedSec).abs() <= 12;
  }

  Future<_LrclibMatch?> _fromLrclibGet(String title, String artist, Track track) async {
    try {
      final params = <String, String>{
        'track_name': title,
        'artist_name': artist,
      };
      if (track.album.isNotEmpty) {
        params['album_name'] = track.album;
      }
      final dur = track.parsedDuration?.inSeconds;
      if (dur != null && dur > 0) {
        params['duration'] = dur.toString();
      }

      final uri = Uri.https('lrclib.net', '/api/get', params);
      final res = await _client
          .get(uri, headers: {'User-Agent': 'NabyTune-Android/0.4.1'})
          .timeout(const Duration(seconds: 8));
      if (res.statusCode != 200) return null;
      final data = jsonDecode(res.body) as Map<String, dynamic>;
      if (!_matchesArtist(data['artistName']?.toString() ?? '', artist)) {
        return null;
      }
      if (data['instrumental'] == true) {
        return const _LrclibMatch(isInstrumental: true);
      }
      final parsed = _parseLrclibItem(data);
      return parsed != null ? _LrclibMatch(data: parsed) : null;
    } catch (_) {
      return null;
    }
  }

  Future<_LrclibMatch?> _fromLrclibSearch(
    String query, {
    required List<String> expectedTitles,
    required String expectedArtist,
    int? expectedDurationSec,
  }) async {
    try {
      final q = query.trim();
      if (q.isEmpty) return null;
      final uri = Uri.https('lrclib.net', '/api/search', {'q': q});
      final res = await _client
          .get(uri, headers: {'User-Agent': 'NabyTune-Android/0.4.1'})
          .timeout(const Duration(seconds: 8));
      if (res.statusCode != 200) return null;
      final list = jsonDecode(res.body);
      if (list is! List || list.isEmpty) return null;

      final valid = list.whereType<Map<String, dynamic>>().where((item) {
        final title = item['trackName']?.toString() ?? item['name']?.toString() ?? '';
        final artist = item['artistName']?.toString() ?? '';
        return _matchesTitle(title, expectedTitles) &&
            _matchesArtist(artist, expectedArtist) &&
            _matchesDuration(item['duration'], expectedDurationSec);
      }).toList();

      if (valid.isEmpty) return null;

      // Prefer synced vocal match; if only instrumental matches exist, report instrumental
      for (final item in valid) {
        if (item['instrumental'] == true) continue;
        final parsed = _parseLrclibItem(item);
        if (parsed != null && parsed.synced) return _LrclibMatch(data: parsed);
      }
      for (final item in valid) {
        if (item['instrumental'] == true) continue;
        final parsed = _parseLrclibItem(item);
        if (parsed != null) return _LrclibMatch(data: parsed);
      }
      if (valid.any((item) => item['instrumental'] == true)) {
        return const _LrclibMatch(isInstrumental: true);
      }
      return null;
    } catch (_) {
      return null;
    }
  }

  LyricsData? _parseLrclibItem(Map<String, dynamic> data) {
    final syncedLrc = data['syncedLyrics'] as String?;
    if (syncedLrc != null && syncedLrc.trim().isNotEmpty) {
      final lines = _parseLrc(syncedLrc);
      if (lines.isNotEmpty) {
        return LyricsData(source: 'LRCLIB', synced: true, lines: lines);
      }
    }
    final plain = data['plainLyrics'] as String?;
    if (plain != null && plain.trim().isNotEmpty) {
      final lines = plain
          .split('\n')
          .map((l) => l.trim())
          .where((l) => l.isNotEmpty)
          .map((l) => LyricLine(
                time: Duration.zero,
                text: l,
              ))
          .toList();
      if (lines.isNotEmpty) {
        return LyricsData(source: 'LRCLIB', synced: false, lines: lines);
      }
    }
    return null;
  }

  static final RegExp _lrcLine = RegExp(r'^\[(\d{1,2}):(\d{2})(?:\.(\d{1,3}))?\](.*)$');

  List<LyricLine> _parseLrc(String lrc) {
    final lines = <LyricLine>[];
    for (final raw in lrc.split('\n')) {
      final m = _lrcLine.firstMatch(raw.trim());
      if (m == null) continue;
      final min = int.tryParse(m.group(1)!) ?? 0;
      final sec = int.tryParse(m.group(2)!) ?? 0;
      final fracStr = m.group(3) ?? '0';
      final ms = fracStr.length == 1
          ? int.parse(fracStr) * 100
          : fracStr.length == 2
              ? int.parse(fracStr) * 10
              : int.parse(fracStr.substring(0, 3));
      final text = m.group(4)?.trim() ?? '';
      if (text.isEmpty) continue;
      lines.add(LyricLine(
        time: Duration(minutes: min, seconds: sec, milliseconds: ms),
        text: text,
      ));
    }
    lines.sort((a, b) => a.time.compareTo(b.time));
    return lines;
  }

  String _cleanTitle(String title) {
    return title
        .replaceAll(RegExp(r'\s*[\(\[](Official|Audio|Lyrics|MV|M/V|HD|4K|Visualizer|Piano ver\.|Acoustic ver\.).*?[\)\]]', caseSensitive: false), '')
        .trim();
  }
}

class _LrclibMatch {
  const _LrclibMatch({this.data, this.isInstrumental = false});
  final LyricsData? data;
  final bool isInstrumental;
}
