import 'dart:async';
import 'dart:io';
import 'dart:math';
import 'dart:typed_data';
import 'package:http/http.dart' as http;
import '../models/track.dart';
import 'lossless_service.dart';
import 'youtube_service.dart';

class _CachedTrack {
  _CachedTrack(this.info, {this.track, this.isLossless = false});
  StreamInfo info;
  Track? track;
  bool isLossless;
  final Map<int, Future<Uint8List>> inFlight = {};
  Future<StreamInfo>? refreshFuture;
  bool prefetching = false;
  DateTime lastAccess = DateTime.now();
}

/// Resilient audio fetcher & cache for ExoPlayer (`just_audio`).
///
/// - For normal songs (`<= 25 MB`), downloads all 512 KB byte-range chunks in
///   parallel (4 workers) into a single local `.m4a`/`.webm` file and returns
///   `file://` (`AudioSource.file`). Once downloaded, playback is 100% local
///   with zero network, socket, Doze, or mid-song cutoff risk.
/// - For very large tracks (`> 25 MB` or unknown length), serves over a local
///   loopback HTTP proxy (`127.0.0.1`) with `idleTimeout = null` so ExoPlayer
///   buffer pauses never trigger socket timeouts.
class AudioProxyServer {
  AudioProxyServer._();
  static final AudioProxyServer instance = AudioProxyServer._();

  static const int _chunkSize = 512 * 1024;
  static const int _maxDirectFileBytes = 25 * 1024 * 1024;
  static const int _maxDiskTracks = 6;
  static const int _maxMemChunks = 4;

  HttpServer? _server;
  final Map<String, _CachedTrack> _tracks = {};
  final Map<String, Uint8List> _memLru = {};
  final Map<String, Future<File>> _fileDownloads = {};
  http.Client _http = http.Client();
  Directory? _cacheDir;

  Future<Directory> _ensureCacheDir() async {
    final existing = _cacheDir;
    if (existing != null && await existing.exists()) return existing;
    final dir = Directory('${Directory.systemTemp.path}/nabytune_audio_cache');
    if (!await dir.exists()) {
      await dir.create(recursive: true);
    }
    _cacheDir = dir;
    return dir;
  }

  File _chunkFile(Directory dir, String videoId, int blockIndex) =>
      File('${dir.path}/${videoId}_$blockIndex.bin');

  static String _extForMime(String mimeType) {
    final m = mimeType.toLowerCase();
    if (m.contains('flac')) return 'flac';
    if (m.contains('mpeg') || m.contains('mp3')) return 'mp3';
    if (m.contains('webm')) return 'webm';
    return 'm4a';
  }

  File _fullFile(Directory dir, String videoId, String mimeType) {
    final ext = _extForMime(mimeType);
    return File('${dir.path}/$videoId.$ext');
  }

  void _resetHttpClient() {
    // Swap to a fresh client without closing the previous one while parallel
    // workers may still have active requests in flight.
    _http = http.Client();
  }

  void _putMem(String key, Uint8List bytes) {
    _memLru.remove(key);
    _memLru[key] = bytes;
    while (_memLru.length > _maxMemChunks) {
      _memLru.remove(_memLru.keys.first);
    }
  }

  /// Prepares an audio source URI:
  /// - Returns `Uri.file(...)` when the track is `<= 25 MB` (fully downloaded & verified).
  /// - Returns `http://127.0.0.1:<port>/...` for oversized or unknown-length streams.
  Future<Uri> prepareAudioUri(
    String videoId,
    StreamInfo info, {
    Track? track,
    bool isLossless = false,
  }) async {
    final dir = await _ensureCacheDir();
    final totalLen = info.contentLength;

    if (totalLen != null && totalLen > 0 && totalLen <= _maxDirectFileBytes) {
      try {
        final file = await _downloadFullTrack(
          dir,
          videoId,
          info,
          track: track,
          isLossless: isLossless,
        );
        return Uri.file(file.path);
      } catch (_) {
        if (isLossless) {
          return await registerStream(
            videoId,
            info,
            track: track,
            isLossless: isLossless,
          );
        }
        try {
          final refreshed = await YouTubeService.instance.resolveStream(videoId);
          final refreshedLen = refreshed.contentLength;
          if (refreshedLen != null &&
              refreshedLen > 0 &&
              refreshedLen <= _maxDirectFileBytes) {
            final file = await _downloadFullTrack(dir, videoId, refreshed);
            return Uri.file(file.path);
          }
          return await registerStream(videoId, refreshed);
        } catch (_) {
          return await registerStream(videoId, info);
        }
      }
    }

    return registerStream(
      videoId,
      info,
      track: track,
      isLossless: isLossless,
    );
  }

