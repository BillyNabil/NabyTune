import 'package:flutter/material.dart';

class NabyColors {
  static const Color bg = Color(0xFF141414);
  static const Color surface = Color(0xFF1E1E1E);
  static const Color card = Color(0xFF262626);
  static const Color dock = Color(0xFF2B2B2B);
  static const Color stroke = Color(0x16FFFFFF);
  static const Color textPrimary = Color(0xFFFFFFFF);
  static const Color textSecondary = Color(0xBEFFFFFF);
  static const Color textTertiary = Color(0x88FFFFFF);
}

Color onAccentColor(Color accent) {
  return accent.computeLuminance() > 0.35 ? const Color(0xFF111408) : Colors.white;
}

ThemeData buildNabyTheme(Color accent) {
  final onAccent = onAccentColor(accent);
  return ThemeData(
    brightness: Brightness.dark,
    useMaterial3: true,
    scaffoldBackgroundColor: NabyColors.bg,
    colorScheme: ColorScheme.dark(
      primary: accent,
      onPrimary: onAccent,
      surface: NabyColors.surface,
      onSurface: NabyColors.textPrimary,
    ),
    appBarTheme: const AppBarTheme(
      backgroundColor: NabyColors.bg,
      elevation: 0,
      scrolledUnderElevation: 0,
      titleTextStyle: TextStyle(
        color: NabyColors.textPrimary,
        fontSize: 22,
        fontWeight: FontWeight.w700,
        letterSpacing: -0.3,
      ),
    ),
    snackBarTheme: SnackBarThemeData(
      behavior: SnackBarBehavior.floating,
      backgroundColor: NabyColors.dock,
      contentTextStyle: const TextStyle(color: NabyColors.textPrimary, fontSize: 13.5),
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(12),
        side: const BorderSide(color: NabyColors.stroke),
      ),
    ),
    segmentedButtonTheme: SegmentedButtonThemeData(
      style: ButtonStyle(
        backgroundColor: WidgetStateProperty.resolveWith((states) {
          return states.contains(WidgetState.selected) ? accent : NabyColors.surface;
        }),
        foregroundColor: WidgetStateProperty.resolveWith((states) {
          return states.contains(WidgetState.selected) ? onAccent : NabyColors.textSecondary;
        }),
        side: WidgetStateProperty.all(const BorderSide(color: NabyColors.stroke)),
        textStyle: WidgetStateProperty.all(
          const TextStyle(fontSize: 13, fontWeight: FontWeight.w600),
        ),
      ),
    ),
    filledButtonTheme: FilledButtonThemeData(
      style: FilledButton.styleFrom(
        backgroundColor: accent,
        foregroundColor: onAccent,
        shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(12)),
        textStyle: const TextStyle(fontWeight: FontWeight.w700),
      ),
    ),
    navigationBarTheme: NavigationBarThemeData(
      backgroundColor: NabyColors.surface,
      height: 66,
      indicatorColor: accent.withValues(alpha: 0.18),
      iconTheme: WidgetStateProperty.resolveWith((states) {
        final selected = states.contains(WidgetState.selected);
        return IconThemeData(color: selected ? accent : NabyColors.textSecondary);
      }),
      labelTextStyle: WidgetStateProperty.resolveWith((states) {
        final selected = states.contains(WidgetState.selected);
        return TextStyle(
          fontSize: 12,
          fontWeight: selected ? FontWeight.w600 : FontWeight.w500,
          color: selected ? accent : NabyColors.textSecondary,
        );
      }),
    ),
  );
}

String formatDuration(Duration d) {
  final totalSec = d.inSeconds;
  if (totalSec < 0) return '0:00';
  final h = totalSec ~/ 3600;
  final m = (totalSec % 3600) ~/ 60;
  final s = totalSec % 60;
  if (h > 0) {
    return '$h:${m.toString().padLeft(2, '0')}:${s.toString().padLeft(2, '0')}';
  }
  return '$m:${s.toString().padLeft(2, '0')}';
}
