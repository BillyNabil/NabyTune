import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'package:flutter/foundation.dart';
import 'package:http/http.dart' as http;
import 'package:shared_preferences/shared_preferences.dart';
import '../models/track.dart';
import 'youtube_service.dart';

enum LosslessQuality {
  cd('lossless', 'CD · 16-bit'),
  hiRes('hi-res', 'Hi-Res · 24-bit');

  const LosslessQuality(this.apiValue, this.label);
  final String apiValue;
  final String label;
}

class LosslessAddon {
  const LosslessAddon({
    required this.id,
    required this.name,
    required this.version,
    required this.baseUrl,
    this.description = '',
    this.icon = '',
    this.resources = const [],
  });

  final String id;
  final String name;
  final String version;
  final String baseUrl;
  final String description;
  final String icon;
  final List<String> resources;

  Map<String, dynamic> toJson() => {
        'id': id,
        'name': name,
        'version': version,
        'baseUrl': baseUrl,
        'description': description,
        'icon': icon,
        'resources': resources,
      };

  factory LosslessAddon.fromJson(Map<String, dynamic> json) => LosslessAddon(
        id: json['id'] as String? ?? '',
        name: json['name'] as String? ?? 'Lossless Addon',
        version: json['version'] as String? ?? '1.0.0',
        baseUrl: json['baseUrl'] as String? ?? '',
        description: json['description'] as String? ?? '',
        icon: json['icon'] as String? ?? '',
        resources: (json['resources'] as List?)
                ?.map((e) => e.toString())
                .toList() ??
            const [],
      );
}

class LosslessStreamResult {
  const LosslessStreamResult({
    required this.streamInfo,
    required this.addon,
    required this.format,
    required this.bitDepth,
    required this.sampleRate,
  });

  final StreamInfo streamInfo;
  final LosslessAddon addon;
  final String format;
  final int bitDepth;
  final int sampleRate;

  String get sampleRateLabel {
    if (sampleRate <= 0) return '44.1 kHz';
    if (sampleRate % 1000 == 0) {
      return '${sampleRate ~/ 1000} kHz';
    }
    return '${(sampleRate / 1000).toStringAsFixed(1)} kHz';
  }

  String get badgeLabel {
    final fmt = format.toUpperCase();
    if (fmt == 'MP3') return 'MP3 320 kbps';
    return '$fmt $bitDepth-bit/$sampleRateLabel';
  }

  String get statusLabel => 'Now playing $badgeLabel from ${addon.name}';
}

class LosslessAddonService extends ChangeNotifier {
  LosslessAddonService._();
  static final LosslessAddonService instance = LosslessAddonService._();

  static const _kEnabled = 'nabytune_lossless_enabled';
  static const _kQuality = 'nabytune_lossless_quality';
  static const _kAddons = 'nabytune_lossless_addons';

  SharedPreferences? _prefs;
  bool _enabled = false;
  LosslessQuality _quality = LosslessQuality.hiRes;
  final List<LosslessAddon> _addons = [];
  http.Client _client = http.Client();

  bool get enabled => _enabled;
  LosslessQuality get quality => _quality;
  List<LosslessAddon> get addons => List.unmodifiable(_addons);
  bool get isReady => _enabled && _addons.isNotEmpty;

  Future<void> init() async {
    _prefs = await SharedPreferences.getInstance();
    _enabled = _prefs?.getBool(_kEnabled) ?? false;
    final qStr = _prefs?.getString(_kQuality);
    if (qStr == LosslessQuality.cd.name) {
      _quality = LosslessQuality.cd;
    } else {
      _quality = LosslessQuality.hiRes;
    }

    final rawAddons = _prefs?.getString(_kAddons);
    if (rawAddons != null && rawAddons.isNotEmpty) {
      try {
        final decoded = jsonDecode(rawAddons);
        if (decoded is List) {
          _addons
            ..clear()
            ..addAll(
              decoded
                  .whereType<Map<String, dynamic>>()
                  .map(LosslessAddon.fromJson)
                  .where((a) => a.baseUrl.isNotEmpty),
            );
        }
      } catch (_) {}
    }
    notifyListeners();
  }

  Future<void> setEnabled(bool value) async {
    if (_enabled == value) return;
    _enabled = value;
    notifyListeners();
    await _prefs?.setBool(_kEnabled, value);
  }

  Future<void> setQuality(LosslessQuality value) async {
    if (_quality == value) return;
    _quality = value;
    notifyListeners();
    await _prefs?.setString(_kQuality, value.name);
  }

  String _normalizeBaseUrl(String input) {
    var url = input.trim();
    if (url.isEmpty) {
      throw const FormatException('Please enter an addon address');
    }
    if (!url.startsWith('http://') && !url.startsWith('https://')) {
      url = 'https://$url';
    }
    if (url.endsWith('/manifest.json')) {
      url = url.substring(0, url.length - '/manifest.json'.length);
    }
    while (url.endsWith('/')) {
      url = url.substring(0, url.length - 1);
    }
    final uri = Uri.tryParse(url);
    if (uri == null ||
        (uri.scheme != 'http' && uri.scheme != 'https') ||
        uri.host.isEmpty) {
      throw const FormatException('Invalid addon URL');
    }
    return url;
  }