  /// Silently prefetches the next track to disk in the background so track
  /// transitions are instantaneous.
  Future<void> prefetchNextTrack(String videoId) async {
    try {
      final dir = await _ensureCacheDir();
      final m4a = File('${dir.path}/$videoId.m4a');
      final webm = File('${dir.path}/$videoId.webm');
      if (await m4a.exists() || await webm.exists()) return;

      final info = await YouTubeService.instance.resolveStream(videoId);
      final totalLen = info.contentLength;
      if (totalLen != null && totalLen > 0 && totalLen <= _maxDirectFileBytes) {
        await _downloadFullTrack(dir, videoId, info);
      }
    } catch (_) {}
  }

  Future<File> _downloadFullTrack(
    Directory dir,
    String videoId,
    StreamInfo info, {
    Track? track,
    bool isLossless = false,
  }) async {
    final target = _fullFile(dir, videoId, info.mimeType);
    final totalLen = info.contentLength!;

    if (await target.exists()) {
      final existingLen = await target.length();
      if (existingLen == totalLen) {
        _tracks[videoId]?.lastAccess = DateTime.now();
        return target;
      }
      await target.delete();
    }

    final pending = _fileDownloads[videoId];
    if (pending != null) return pending;

    final future = () async {
      await _evictOldTracksIfNeeded(keepVideoId: videoId);
      final entry = _tracks.putIfAbsent(
        videoId,
        () => _CachedTrack(info, track: track, isLossless: isLossless),
      );
      entry.info = info;
      entry.track = track ?? entry.track;
      entry.isLossless = isLossless;
      entry.lastAccess = DateTime.now();

      final blocks = (totalLen + _chunkSize - 1) ~/ _chunkSize;
      final parts = List<Uint8List?>.filled(blocks, null);
      var nextBlock = 0;

      Future<void> worker() async {
        while (true) {
          final idx = nextBlock++;
          if (idx >= blocks) break;
          final start = idx * _chunkSize;
          final end = min(start + _chunkSize - 1, totalLen - 1);
          final expectedLen = end - start + 1;
          parts[idx] = await _fetchChunkWithRetry(videoId, entry, start, end, expectedLen);
        }
      }

      final workers = min(4, blocks);
      await Future.wait(List.generate(workers, (_) => worker()));

      final tmp = File('${target.path}.tmp');
      final sink = tmp.openWrite();
      var written = 0;
      try {
        for (final part in parts) {
          if (part == null) {
            throw const HttpException('Missing audio chunk');
          }
          sink.add(part);
          written += part.length;
        }
        await sink.flush();
      } finally {
        await sink.close();
      }

      if (written != totalLen) {
        if (await tmp.exists()) await tmp.delete();
        throw HttpException('Incomplete audio file ($written/$totalLen)');
      }

      await tmp.rename(target.path);
      return target;
    }();

    _fileDownloads[videoId] = future;
    try {
      return await future;
    } finally {
      if (_fileDownloads[videoId] == future) {
        _fileDownloads.remove(videoId);
      }
    }
  }

  Future<int> ensureStarted() async {
    if (_server != null) return _server!.port;
    _server = await HttpServer.bind(InternetAddress.loopbackIPv4, 0, shared: true);
    // Never close an active ExoPlayer connection while its buffer is full
    _server!.idleTimeout = null;
    _server!.listen(
      _handleRequest,
      onError: (_) {},
      onDone: () {
        _server = null;
      },
    );
    return _server!.port;
  }

  Future<Uri> registerStream(
    String videoId,
    StreamInfo info, {
    Track? track,
    bool isLossless = false,
  }) async {
    final port = await ensureStarted();
    await _ensureCacheDir();

    final existing = _tracks[videoId];
    if (existing != null) {
      if (existing.info.contentLength != info.contentLength ||
          existing.info.mimeType != info.mimeType ||
          existing.isLossless != isLossless) {
        await _removeTrackFiles(videoId);
      }
      existing.info = info;
      existing.track = track ?? existing.track;
      existing.isLossless = isLossless;
      existing.lastAccess = DateTime.now();
    } else {
      await _evictOldTracksIfNeeded(keepVideoId: videoId);
      _tracks[videoId] = _CachedTrack(
        info,
        track: track,
        isLossless: isLossless,
      );
    }

    final entry = _tracks[videoId]!;
    unawaited(_prefetchAll(videoId, entry));
    final ext = _extForMime(info.mimeType);
    return Uri.parse('http://127.0.0.1:$port/audio/$videoId.$ext');
  }

