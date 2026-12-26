import 'track.dart';

class UserPlaylist {
  const UserPlaylist({
    required this.id,
    required this.name,
    required this.tracks,
    required this.createdAt,
    required this.updatedAt,
  });

  final String id;
  final String name;
  final List<Track> tracks;
  final DateTime createdAt;
  final DateTime updatedAt;

  String? get coverUrl => tracks.isNotEmpty ? tracks.first.sizedThumbnail(300) : null;

  UserPlaylist copyWith({
    String? id,
    String? name,
    List<Track>? tracks,
    DateTime? createdAt,
    DateTime? updatedAt,
  }) {
    return UserPlaylist(
      id: id ?? this.id,
      name: name ?? this.name,
      tracks: tracks ?? this.tracks,
      createdAt: createdAt ?? this.createdAt,
      updatedAt: updatedAt ?? this.updatedAt,
    );
  }

  Map<String, dynamic> toJson() => {
        'id': id,
        'name': name,
        'tracks': tracks.map((t) => t.toJson()).toList(),
        'createdAt': createdAt.toIso8601String(),
        'updatedAt': updatedAt.toIso8601String(),
      };

  factory UserPlaylist.fromJson(Map<String, dynamic> json) {
    final rawTracks = (json['tracks'] as List?) ?? const [];
    final tracks = rawTracks
        .whereType<Map<String, dynamic>>()
        .map(Track.fromJson)
        .where((t) => t.videoId.isNotEmpty)
        .toList();
    final now = DateTime.now();
    return UserPlaylist(
      id: json['id'] as String? ?? '',
      name: json['name'] as String? ?? 'Untitled Playlist',
      tracks: tracks,
      createdAt: DateTime.tryParse(json['createdAt'] as String? ?? '') ?? now,
      updatedAt: DateTime.tryParse(json['updatedAt'] as String? ?? '') ?? now,
    );
  }
}
