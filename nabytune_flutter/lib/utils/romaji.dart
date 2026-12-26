import 'package:kuromoji/kuromoji.dart';

/// Converts Japanese (Kanji, Hiragana, Katakana) via Kuromoji IPADIC with
/// natural word grouping & particle pronunciation, and Korean Hangul
/// (Revised Romanization) to Latin script.
class RomajiConverter {
  static final RegExp _hasNonLatin =
      RegExp(r'[\u3040-\u309F\u30A0-\u30FF\u4E00-\u9FFF\uAC00-\uD7AF]');
  static final RegExp _hasHangul = RegExp(r'[\uAC00-\uD7AF]');
  static final RegExp _hasJapanese =
      RegExp(r'[\u3040-\u309F\u30A0-\u30FF\u4E00-\u9FFF]');

  static dynamic _tokenizer;
  static Future<dynamic>? _initFuture;

  static Future<dynamic> _ensureTokenizer() async {
    if (_tokenizer != null) return _tokenizer!;
    _initFuture ??= TokenizerBuilder().build().then((t) {
      _tokenizer = t;
      return t;
    });
    return _initFuture!;
  }

  static bool needsRomanization(String text) => _hasNonLatin.hasMatch(text);

  static Future<String?> romanizeAsync(String input) async {
    final trimmed = input.trim();
    if (trimmed.isEmpty || !needsRomanization(trimmed)) return null;

    if (!_hasHangul.hasMatch(trimmed) && _hasJapanese.hasMatch(trimmed)) {
      try {
        final tok = await _ensureTokenizer();
        final tokens = tok.tokenize(trimmed);
        final words = <String>[];

        for (final t in tokens) {
          final surface = (t['surface_form'] as String? ?? '').trim();
          if (surface.isEmpty) continue;

          final pos = t['pos'] as String? ?? '';
          final pos1 = t['pos_detail_1'] as String? ?? '';
          final reading = t['reading'] as String?;
          final pron = t['pronunciation'] as String?;

          // Punctuation / symbols
          if (pos == '記号') {
            if (surface == '、') {
              if (words.isNotEmpty) words[words.length - 1] += ',';
            } else if (surface == '。') {
              if (words.isNotEmpty) words[words.length - 1] += '.';
            } else if (RegExp(r'^[\.\!\?,\-]+$').hasMatch(surface)) {
              if (words.isNotEmpty) words[words.length - 1] += surface;
            }
            continue;
          }

          // Use pronunciation for particles (は->wa, へ->e, を->o) and reading for content words
          final kana = (pos == '助詞' && pron != null && pron != '*')
              ? pron
              : (reading != null && reading != '*' ? reading : surface);

          final rom = _kanaToRomaji(kana);
          if (rom.isEmpty) continue;

          final attachToPrev = words.isNotEmpty &&
              (pos == '助動詞' ||
                  pos1 == '接尾' ||
                  pos1 == '非自立' ||
                  pos1 == '接続助詞' ||
                  pos1 == '終助詞');

          if (attachToPrev) {
            words[words.length - 1] += rom;
          } else {
            words.add(rom);
          }
        }

        final result = words.join(' ').replaceAll(RegExp(r'\s+'), ' ').trim();
        if (result.isNotEmpty && result != trimmed) {
          return result;
        }
      } catch (_) {}
    }

    return romanize(trimmed);
  }

  static String _kanaToRomaji(String input) => romanize(input) ?? input;

  static String? romanize(String input) {
    final trimmed = input.trim();
    if (trimmed.isEmpty || !needsRomanization(trimmed)) return null;

    final sb = StringBuffer();
    final runes = trimmed.runes.toList();
    var i = 0;

    while (i < runes.length) {
      final code = runes[i];

      // Hangul syllables: U+AC00..U+D7A3
      if (code >= 0xAC00 && code <= 0xD7A3) {
        final syl = code - 0xAC00;
        final lIdx = syl ~/ (21 * 28);
        final vIdx = (syl % (21 * 28)) ~/ 28;
        final tIdx = syl % 28;
        sb.write(_hangulL[lIdx]);
        sb.write(_hangulV[vIdx]);
        sb.write(_hangulT[tIdx]);
        i++;
        continue;
      }

      // Normalize Katakana (U+30A1..U+30F6) to Hiragana (U+3041..U+3096)
      final hira = _toHiragana(code);

      // Small tsu (っ / ッ): geminate next consonant
      if (hira == 0x3063) {
        if (i + 1 < runes.length) {
          final nextHira = _toHiragana(runes[i + 1]);
          final nextStr = _kanaMap[String.fromCharCode(nextHira)];
          if (nextStr != null && nextStr.isNotEmpty) {
            final c = nextStr[0];
            if ('bcdfghjklmnpqrstvwxyz'.contains(c)) {
              sb.write(c == 'c' ? 't' : c);
            }
          }
        }
        i++;
        continue;
      }

      // Prolonged sound mark (ー)
      if (code == 0x30FC) {
        final current = sb.toString();
        if (current.isNotEmpty) {
          final last = current[current.length - 1];
          if ('aeiou'.contains(last)) {
            sb.write(last);
          }
        }
        i++;
        continue;
      }

      // Try 2-character kana digraph (e.g., きゃ, しゃ, ちゃ, ふぁ)
      if (i + 1 < runes.length) {
        final hira2 = _toHiragana(runes[i + 1]);
        final pair = String.fromCharCodes([hira, hira2]);
        final mappedPair = _kanaDigraphs[pair];
        if (mappedPair != null) {
          sb.write(mappedPair);
          i += 2;
          continue;
        }
      }

      // Single kana
      final single = _kanaMap[String.fromCharCode(hira)];
      if (single != null) {
        sb.write(single);
      } else {
        sb.writeCharCode(code);
      }
      i++;
    }

    final result = sb.toString().replaceAll(RegExp(r'\s+'), ' ').trim();
    return result.isEmpty || result == trimmed ? null : result;
  }