  Future<void> _evictOldTracksIfNeeded({String? keepVideoId}) async {
    while (_tracks.length >= _maxDiskTracks) {
      String? oldestKey;
      DateTime? oldestTime;
      for (final e in _tracks.entries) {
        if (e.key == keepVideoId) continue;
        if (oldestTime == null || e.value.lastAccess.isBefore(oldestTime)) {
          oldestTime = e.value.lastAccess;
          oldestKey = e.key;
        }
      }
      if (oldestKey == null) break;
      _tracks.remove(oldestKey);
      await _removeTrackFiles(oldestKey);
    }
  }

  Future<void> _removeTrackFiles(String videoId) async {
    _memLru.removeWhere((k, _) => k.startsWith('${videoId}_'));
    try {
      final dir = await _ensureCacheDir();
      await for (final entity in dir.list()) {
        if (entity is File) {
          final name = entity.uri.pathSegments.last;
          if (name.startsWith('${videoId}_') || name.startsWith('$videoId.')) {
            try {
              await entity.delete();
            } catch (_) {}
          }
        }
      }
    } catch (_) {}
  }

  Future<void> clearCache() async {
    _memLru.clear();
    _tracks.clear();
    _fileDownloads.clear();
    try {
      final dir = await _ensureCacheDir();
      if (await dir.exists()) {
        await dir.delete(recursive: true);
      }
      _cacheDir = null;
    } catch (_) {}
  }

  Future<int> getCacheSizeBytes() async {
    try {
      final dir = await _ensureCacheDir();
      var total = 0;
      await for (final entity in dir.list()) {
        if (entity is File) {
          total += await entity.length();
        }
      }
      return total;
    } catch (_) {
      return 0;
    }
  }

  Future<void> _prefetchAll(String videoId, _CachedTrack entry) async {
    if (entry.prefetching) return;
    final totalLen = entry.info.contentLength;
    if (totalLen == null || totalLen <= 0) return;
    entry.prefetching = true;
    try {
      final dir = await _ensureCacheDir();
      final totalBlocks = (totalLen + _chunkSize - 1) ~/ _chunkSize;
      for (var i = 0; i < totalBlocks; i++) {
        if (_tracks[videoId] != entry) break;
        final file = _chunkFile(dir, videoId, i);
        if (await file.exists()) continue;

        final start = i * _chunkSize;
        final end = min(start + _chunkSize - 1, totalLen - 1);
        try {
          await _getOrFetchBlock(videoId, entry, i, start, end);
        } catch (_) {
          await Future.delayed(const Duration(seconds: 2));
          if (_tracks[videoId] != entry) break;
          try {
            await _getOrFetchBlock(videoId, entry, i, start, end);
          } catch (_) {
            break;
          }
        }
      }
    } finally {
      entry.prefetching = false;
    }
  }

  Future<StreamInfo> _refreshStreamSerialized(String videoId, _CachedTrack entry) {
    final active = entry.refreshFuture;
    if (active != null) return active;

    final future = () async {
      final prevLen = entry.info.contentLength;
      StreamInfo? refreshed;
      if (entry.isLossless && entry.track != null) {
        final lossless = await LosslessAddonService.instance
            .resolveLosslessStream(entry.track!);
        if (lossless != null) {
          refreshed = lossless.streamInfo;
        } else {
          entry.isLossless = false;
        }
      }
      refreshed ??= await YouTubeService.instance.resolveStream(videoId);
      if (prevLen != null &&
          refreshed.contentLength != null &&
          refreshed.contentLength != prevLen) {
        await _removeTrackFiles(videoId);
      }
      entry.info = refreshed;
      return refreshed;
    }();

    entry.refreshFuture = future;
    future.whenComplete(() {
      if (entry.refreshFuture == future) {
        entry.refreshFuture = null;
      }
    });
    return future;
  }

