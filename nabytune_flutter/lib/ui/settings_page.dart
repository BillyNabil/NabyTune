import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import '../services/library_service.dart';
import 'theme.dart';

class SettingsPage extends StatelessWidget {
  const SettingsPage({super.key});
  static const MethodChannel _systemChannel = MethodChannel('com.nabytune/system');

  @override
  Widget build(BuildContext context) {
    final lib = LibraryService.instance;

    return ListenableBuilder(
      listenable: lib,
      builder: (context, _) {
        final accent = lib.accentColor;
        return Scaffold(
          appBar: AppBar(title: const Text('Settings')),
          body: ListView(
            padding: const EdgeInsets.fromLTRB(16, 8, 16, 40),
            children: [
              const Text(
                'Lyrics',
                style: TextStyle(fontSize: 14, fontWeight: FontWeight.w700, color: NabyColors.textSecondary),
              ),
              const SizedBox(height: 6),
              SwitchListTile(
                contentPadding: EdgeInsets.zero,
                title: const Text('Romaji / Latin subtitles'),
                subtitle: const Text('Show pronunciation below Japanese & Korean lyrics'),
                value: lib.showRomaji,
                activeThumbColor: accent,
                onChanged: lib.setShowRomaji,
              ),
              const Divider(color: NabyColors.stroke, height: 28),
              const Text(
                'Notifications & Lockscreen',
                style: TextStyle(fontSize: 14, fontWeight: FontWeight.w700, color: NabyColors.textSecondary),
              ),
              const SizedBox(height: 6),
              ListTile(
                contentPadding: EdgeInsets.zero,
                leading: const Icon(Icons.notifications_active_outlined),
                title: const Text('System Notification Settings'),
                subtitle: const Text('Open Android notification & lockscreen settings for NabyTune'),
                trailing: const Icon(Icons.open_in_new_rounded, size: 18),
                onTap: () => _systemChannel.invokeMethod('openNotificationSettings'),
              ),
              const Divider(color: NabyColors.stroke, height: 28),
              const Text(
                'Appearance',
                style: TextStyle(fontSize: 14, fontWeight: FontWeight.w700, color: NabyColors.textSecondary),
              ),
              const SizedBox(height: 6),
              SwitchListTile(
                contentPadding: EdgeInsets.zero,
                title: const Text('Follow cover colour'),
                subtitle: const Text('Match accent colour to the playing song artwork'),
                value: lib.followCover,
                activeThumbColor: accent,
                onChanged: lib.setFollowCover,
              ),
              const SizedBox(height: 12),
              const Text(
                'Default Accent Colour',
                style: TextStyle(fontSize: 15, fontWeight: FontWeight.w600),
              ),
              const SizedBox(height: 12),
              Wrap(
                spacing: 14,
                runSpacing: 14,
                children: LibraryService.accentPresets.map((preset) {
                  final c = Color(preset.color);
                  final selected = lib.pickedAccent.toARGB32() == c.toARGB32();
                  return GestureDetector(
                    onTap: () => lib.setAccentColor(c),
                    child: Column(
                      mainAxisSize: MainAxisSize.min,
                      children: [
                        Container(
                          width: 44,
                          height: 44,
                          decoration: BoxDecoration(
                            color: c,
                            shape: BoxShape.circle,
                            border: selected
                                ? Border.all(color: Colors.white, width: 3)
                                : null,
                          ),
                          child: selected
                              ? Icon(Icons.check_rounded, color: onAccentColor(c))
                              : null,
                        ),
                        const SizedBox(height: 4),
                        Text(
                          preset.name,
                          style: TextStyle(
                            fontSize: 11.5,
                            color: selected ? Colors.white : NabyColors.textSecondary,
                          ),
                        ),
                      ],
                    ),
                  );
                }).toList(),
              ),
            ],
          ),
        );
      },
    );
  }
}