  Future<LosslessAddon> addAddon(String rawUrl) async {
    final baseUrl = _normalizeBaseUrl(rawUrl);
    final manifestUri = Uri.parse('$baseUrl/manifest.json');

    http.Response res;
    try {
      res = await _client
          .get(manifestUri, headers: {'Accept': 'application/json'})
          .timeout(const Duration(seconds: 10));
    } on TimeoutException {
      throw Exception('Addon timed out while loading manifest');
    } catch (e) {
      _client = http.Client();
      throw Exception('Could not connect to addon: $e');
    }

    if (res.statusCode >= 400) {
      throw Exception('Addon returned HTTP ${res.statusCode}');
    }

    final dynamic decoded;
    try {
      decoded = jsonDecode(res.body);
    } catch (_) {
      throw Exception('Addon manifest is not valid JSON');
    }
    if (decoded is! Map<String, dynamic>) {
      throw Exception('Invalid addon manifest format');
    }

    final name = (decoded['name'] as String?)?.trim();
    final id = (decoded['id'] as String?)?.trim();
    final version = (decoded['version'] as String?)?.trim();
    if (name == null || name.isEmpty) {
      throw Exception('Addon manifest is missing a name');
    }

    final addon = LosslessAddon(
      id: (id != null && id.isNotEmpty) ? id : baseUrl,
      name: name,
      version: (version != null && version.isNotEmpty) ? version : '1.0.0',
      baseUrl: baseUrl,
      description: (decoded['description'] as String?) ?? '',
      icon: (decoded['icon'] as String?) ?? '',
      resources: (decoded['resources'] as List?)
              ?.map((e) => e.toString())
              .toList() ??
          const [],
    );

    final wasEmpty = _addons.isEmpty;
    final existingIdx = _addons.indexWhere(
      (a) => a.baseUrl == addon.baseUrl || (addon.id.isNotEmpty && a.id == addon.id),
    );
    if (existingIdx >= 0) {
      _addons[existingIdx] = addon;
    } else {
      _addons.add(addon);
    }

    if (wasEmpty && !_enabled) {
      _enabled = true;
      await _prefs?.setBool(_kEnabled, true);
    }

    notifyListeners();
    await _saveAddons();
    return addon;
  }

  Future<void> removeAddon(String baseUrl) async {
    final prevLen = _addons.length;
    _addons.removeWhere((a) => a.baseUrl == baseUrl);
    if (_addons.length == prevLen) return;
    notifyListeners();
    await _saveAddons();
  }

  Future<void> _saveAddons() async {
    await _prefs?.setString(
      _kAddons,
      jsonEncode(_addons.map((a) => a.toJson()).toList()),
    );
  }

  /// Attempts to resolve a lossless stream from installed addons.
  /// Returns `null` if lossless is disabled, no addons are installed,
  /// or no addon could match/stream the track (caller falls back to YouTube).
  Future<LosslessStreamResult?> resolveLosslessStream(Track track) async {
    if (!_enabled || _addons.isEmpty) return null;

    for (final addon in List<LosslessAddon>.from(_addons)) {
      try {
        final itemId = await _resolveTrackId(addon, track);
        if (itemId == null || itemId.isEmpty) continue;

        final result = await _fetchStream(addon, itemId, track);
        if (result != null) return result;
      } catch (e) {
        debugPrint('Lossless addon ${addon.name} failed for "${track.title}": $e');
      }
    }
    return null;
  }

  Future<String?> _resolveTrackId(LosslessAddon addon, Track track) async {
    final cleanTitle = _cleanQueryPart(track.title);
    final cleanArtist = _cleanArtist(track.artist);

    // 1. Try /resolve endpoint first if supported (or unspecified)
    if (addon.resources.isEmpty || addon.resources.contains('resolve')) {
      final queryParams = <String, String>{
        'title': cleanTitle,
        if (cleanArtist.isNotEmpty) 'artist': cleanArtist,
        if (track.album.isNotEmpty) 'album': track.album,
      };
      final resolveUri = Uri.parse('${addon.baseUrl}/resolve')
          .replace(queryParameters: queryParams);
      try {
        final res = await _client
            .get(resolveUri, headers: {'Accept': 'application/json'})
            .timeout(const Duration(seconds: 8));
        if (res.statusCode == 200) {
          final data = jsonDecode(res.body);
          if (data is Map<String, dynamic>) {
            final item = data['item'];
            if (item is Map<String, dynamic>) {
              final id = item['id']?.toString();
              if (id != null && id.isNotEmpty) return id;
            }
            final directId = data['id']?.toString();
            if (directId != null && directId.isNotEmpty) return directId;
          }
        }
      } catch (_) {}
    }

    // 2. Fallback to /search?q=...&type=track
    if (addon.resources.isEmpty || addon.resources.contains('search')) {
      final q = [cleanArtist, cleanTitle].where((s) => s.isNotEmpty).join(' ');
      if (q.isEmpty) return null;
      final searchUri = Uri.parse('${addon.baseUrl}/search').replace(
        queryParameters: {'q': q, 'type': 'track'},
      );
      try {
        final res = await _client
            .get(searchUri, headers: {'Accept': 'application/json'})
            .timeout(const Duration(seconds: 8));
        if (res.statusCode == 200) {
          final data = jsonDecode(res.body);
          if (data is Map<String, dynamic>) {
            final tracks = data['tracks'];
            if (tracks is List && tracks.isNotEmpty) {
              return _pickBestSearchMatch(tracks, cleanTitle, cleanArtist);
            }
          }
        }
      } catch (_) {}
    }

    return null;
  }

