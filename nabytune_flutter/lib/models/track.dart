class Track {
  const Track({
    required this.videoId,
    required this.title,
    required this.artist,
    this.album = '',
    this.duration = '',
    this.thumbnail,
  });

  final String videoId;
  final String title;
  final String artist;
  final String album;
  final String duration;
  final String? thumbnail;

  String sizedThumbnail(int size) {
    final url = thumbnail;
    if (url == null || url.isEmpty) {
      return 'https://i.ytimg.com/vi/$videoId/hqdefault.jpg';
    }
    final idx = url.lastIndexOf('=w');
    if (idx != -1) {
      return '${url.substring(0, idx)}=w$size-h$size-l90-rj';
    }
    return url;
  }

  Duration? get parsedDuration {
    final parts = duration.split(':');
    if (parts.length == 2) {
      final m = int.tryParse(parts[0]);
      final s = int.tryParse(parts[1]);
      if (m != null && s != null) return Duration(minutes: m, seconds: s);
    } else if (parts.length == 3) {
      final h = int.tryParse(parts[0]);
      final m = int.tryParse(parts[1]);
      final s = int.tryParse(parts[2]);
      if (h != null && m != null && s != null) {
        return Duration(hours: h, minutes: m, seconds: s);
      }
    }
    return null;
  }

  Map<String, dynamic> toJson() => {
        'videoId': videoId,
        'title': title,
        'artist': artist,
        'album': album,
        'duration': duration,
        'thumbnail': thumbnail,
      };

  factory Track.fromJson(Map<String, dynamic> json) => Track(
        videoId: json['videoId'] as String? ?? '',
        title: json['title'] as String? ?? 'Unknown',
        artist: json['artist'] as String? ?? 'Unknown Artist',
        album: json['album'] as String? ?? '',
        duration: json['duration'] as String? ?? '',
        thumbnail: json['thumbnail'] as String?,
      );

  @override
  bool operator ==(Object other) =>
      identical(this, other) || other is Track && other.videoId == videoId;

  @override
  int get hashCode => videoId.hashCode;
}

class ShelfCard {
  const ShelfCard({
    required this.title,
    required this.subtitle,
    this.thumbnail,
    this.browseId,
    this.videoId,
  });

  final String title;
  final String subtitle;
  final String? thumbnail;
  final String? browseId;
  final String? videoId;
}

class HomeShelf {
  const HomeShelf({
    required this.title,
    this.songs = const [],
    this.cards = const [],
  });

  final String title;
  final List<Track> songs;
  final List<ShelfCard> cards;

  bool get isEmpty => songs.isEmpty && cards.isEmpty;
}

class LyricLine {
  const LyricLine({
    required this.time,
    required this.text,
    this.romaji,
  });

  final Duration time;
  final String text;
  final String? romaji;
}

class LyricsData {
  const LyricsData({
    required this.source,
    required this.synced,
    required this.lines,
  });

  final String source;
  final bool synced;
  final List<LyricLine> lines;
}
