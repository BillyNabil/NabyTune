import 'package:flutter_test/flutter_test.dart';
import 'package:nabytune_flutter/models/playlist.dart';
import 'package:nabytune_flutter/models/track.dart';
import 'package:nabytune_flutter/services/library_service.dart';
import 'package:nabytune_flutter/utils/romaji.dart';
import 'package:shared_preferences/shared_preferences.dart';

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

  test('UserPlaylist serializes and deserializes cleanly', () {
    const track = Track(
      videoId: 'dQw4w9WgXcQ',
      title: 'Test Song',
      artist: 'Test Artist',
      duration: '3:32',
    );
    final now = DateTime(2026, 1, 1, 12, 0);
    final playlist = UserPlaylist(
      id: 'pl_1',
      name: 'Chill Vibes',
      tracks: const [track],
      createdAt: now,
      updatedAt: now,
    );

    final decoded = UserPlaylist.fromJson(playlist.toJson());
    expect(decoded.id, 'pl_1');
    expect(decoded.name, 'Chill Vibes');
    expect(decoded.tracks.length, 1);
    expect(decoded.tracks.first.videoId, 'dQw4w9WgXcQ');
    expect(decoded.coverUrl, isNotNull);
  });

  test('LibraryService manages user playlists and autoPlay persistence', () async {
    SharedPreferences.setMockInitialValues({});
    final lib = LibraryService.instance;
    await lib.init();

    expect(lib.autoPlay, isTrue);
    await lib.setAutoPlay(false);
    expect(lib.autoPlay, isFalse);
    await lib.setAutoPlay(true);

    const t1 = Track(videoId: 'aaaaaaaaaaa', title: 'One', artist: 'Artist A');
    const t2 = Track(videoId: 'bbbbbbbbbbb', title: 'Two', artist: 'Artist B');

    final pl = await lib.createPlaylist('Roadtrip', initialTrack: t1);
    expect(lib.playlists.any((p) => p.id == pl.id && p.name == 'Roadtrip'), isTrue);

    final added = await lib.addTrackToPlaylist(pl.id, t2);
    expect(added, isTrue);
    final duplicate = await lib.addTrackToPlaylist(pl.id, t2);
    expect(duplicate, isFalse);
    expect(lib.playlistById(pl.id)?.tracks.length, 2);

    await lib.reorderPlaylistTrack(pl.id, 1, 0);
    expect(lib.playlistById(pl.id)?.tracks.first.videoId, t2.videoId);

    await lib.renamePlaylist(pl.id, 'Night Drive');
    expect(lib.playlistById(pl.id)?.name, 'Night Drive');

    await lib.removeTrackFromPlaylist(pl.id, t1.videoId);
    expect(lib.playlistById(pl.id)?.tracks.length, 1);

    await lib.deletePlaylist(pl.id);
    expect(lib.playlistById(pl.id), isNull);
  });
}
