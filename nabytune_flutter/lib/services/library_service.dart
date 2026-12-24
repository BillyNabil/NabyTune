import 'dart:convert';
import 'dart:ui' as ui;
import 'package:flutter/material.dart';
import 'package:http/http.dart' as http;
import 'package:shared_preferences/shared_preferences.dart';
import '../models/playlist.dart';
import '../models/track.dart';

class LibraryService extends ChangeNotifier {
  LibraryService._();
  static final LibraryService instance = LibraryService._();

  static const _kLiked = 'nabytune_liked';
  static const _kPlaylists = 'nabytune_playlists';
  static const _kHistory = 'nabytune_history';
  static const _kSearchHistory = 'nabytune_search_history';
  static const _kAccent = 'nabytune_accent';
  static const _kShowRomaji = 'nabytune_show_romaji';
  static const _kFollowCover = 'nabytune_follow_cover';
  static const _kAutoPlay = 'nabytune_autoplay';

  static const List<({String name, int color})> accentPresets = [
    (name: 'Lime', color: 0xFFC6F24E),
    (name: 'Mint', color: 0xFF3DDC97),
    (name: 'Sky', color: 0xFF4CC2FF),
    (name: 'Lavender', color: 0xFFA99BFF),
    (name: 'Coral', color: 0xFFFF6F59),
    (name: 'Rose', color: 0xFFFF5C93),
    (name: 'Amber', color: 0xFFFFB938),
    (name: 'Neutral', color: 0xFFE9E6E0),
  ];

  SharedPreferences? _prefs;
  final List<Track> _liked = [];
  final List<UserPlaylist> _playlists = [];
  final List<Track> _history = [];
  final List<String> _searchHistory = [];
  Color _pickedAccent = const Color(0xFFC6F24E);
  Color? _coverAccent;
  bool _followCover = true;
  bool _showRomaji = true;
  bool _autoPlay = true;
  String? _lastCoverUrl;
  int _playlistUidCounter = 0;

  List<Track> get liked => List.unmodifiable(_liked);
  List<UserPlaylist> get playlists => List.unmodifiable(_playlists);
  List<Track> get history => List.unmodifiable(_history);
  List<String> get searchHistory => List.unmodifiable(_searchHistory);
  Color get pickedAccent => _pickedAccent;
  Color? get coverAccent => _coverAccent;
  bool get followCover => _followCover;
  bool get showRomaji => _showRomaji;
  bool get autoPlay => _autoPlay;

  Color get ambientColor => _coverAccent ?? _pickedAccent;

  Color get accentColor =>
      (_followCover && _coverAccent != null) ? _coverAccent! : _pickedAccent;

  Future<void> init() async {
    _prefs = await SharedPreferences.getInstance();
    _loadList(_kLiked, _liked);
    _loadPlaylists();
    _loadList(_kHistory, _history);
    final searches = _prefs?.getStringList(_kSearchHistory);
    if (searches != null) {
      _searchHistory
        ..clear()
        ..addAll(searches);
    }
    final accentInt = _prefs?.getInt(_kAccent);
    if (accentInt != null) {
      _pickedAccent = Color(accentInt);
    }
    _followCover = _prefs?.getBool(_kFollowCover) ?? true;
    _showRomaji = _prefs?.getBool(_kShowRomaji) ?? true;
    _autoPlay = _prefs?.getBool(_kAutoPlay) ?? true;
    notifyListeners();
  }

  void _loadPlaylists() {
    final raw = _prefs?.getString(_kPlaylists);
    if (raw == null || raw.isEmpty) return;
    try {
      final list = jsonDecode(raw) as List;
      _playlists
        ..clear()
        ..addAll(list
            .whereType<Map<String, dynamic>>()
            .map(UserPlaylist.fromJson)
            .where((p) => p.id.isNotEmpty));
    } catch (_) {}
  }

  Future<void> _savePlaylists() async {
    await _prefs?.setString(
      _kPlaylists,
      jsonEncode(_playlists.map((p) => p.toJson()).toList()),
    );
  }

  void _loadList(String key, List<Track> target) {
    final raw = _prefs?.getString(key);
    if (raw == null || raw.isEmpty) return;
    try {
      final list = jsonDecode(raw) as List;
      target
        ..clear()
        ..addAll(list
            .whereType<Map<String, dynamic>>()
            .map(Track.fromJson)
            .where((t) => t.videoId.isNotEmpty));
    } catch (_) {}
  }

  Future<void> _saveList(String key, List<Track> list) async {
    await _prefs?.setString(key, jsonEncode(list.map((t) => t.toJson()).toList()));
  }

