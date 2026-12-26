import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:nabytune_flutter/services/audio_proxy.dart';
import 'package:nabytune_flutter/services/youtube_service.dart';

void main() {
  late HttpServer origin;
  late Uri target;
  late Directory temp;
  final client = HttpClient()..findProxy = (_) => 'DIRECT';
  setUpAll(() async {
    origin = await HttpServer.bind(InternetAddress.loopbackIPv4, 0);
    origin.listen((req) async {
      req.response.statusCode = 206;
      req.response.headers.set('Content-Range', 'bytes 0-15/16');
      req.response.contentLength = 16;
      req.response.add(List<int>.generate(16, (i) => i));
      await req.response.close();
    });
    temp = await Directory.systemTemp.createTemp('naby-review-');
    target = await IOOverrides.runZoned(
      () => AudioProxyServer.instance.registerStream(
        'tstRange123',
        StreamInfo(
          url: 'http://127.0.0.1:${origin.port}/test',
          userAgent: 'NabyTune-Test',
          mimeType: 'audio/mp4',
          contentLength: 16,
        ),
      ),
      getSystemTempDirectory: () => temp,
    );
  });
  tearDownAll(() async {
    client.close(force: true);
    await origin.close(force: true);
    await temp.delete(recursive: true);
  });
  Future<(int, String?, List<int>)> probe(String range) async {
    final req = await client.getUrl(target);
    req.headers.set('range', range);
    final response = await req.close();
    final bytes = await response.fold<List<int>>(
      [],
      (buf, b) => buf..addAll(b),
    );
    final actual = (
      response.statusCode,
      response.headers.value('content-range'),
      bytes,
    );
    return actual;
  }

  test('review explicit range', () async {
    final r = await probe('bytes=4-7');
    expect(r.$1, 206);
    expect(r.$2, 'bytes 4-7/16');
    expect(r.$3, [4, 5, 6, 7]);
  });
  test('review suffix range', () async {
    final r = await probe('bytes=-4');
    expect(r.$2, 'bytes 12-15/16');
    expect(r.$3, [12, 13, 14, 15]);
  });
  test('review unsatisfiable range', () async {
    final r = await probe('bytes=16-');
    expect(r.$1, 416);
    expect(r.$2, 'bytes */16');
    expect(r.$3, isEmpty);
  });
  test('review open and capped ranges', () async {
    expect((await probe('bytes=14-')).$3, [14, 15]);
    expect((await probe('bytes=14-50')).$3, [14, 15]);
    expect((await probe('bytes=-40')).$3, List.generate(16, (i) => i));
    expect((await probe('bytes=-0')).$1, 416);
  });
}
