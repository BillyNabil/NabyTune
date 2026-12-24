import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import '../services/audio_proxy.dart';
import '../services/library_service.dart';
import 'theme.dart';

class SettingsPage extends StatefulWidget {
  const SettingsPage({super.key});
  static const MethodChannel _systemChannel = MethodChannel('com.nabytune/system');

  @override
  State<SettingsPage> createState() => _SettingsPageState();
}

class _SettingsPageState extends State<SettingsPage> {
  String _cacheLabel = 'Calculating…';

  @override
  void initState() {
    super.initState();
    _loadCacheSize();
  }

  Future<void> _loadCacheSize() async {
    final bytes = await AudioProxyServer.instance.getCacheSizeBytes();
    if (!mounted) return;
    final mb = bytes / (1024 * 1024);
    setState(() {
      _cacheLabel = mb < 0.1 ? 'Empty' : '${mb.toStringAsFixed(1)} MB cached';
    });
  }

  Future<void> _clearCache() async {
    await AudioProxyServer.instance.clearCache();
    await _loadCacheSize();
    if (!mounted) return;
    ScaffoldMessenger.of(context).showSnackBar(
      const SnackBar(
        content: Text('Audio cache cleared'),
        duration: Duration(seconds: 2),
      ),
    );
  }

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
                'Playback & System',
                style: TextStyle(fontSize: 14, fontWeight: FontWeight.w700, color: NabyColors.textSecondary),
              ),
              const SizedBox(height: 6),
              ListTile(
                contentPadding: EdgeInsets.zero,
                leading: const Icon(Icons.notifications_active_outlined),
                title: const Text('System Notification Settings'),
                subtitle: const Text('Allow status bar & lockscreen controls'),
                trailing: const Icon(Icons.open_in_new_rounded, size: 18),
                onTap: () => SettingsPage._systemChannel
                    .invokeMethod('openNotificationSettings')
                    .catchError((_) {}),
              ),
              ListTile(
                contentPadding: EdgeInsets.zero,
                leading: const Icon(Icons.battery_saver_rounded),
                title: const Text('Background Playback (Battery)'),
                subtitle: const Text('Set Unrestricted on MIUI / HyperOS / HiOS so music never stops'),
                trailing: const Icon(Icons.open_in_new_rounded, size: 18),
                onTap: () => SettingsPage._systemChannel
                    .invokeMethod('openBatterySettings')
                    .catchError((_) {}),
              ),
              ListTile(
                contentPadding: EdgeInsets.zero,
                leading: const Icon(Icons.storage_rounded),
                title: const Text('Clear Audio Cache'),
                subtitle: Text(_cacheLabel),
                trailing: TextButton(
                  onPressed: _clearCache,
                  child: Text('Clear', style: TextStyle(color: accent)),
                ),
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