  Future<Uint8List> _getOrFetchBlock(
    String videoId,
    _CachedTrack entry,
    int blockIndex,
    int start,
    int end,
  ) async {
    entry.lastAccess = DateTime.now();
    final key = '${videoId}_$blockIndex';
    final expectedLen = end - start + 1;

    final mem = _memLru[key];
    if (mem != null && mem.length == expectedLen) {
      _putMem(key, mem);
      return mem;
    }

    final dir = await _ensureCacheDir();
    final file = _chunkFile(dir, videoId, blockIndex);
    if (await file.exists()) {
      try {
        final diskBytes = await file.readAsBytes();
        if (diskBytes.length == expectedLen) {
          _putMem(key, diskBytes);
          return diskBytes;
        }
        await file.delete();
      } catch (_) {}
    }

    final pending = entry.inFlight[blockIndex];
    if (pending != null) return pending;

    final future = _fetchChunkWithRetry(videoId, entry, start, end, expectedLen).then((bytes) async {
      _putMem(key, bytes);
      try {
        final tmp = File('${file.path}.tmp');
        await tmp.writeAsBytes(bytes, flush: true);
        await tmp.rename(file.path);
      } catch (_) {}
      entry.inFlight.remove(blockIndex);
      return bytes;
    }, onError: (Object e) {
      entry.inFlight.remove(blockIndex);
      throw e;
    });
    entry.inFlight[blockIndex] = future;
    return future;
  }

  Future<void> _handleRequest(HttpRequest req) async {
    try {
      final match = RegExp(r'^/audio/([A-Za-z0-9_-]{11})\.(m4a|webm|flac|mp3)$')
          .firstMatch(req.uri.path);
      if (match == null) {
        req.response.statusCode = HttpStatus.notFound;
        await req.response.close();
        return;
      }

      final videoId = match.group(1)!;
      var entry = _tracks[videoId];
      if (entry == null) {
        final info = await YouTubeService.instance.resolveStream(videoId);
        entry = _CachedTrack(info);
        _tracks[videoId] = entry;
        unawaited(_prefetchAll(videoId, entry));
      }
      entry.lastAccess = DateTime.now();

      final totalLen = entry.info.contentLength;
      if (totalLen == null || totalLen <= 0) {
        await _pipeDirect(req, entry.info);
        return;
      }

      final rangeHeader = req.headers.value(HttpHeaders.rangeHeader);
      int start = 0;
      int end = totalLen - 1;
      bool isRange = false;

      // Serve one byte range. Ignore malformed or multipart requests.
      final range = RegExp(r'^bytes=(\d*)-(\d*)$', caseSensitive: false)
          .firstMatch(rangeHeader?.trim() ?? '');
      if (range != null) {
        final first = range.group(1)!;
        final last = range.group(2)!;
        final from = int.tryParse(first);
        final to = int.tryParse(last);
        if (first.isEmpty && to != null) {
          isRange = true;
          start = max(0, totalLen - to);
        } else if (from != null && (last.isEmpty || to != null)) {
          isRange = true;
          start = from;
          end = min(to ?? end, end);
        }
        if (isRange && (start >= totalLen || end < start)) {
          req.response.statusCode = HttpStatus.requestedRangeNotSatisfiable;
          req.response.headers.set(HttpHeaders.contentRangeHeader, 'bytes */$totalLen');
          req.response.contentLength = 0;
          await req.response.close();
          return;
        }
      }

      final lengthToSend = end - start + 1;

      if (req.method == 'HEAD') {
        req.response.statusCode = isRange ? HttpStatus.partialContent : HttpStatus.ok;
        req.response.headers.set(HttpHeaders.contentTypeHeader, entry.info.mimeType);
        req.response.headers.set(HttpHeaders.acceptRangesHeader, 'bytes');
        req.response.headers.set(HttpHeaders.contentLengthHeader, lengthToSend.toString());
        if (isRange) {
          req.response.headers.set(
            HttpHeaders.contentRangeHeader,
            'bytes $start-$end/$totalLen',
          );
        }
        await req.response.close();
        return;
      }

      final firstIdx = start ~/ _chunkSize;
      final firstStart = firstIdx * _chunkSize;
      final firstEnd = min(firstStart + _chunkSize - 1, totalLen - 1);
      final firstBlock = await _getOrFetchBlock(videoId, entry, firstIdx, firstStart, firstEnd);

      req.response.statusCode = isRange ? HttpStatus.partialContent : HttpStatus.ok;
      req.response.headers.set(HttpHeaders.contentTypeHeader, entry.info.mimeType);
      req.response.headers.set(HttpHeaders.acceptRangesHeader, 'bytes');
      req.response.headers.set(HttpHeaders.contentLengthHeader, lengthToSend.toString());
      if (isRange) {
        req.response.headers.set(
          HttpHeaders.contentRangeHeader,
          'bytes $start-$end/$totalLen',
        );
      }

      var cursor = start;
      while (cursor <= end) {
        final blockIndex = cursor ~/ _chunkSize;
        final blockStart = blockIndex * _chunkSize;
        final blockEnd = min(blockStart + _chunkSize - 1, totalLen - 1);

        final block = (blockIndex == firstIdx)
            ? firstBlock
            : await _getOrFetchBlock(videoId, entry, blockIndex, blockStart, blockEnd);
        final offsetInBlock = cursor - blockStart;
        final available = block.length - offsetInBlock;
        if (available <= 0) break;
        final toWrite = min(available, end - cursor + 1);
        final slice = (offsetInBlock == 0 && toWrite == block.length)
            ? block
            : Uint8List.sublistView(block, offsetInBlock, offsetInBlock + toWrite);

        req.response.add(slice);
        await req.response.flush();
        cursor += toWrite;
      }

      await req.response.close();
    } catch (_) {
      try {
        await req.response.close();
      } catch (_) {}
    }
  }

