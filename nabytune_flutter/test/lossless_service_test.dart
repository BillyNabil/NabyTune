import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';
import 'package:nabytune_flutter/services/lossless_service.dart';
import 'package:nabytune_flutter/services/youtube_service.dart';

void main() {
  test('LosslessStreamResult formats badge and status labels cleanly', () {
    const addon = LosslessAddon(
      id: 'com.igameten10.qobuz',
      name: 'Qobuz Nottify',
      version: '1.0.0',
      baseUrl: 'https://qbz-api.fly.dev',
    );
    const dummyStream = StreamInfo(
      url: 'https://example.com/track.flac',
      userAgent: 'NabyTune/1.0',
      mimeType: 'audio/flac',
    );

    const cdResult = LosslessStreamResult(
      streamInfo: dummyStream,
      addon: addon,
      format: 'FLAC',
      bitDepth: 16,
      sampleRate: 44100,
    );
    expect(cdResult.badgeLabel, 'FLAC 16-bit/44.1 kHz');
    expect(cdResult.statusLabel, 'Now playing FLAC 16-bit/44.1 kHz from Qobuz Nottify');

    const hiResResult = LosslessStreamResult(
      streamInfo: dummyStream,
      addon: addon,
      format: 'FLAC',
      bitDepth: 24,
      sampleRate: 96000,
    );
    expect(hiResResult.badgeLabel, 'FLAC 24-bit/96 kHz');
  });

  test('LosslessAddonService persists enabled and quality settings', () async {
    SharedPreferences.setMockInitialValues({});
    final service = LosslessAddonService.instance;
    await service.init();

    expect(service.enabled, isFalse);
    expect(service.quality, LosslessQuality.hiRes);

    await service.setEnabled(true);
    await service.setQuality(LosslessQuality.cd);

    expect(service.enabled, isTrue);
    expect(service.quality, LosslessQuality.cd);
  });
}