  bool isLiked(String videoId) => _liked.any((t) => t.videoId == videoId);

  Future<void> toggleLike(Track track) async {
    final idx = _liked.indexWhere((t) => t.videoId == track.videoId);
    if (idx >= 0) {
      _liked.removeAt(idx);
    } else {
      _liked.insert(0, track);
    }
    notifyListeners();
    await _saveList(_kLiked, _liked);
  }

  UserPlaylist? playlistById(String id) {
    for (final p in _playlists) {
      if (p.id == id) return p;
    }
    return null;
  }

  Future<UserPlaylist> createPlaylist(String name, {Track? initialTrack}) async {
    final cleanName = name.trim().isEmpty ? 'My Playlist' : name.trim();
    final now = DateTime.now();
    final id = 'pl_${now.microsecondsSinceEpoch}_${++_playlistUidCounter}';
    final playlist = UserPlaylist(
      id: id,
      name: cleanName,
      tracks: initialTrack != null ? [initialTrack] : const [],
      createdAt: now,
      updatedAt: now,
    );
    _playlists.insert(0, playlist);
    notifyListeners();
    await _savePlaylists();
    return playlist;
  }

  Future<void> renamePlaylist(String playlistId, String newName) async {
    final clean = newName.trim();
    if (clean.isEmpty) return;
    final idx = _playlists.indexWhere((p) => p.id == playlistId);
    if (idx < 0) return;
    _playlists[idx] = _playlists[idx].copyWith(
      name: clean,
      updatedAt: DateTime.now(),
    );
    notifyListeners();
    await _savePlaylists();
  }

  Future<void> deletePlaylist(String playlistId) async {
    final prevLen = _playlists.length;
    _playlists.removeWhere((p) => p.id == playlistId);
    if (_playlists.length == prevLen) return;
    notifyListeners();
    await _savePlaylists();
  }

  Future<bool> addTrackToPlaylist(String playlistId, Track track) async {
    final idx = _playlists.indexWhere((p) => p.id == playlistId);
    if (idx < 0) return false;
    final existing = _playlists[idx];
    if (existing.tracks.any((t) => t.videoId == track.videoId)) {
      return false;
    }
    _playlists[idx] = existing.copyWith(
      tracks: [...existing.tracks, track],
      updatedAt: DateTime.now(),
    );
    notifyListeners();
    await _savePlaylists();
    return true;
  }

  Future<void> removeTrackFromPlaylist(String playlistId, String videoId) async {
    final idx = _playlists.indexWhere((p) => p.id == playlistId);
    if (idx < 0) return;
    final existing = _playlists[idx];
    final nextTracks = existing.tracks.where((t) => t.videoId != videoId).toList();
    if (nextTracks.length == existing.tracks.length) return;
    _playlists[idx] = existing.copyWith(
      tracks: nextTracks,
      updatedAt: DateTime.now(),
    );
    notifyListeners();
    await _savePlaylists();
  }

  Future<void> reorderPlaylistTrack(String playlistId, int oldIndex, int newIndex) async {
    final idx = _playlists.indexWhere((p) => p.id == playlistId);
    if (idx < 0) return;
    final existing = _playlists[idx];
    if (oldIndex < 0 || oldIndex >= existing.tracks.length) return;
    if (newIndex > oldIndex) newIndex--;
    if (newIndex < 0 || newIndex >= existing.tracks.length || oldIndex == newIndex) return;

    final updated = List<Track>.from(existing.tracks);
    final item = updated.removeAt(oldIndex);
    updated.insert(newIndex, item);
    _playlists[idx] = existing.copyWith(
      tracks: updated,
      updatedAt: DateTime.now(),
    );
    notifyListeners();
    await _savePlaylists();
  }

  Future<void> addHistory(Track track) async {
    _history.removeWhere((t) => t.videoId == track.videoId);
    _history.insert(0, track);
    if (_history.length > 100) {
      _history.removeRange(100, _history.length);
    }
    notifyListeners();
    await _saveList(_kHistory, _history);
  }

  Future<void> clearHistory() async {
    _history.clear();
    notifyListeners();
    await _saveList(_kHistory, _history);
  }

  Future<void> addSearchQuery(String query) async {
    final q = query.trim();
    if (q.isEmpty) return;
    _searchHistory.removeWhere((e) => e.toLowerCase() == q.toLowerCase());
    _searchHistory.insert(0, q);
    if (_searchHistory.length > 12) {
      _searchHistory.removeRange(12, _searchHistory.length);
    }
    notifyListeners();
    await _prefs?.setStringList(_kSearchHistory, _searchHistory);
  }