  String? _pickBestSearchMatch(
    List<dynamic> candidates,
    String targetTitle,
    String targetArtist,
  ) {
    final normTitle = targetTitle.toLowerCase();
    final normArtist = targetArtist.toLowerCase();

    Map<String, dynamic>? best;
    var bestScore = -1;

    for (final raw in candidates) {
      if (raw is! Map<String, dynamic>) continue;
      final id = raw['id']?.toString() ?? '';
      if (id.isEmpty) continue;

      final t = (raw['title']?.toString() ?? '').toLowerCase();
      final a = (raw['artist']?.toString() ?? '').toLowerCase();

      var score = 0;
      if (t == normTitle) {
        score += 5;
      } else if (t.contains(normTitle) || normTitle.contains(t)) {
        score += 3;
      }

      if (normArtist.isNotEmpty) {
        if (a == normArtist) {
          score += 4;
        } else if (a.contains(normArtist) || normArtist.contains(a)) {
          score += 2;
        }
      }

      if (score > bestScore) {
        bestScore = score;
        best = raw;
      }
    }

    if (bestScore >= 3 && best != null) {
      return best['id']?.toString();
    }
    return null;
  }

  Future<LosslessStreamResult?> _fetchStream(
    LosslessAddon addon,
    String itemId,
    Track track,
  ) async {
    final streamUri = Uri.parse('${addon.baseUrl}/stream/$itemId').replace(
      queryParameters: {'quality': _quality.apiValue},
    );
    final res = await _client
        .get(streamUri, headers: {'Accept': 'application/json'})
        .timeout(const Duration(seconds: 10));
    if (res.statusCode >= 400) return null;

    final data = jsonDecode(res.body);
    if (data is! Map<String, dynamic>) return null;
    if (data['encrypted'] == true) return null;

    final streamUrl = data['url']?.toString() ?? '';
    if (streamUrl.isEmpty) return null;

    final format = (data['format']?.toString() ?? 'flac').toLowerCase();
    final bitDepth = (data['bitDepth'] as num?)?.toInt() ?? 16;
    final sampleRate = (data['sampleRate'] as num?)?.toInt() ?? 44100;

    final mimeType = switch (format) {
      'flac' => 'audio/flac',
      'mp3' => 'audio/mpeg',
      'aac' || 'm4a' => 'audio/mp4',
      _ => 'audio/flac',
    };

    // Probe content-length via HEAD so AudioProxyServer can cache/seek cleanly
    var contentLength = (data['contentLength'] as num?)?.toInt();
    contentLength ??= await _probeContentLength(streamUrl);

    return LosslessStreamResult(
      streamInfo: StreamInfo(
        url: streamUrl,
        userAgent: 'NabyTune/1.0',
        mimeType: mimeType,
        contentLength: contentLength,
        duration: track.parsedDuration,
        author: track.artist,
        title: track.title,
      ),
      addon: addon,
      format: format.toUpperCase(),
      bitDepth: bitDepth,
      sampleRate: sampleRate,
    );
  }

  Future<int?> _probeContentLength(String url) async {
    try {
      final res = await _client
          .head(Uri.parse(url))
          .timeout(const Duration(seconds: 4));
      if (res.statusCode < 400) {
        final cl = res.headers[HttpHeaders.contentLengthHeader];
        if (cl != null) return int.tryParse(cl);
      }
    } catch (_) {}
    return null;
  }

  String _cleanQueryPart(String raw) {
    return raw
        .replaceAll(RegExp(r'\s*[\(\[](?:official\s*(?:music\s*)?video|audio|lyrics?|mv|hd|4k)[\)\]]', caseSensitive: false), '')
        .trim();
  }

  String _cleanArtist(String raw) {
    final cleaned = raw
        .replaceAll(RegExp(r'\s*-\s*Topic$', caseSensitive: false), '')
        .trim();
    if (cleaned.toLowerCase() == 'youtube music' ||
        cleaned.toLowerCase() == 'unknown artist') {
      return '';
    }
    return cleaned;
  }
}
