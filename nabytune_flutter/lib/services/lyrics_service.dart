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

  Future<LyricsData?> fetchLyrics(Track track) async {
    final cached = _cache[track.videoId];
    if (cached != null) return cached;

    LyricsData? result;
    final artist = track.artist == 'YouTube Music' ? '' : track.artist;

    // Build title candidates (e.g. "夏霞 - Summer haze" -> ["夏霞 - Summer haze", "夏霞", "Summer haze"])
    final titles = _titleCandidates(track.title);

    // 1. Try LRCLIB exact/search with each title candidate (has best synced LRC timestamps)
    for (final t in titles) {
      if (artist.isNotEmpty) {
        result = await _fromLrclibGet(t, artist, track) ??
            await _fromLrclibSearch('$t $artist');
        if (result != null) break;
      }
    }

    // 2. Try YouTube Music's own native timed/plain lyrics
    result ??= await YouTubeService.instance.getNativeLyrics(track.videoId);

    // 3. Fallback: search LRCLIB by title alone
    if (result == null) {
      for (final t in titles) {
        result = await _fromLrclibSearch(t);
        if (result != null) break;
      }
    }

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

  Future<LyricsData?> _fromLrclibGet(String title, String artist, Track track) async {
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
      return _parseLrclibItem(data);
    } catch (_) {
      return null;
    }
  }

  Future<LyricsData?> _fromLrclibSearch(String query) async {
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

      for (final item in list.whereType<Map<String, dynamic>>()) {
        final parsed = _parseLrclibItem(item);
        if (parsed != null && parsed.synced) return parsed;
      }
      for (final item in list.whereType<Map<String, dynamic>>()) {
        final parsed = _parseLrclibItem(item);
        if (parsed != null) return parsed;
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