  Future<void> removeSearchQuery(String query) async {
    _searchHistory.remove(query);
    notifyListeners();
    await _prefs?.setStringList(_kSearchHistory, _searchHistory);
  }

  Future<void> clearSearchHistory() async {
    _searchHistory.clear();
    notifyListeners();
    await _prefs?.setStringList(_kSearchHistory, _searchHistory);
  }

  Future<void> updateTrackMetadata(Track updated) async {
    var changed = false;
    for (var i = 0; i < _history.length; i++) {
      if (_history[i].videoId == updated.videoId && _history[i].artist != updated.artist) {
        _history[i] = updated;
        changed = true;
      }
    }
    for (var i = 0; i < _liked.length; i++) {
      if (_liked[i].videoId == updated.videoId && _liked[i].artist != updated.artist) {
        _liked[i] = updated;
        changed = true;
      }
    }
    var playlistsChanged = false;
    for (var pIdx = 0; pIdx < _playlists.length; pIdx++) {
      final pl = _playlists[pIdx];
      var plChanged = false;
      final nextTracks = List<Track>.from(pl.tracks);
      for (var i = 0; i < nextTracks.length; i++) {
        if (nextTracks[i].videoId == updated.videoId && nextTracks[i].artist != updated.artist) {
          nextTracks[i] = updated;
          plChanged = true;
        }
      }
      if (plChanged) {
        _playlists[pIdx] = pl.copyWith(tracks: nextTracks);
        playlistsChanged = true;
        changed = true;
      }
    }
    if (changed) {
      notifyListeners();
      await _saveList(_kHistory, _history);
      await _saveList(_kLiked, _liked);
      if (playlistsChanged) {
        await _savePlaylists();
      }
    }
  }

  Future<void> setAccentColor(Color color) async {
    _pickedAccent = color;
    notifyListeners();
    await _prefs?.setInt(_kAccent, color.toARGB32());
  }

  Future<void> setFollowCover(bool value) async {
    _followCover = value;
    notifyListeners();
    await _prefs?.setBool(_kFollowCover, value);
  }

  Future<void> setShowRomaji(bool value) async {
    _showRomaji = value;
    notifyListeners();
    await _prefs?.setBool(_kShowRomaji, value);
  }

  Future<void> setAutoPlay(bool value) async {
    _autoPlay = value;
    notifyListeners();
    await _prefs?.setBool(_kAutoPlay, value);
  }

  Future<void> updateCoverColorFromUrl(String url) async {
    if (url.isEmpty || url == _lastCoverUrl) return;
    _lastCoverUrl = url;
    try {
      final res = await http.get(Uri.parse(url)).timeout(const Duration(seconds: 6));
      if (res.statusCode != 200 || _lastCoverUrl != url) return;
      final codec = await ui.instantiateImageCodec(
        res.bodyBytes,
        targetWidth: 24,
        targetHeight: 24,
      );
      final frame = await codec.getNextFrame();
      final data = await frame.image.toByteData(format: ui.ImageByteFormat.rawRgba);
      frame.image.dispose();
      codec.dispose();
      if (data == null || _lastCoverUrl != url) return;

      final bytes = data.buffer.asUint8List();
      double sumR = 0, sumG = 0, sumB = 0, totalWeight = 0;

      for (var i = 0; i + 3 < bytes.length; i += 4) {
        final a = bytes[i + 3];
        if (a < 128) continue;
        final r = bytes[i].toDouble();
        final g = bytes[i + 1].toDouble();
        final b = bytes[i + 2].toDouble();
        final maxC = [r, g, b].reduce((x, y) => x > y ? x : y);
        final minC = [r, g, b].reduce((x, y) => x < y ? x : y);
        final sat = maxC > 0 ? (maxC - minC) / maxC : 0.0;
        // Prefer vibrant colors while still supporting monochrome covers
        final weight = 0.2 + sat * sat * 4.0;
        sumR += r * weight;
        sumG += g * weight;
        sumB += b * weight;
        totalWeight += weight;
      }

      if (totalWeight <= 0) return;
      var color = Color.fromARGB(
        255,
        (sumR / totalWeight).round().clamp(0, 255),
        (sumG / totalWeight).round().clamp(0, 255),
        (sumB / totalWeight).round().clamp(0, 255),
      );
      color = _ensureReadableOnDark(color);
      _coverAccent = color;
      if (_followCover) {
        notifyListeners();
      }
    } catch (_) {}
  }

  static Color _ensureReadableOnDark(Color color) {
    var c = color;
    var step = 0.0;
    while (c.computeLuminance() < 0.28 && step < 1.0) {
      step += 0.05;
      c = Color.lerp(color, Colors.white, step) ?? color;
    }
    return c;
  }
}