  static int _toHiragana(int code) {
    if (code >= 0x30A1 && code <= 0x30F6) {
      return code - 0x60;
    }
    return code;
  }

  static const List<String> _hangulL = [
    'g', 'kk', 'n', 'd', 'tt', 'r', 'm', 'b', 'pp', 's',
    'ss', '', 'j', 'jj', 'ch', 'k', 't', 'p', 'h',
  ];

  static const List<String> _hangulV = [
    'a', 'ae', 'ya', 'yae', 'eo', 'e', 'yeo', 'ye', 'o', 'wa',
    'wae', 'oe', 'yo', 'u', 'wo', 'we', 'wi', 'yu', 'eu', 'ui', 'i',
  ];

  static const List<String> _hangulT = [
    '', 'k', 'k', 'k', 'n', 'n', 'n', 't', 'l', 'l',
    'l', 'l', 'l', 'l', 'l', 'l', 'm', 'p', 'p', 't',
    't', 'ng', 't', 't', 'k', 't', 'p', 't',
  ];

  static const Map<String, String> _kanaDigraphs = {
    'きゃ': 'kya', 'きゅ': 'kyu', 'きょ': 'kyo',
    'ぎゃ': 'gya', 'ぎゅ': 'gyu', 'ぎょ': 'gyo',
    'しゃ': 'sha', 'しゅ': 'shu', 'しょ': 'sho',
    'じゃ': 'ja', 'じゅ': 'ju', 'じょ': 'jo',
    'ちゃ': 'cha', 'ちゅ': 'chu', 'ちょ': 'cho',
    'にゃ': 'nya', 'にゅ': 'nyu', 'にょ': 'nyo',
    'ひゃ': 'hya', 'ひゅ': 'hyu', 'ひょ': 'hyo',
    'びゃ': 'bya', 'びゅ': 'byu', 'びょ': 'byo',
    'ぴゃ': 'pya', 'ぴゅ': 'pyu', 'ぴょ': 'pyo',
    'みゃ': 'mya', 'みゅ': 'myu', 'みょ': 'myo',
    'りゃ': 'rya', 'りゅ': 'ryu', 'りょ': 'ryo',
    'ふぁ': 'fa', 'ふぃ': 'fi', 'ふぇ': 'fe', 'ふぉ': 'fo',
    'てぃ': 'ti', 'でぃ': 'di', 'うぃ': 'wi', 'うぇ': 'we', 'うぉ': 'wo',
    'ヴぁ': 'va', 'ヴぃ': 'vi', 'ヴぇ': 've', 'ヴぉ': 'vo',
  };

  static const Map<String, String> _kanaMap = {
    'あ': 'a', 'い': 'i', 'う': 'u', 'え': 'e', 'お': 'o',
    'ぁ': 'a', 'ぃ': 'i', 'ぅ': 'u', 'ぇ': 'e', 'ぉ': 'o',
    'か': 'ka', 'き': 'ki', 'く': 'ku', 'け': 'ke', 'こ': 'ko',
    'が': 'ga', 'ぎ': 'gi', 'ぐ': 'gu', 'げ': 'ge', 'ご': 'go',
    'さ': 'sa', 'し': 'shi', 'す': 'su', 'せ': 'se', 'そ': 'so',
    'ざ': 'za', 'じ': 'ji', 'ず': 'zu', 'ぜ': 'ze', 'ぞ': 'zo',
    'た': 'ta', 'ち': 'chi', 'つ': 'tsu', 'て': 'te', 'と': 'to',
    'だ': 'da', 'ぢ': 'ji', 'づ': 'zu', 'で': 'de', 'ど': 'do',
    'な': 'na', 'に': 'ni', 'ぬ': 'nu', 'ね': 'ne', 'の': 'no',
    'は': 'ha', 'ひ': 'hi', 'ふ': 'fu', 'へ': 'he', 'ほ': 'ho',
    'ば': 'ba', 'び': 'bi', 'ぶ': 'bu', 'べ': 'be', 'ぼ': 'bo',
    'ぱ': 'pa', 'ぴ': 'pi', 'ぷ': 'pu', 'ぺ': 'pe', 'ぽ': 'po',
    'ま': 'ma', 'み': 'mi', 'む': 'mu', 'め': 'me', 'も': 'mo',
    'や': 'ya', 'ゆ': 'yu', 'よ': 'yo',
    'ゃ': 'ya', 'ゅ': 'yu', 'ょ': 'yo',
    'ら': 'ra', 'り': 'ri', 'る': 'ru', 'れ': 're', 'ろ': 'ro',
    'わ': 'wa', 'を': 'o', 'ん': 'n', 'ゐ': 'i', 'ゑ': 'e',
    'ゔ': 'vu', '　': ' ', '、': ', ', '。': '.', '「': '"', '」': '"',
  };
}