  Future<Uint8List> _fetchChunkWithRetry(
    String videoId,
    _CachedTrack entry,
    int start,
    int end,
    int expectedLen,
  ) async {
    Object? lastError;
    for (var attempt = 0; attempt < 5; attempt++) {
      try {
        final info = entry.info;
        final request = http.Request('GET', Uri.parse(info.url))
          ..headers['User-Agent'] = info.userAgent
          ..headers['Range'] = 'bytes=$start-$end'
          ..headers['Connection'] = 'keep-alive';
        final streamed = await _http.send(request).timeout(const Duration(seconds: 12));

        if (streamed.statusCode == 206 ||
            (streamed.statusCode == 200 &&
                start == 0 &&
                streamed.contentLength == expectedLen)) {
          final bytes = await streamed.stream.toBytes().timeout(const Duration(seconds: 15));
          if (bytes.length == expectedLen) {
            return bytes;
          }
          lastError = HttpException('Short chunk ${bytes.length}/$expectedLen');
        } else if (streamed.statusCode == 403 || streamed.statusCode == 410) {
          await streamed.stream.drain<void>().catchError((_) {});
          await _refreshStreamSerialized(videoId, entry);
          continue;
        } else {
          await streamed.stream.drain<void>().catchError((_) {});
          lastError = HttpException('Upstream HTTP ${streamed.statusCode}');
        }
      } catch (e) {
        lastError = e;
        if (attempt >= 1) {
          _resetHttpClient();
          try {
            await _refreshStreamSerialized(videoId, entry);
          } catch (_) {}
        }
      }
      if (attempt < 4) {
        await Future.delayed(Duration(milliseconds: 300 * (attempt + 1)));
      }
    }
    throw lastError ?? const HttpException('Failed to fetch audio chunk');
  }

  Future<void> _pipeDirect(HttpRequest req, StreamInfo info) async {
    final request = http.Request('GET', Uri.parse(info.url))
      ..headers['User-Agent'] = info.userAgent
      ..headers['Connection'] = 'keep-alive';
    final range = req.headers.value(HttpHeaders.rangeHeader);
    if (range != null) {
      request.headers['Range'] = range;
    }
    final streamed = await _http.send(request).timeout(const Duration(seconds: 15));
    req.response.statusCode = streamed.statusCode;
    req.response.headers.set(HttpHeaders.contentTypeHeader, info.mimeType);
    final cl = streamed.headers[HttpHeaders.contentLengthHeader];
    if (cl != null) {
      req.response.headers.set(HttpHeaders.contentLengthHeader, cl);
    }
    final ar = streamed.headers[HttpHeaders.acceptRangesHeader];
    if (ar != null) {
      req.response.headers.set(HttpHeaders.acceptRangesHeader, ar);
    }
    await streamed.stream.pipe(req.response);
  }
}
