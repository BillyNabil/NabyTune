import 'package:flutter_test/flutter_test.dart';
import 'package:nabytune_flutter/models/track.dart';
import 'package:nabytune_flutter/utils/romaji.dart';

void main() {
  test('RomajiConverter converts Japanese kana and Korean hangul', () {
    expect(RomajiConverter.romanize('あたらよ'), 'atarayo');
    expect(RomajiConverter.romanize('カタカナ'), 'katakana');
    expect(RomajiConverter.romanize('ありがとう'), 'arigatou');
    expect(RomajiConverter.romanize('안녕'), 'annyeong');
    expect(RomajiConverter.romanize('Hello world'), isNull);
  });

  test('RomajiConverter.romanizeAsync converts Japanese kanji sentences', () async {
    final rom = await RomajiConverter.romanizeAsync('微睡む朝日の向こう側の');
    expect(rom, 'madoromu asahi no mukougawa no');

    final p = await RomajiConverter.romanizeAsync('僕らは君へ歌を聞かせて');
    expect(p, 'bokura wa kimi e uta o kikasete');
  });

  test('Track parses duration and resizes thumbnail URL', () {
    const track = Track(
      videoId: '6rOy6zi8Rao',
      title: 'Summer haze',
      artist: 'Atarayo',
      duration: '3:49',
      thumbnail: 'https://lh3.googleusercontent.com/abc=w120-h120-l90-rj',
    );
    expect(track.parsedDuration, const Duration(minutes: 3, seconds: 49));
    expect(
      track.sizedThumbnail(544),
      'https://lh3.googleusercontent.com/abc=w544-h544-l90-rj',
    );

    final roundTrip = Track.fromJson(track.toJson());
    expect(roundTrip, track);
  });
}
