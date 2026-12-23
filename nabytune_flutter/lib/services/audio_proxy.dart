import 'dart:async';
import 'dart:io';
import 'dart:math';
import 'dart:typed_data';
import 'package:http/http.dart' as http;
import 'youtube_service.dart';

class _CachedTrack {
  _CachedTrack(this.info);
  StreamInfo info;
  final Map<int, Uint8List> chunks = {};
  final Map<int, Future<Uint8List>> inFlight = {};
  bool prefetching = false;
}

/// Local loopback HTTP proxy for ExoPlayer (just_audio).
///
/// Serves YouTube audio over `http://127.0.0.1:<port>/audio/<videoId>` while
/// fetching, caching, and prefetching 512 KB byte-range chunks from
/// googlevideo.com with `Range: bytes=start-end` and the matching `User-Agent`.
class AudioProxyServer {
  AudioProxyServer._();
  static final AudioProxyServer instance = AudioProxyServer._();

  static const int _chunkSize = 512 * 1024;

  HttpServer? _server;
  final Map<String, _CachedTrack> _cache = {};
  final http.Client _http = http.Client();

  Future<int> ensureStarted() async {
    if (_server != null) return _server!.port;
    _server = await HttpServer.bind(InternetAddress.loopbackIPv4, 0, shared: true);
    _server!.listen(_handleRequest, onError: (_) {});
    return _server!.port;
  }

  Future<Uri> registerStream(String videoId, StreamInfo info) async {
    final port = await ensureStarted();
    // Keep cache bounded to 3 most recent tracks (~10-15 MB max)
    if (!_cache.containsKey(videoId) && _cache.length >= 3) {
      _cache.remove(_cache.keys.first);
    }
    final entry = _CachedTrack(info);
    _cache[videoId] = entry;
    // Start prefetching in the background right away so playback never stalls
    unawaited(_prefetchAll(videoId, entry));
    final ext = info.mimeType.contains('webm') ? 'webm' : 'm4a';
    return Uri.parse('http://127.0.0.1:$port/audio/$videoId.$ext');
  }

  Future<void> _prefetchAll(String videoId, _CachedTrack entry) async {
    if (entry.prefetching) return;
    final totalLen = entry.info.contentLength;
    if (totalLen == null || totalLen <= 0) return;
    entry.prefetching = true;
    final totalBlocks = (totalLen + _chunkSize - 1) ~/ _chunkSize;
    for (var i = 0; i < totalBlocks; i++) {
      // Stop prefetching if this track was evicted from cache
      if (_cache[videoId] != entry) break;
      if (entry.chunks.containsKey(i)) continue;
      final start = i * _chunkSize;
      final end = min(start + _chunkSize - 1, totalLen - 1);
      try {
        await _getOrFetchBlock(videoId, entry, i, start, end);
      } catch (_) {
        break;
      }
    }
  }

  Future<Uint8List> _getOrFetchBlock(
    String videoId,
    _CachedTrack entry,
    int blockIndex,
    int start,
    int end,
  ) {
    final existing = entry.chunks[blockIndex];
    if (existing != null) return Future.value(existing);

    final pending = entry.inFlight[blockIndex];
    if (pending != null) return pending;

    final future = _fetchChunkWithRetry(videoId, entry, start, end).then((bytes) {
      entry.chunks[blockIndex] = bytes;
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
      final match = RegExp(r'^/audio/([A-Za-z0-9_-]{11})\.(m4a|webm)$')
          .firstMatch(req.uri.path);
      if (match == null) {
        req.response.statusCode = HttpStatus.notFound;
        await req.response.close();
        return;
      }

      final videoId = match.group(1)!;
      var entry = _cache[videoId];
      if (entry == null) {
        final info = await YouTubeService.instance.resolveStream(videoId);
        entry = _CachedTrack(info);
        _cache[videoId] = entry;
        unawaited(_prefetchAll(videoId, entry));
      }

      final totalLen = entry.info.contentLength;
      if (totalLen == null || totalLen <= 0) {
        await _pipeDirect(req, entry.info);
        return;
      }

      final rangeHeader = req.headers.value(HttpHeaders.rangeHeader);
      int start = 0;
      int end = totalLen - 1;
      bool isRange = false;

      if (rangeHeader != null && rangeHeader.startsWith('bytes=')) {
        isRange = true;
        final spec = rangeHeader.substring(6).split(',').first.trim();
        final parts = spec.split('-');
        if (parts.isNotEmpty && parts[0].isNotEmpty) {
          start = int.tryParse(parts[0]) ?? 0;
        }
        if (parts.length > 1 && parts[1].isNotEmpty) {
          end = int.tryParse(parts[1]) ?? (totalLen - 1);
        }
      }

      start = start.clamp(0, totalLen - 1);
      end = end.clamp(start, totalLen - 1);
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

      // Fetch first block before writing headers so failures return clean 502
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
  ) async {
    for (var attempt = 0; attempt < 3; attempt++) {
      try {
        final request = http.Request('GET', Uri.parse(entry.info.url))
          ..headers['User-Agent'] = entry.info.userAgent
          ..headers['Range'] = 'bytes=$start-$end';
        final streamed = await _http.send(request).timeout(const Duration(seconds: 12));
        if (streamed.statusCode == 200 || streamed.statusCode == 206) {
          return await streamed.stream.toBytes().timeout(const Duration(seconds: 15));
        }
        if (streamed.statusCode == 403 || streamed.statusCode == 410) {
          entry.info = await YouTubeService.instance.resolveStream(videoId);
          continue;
        }
      } catch (_) {
        if (attempt == 1) {
          try {
            entry.info = await YouTubeService.instance.resolveStream(videoId);
          } catch (_) {}
        }
      }
    }
    throw const HttpException('Failed to fetch audio chunk');
  }

  Future<void> _pipeDirect(HttpRequest req, StreamInfo info) async {
    final request = http.Request('GET', Uri.parse(info.url))
      ..headers['User-Agent'] = info.userAgent;
    final range = req.headers.value(HttpHeaders.rangeHeader);
    if (range != null) {
      request.headers['Range'] = range;
    }
    final streamed = await _http.send(request).timeout(const Duration(seconds: 15));
    req.response.statusCode = streamed.statusCode;
    req.response.headers.set(HttpHeaders.contentTypeHeader, info.mimeType);
    await streamed.stream.pipe(req.response);
  }
}
