import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import '../services/audio_proxy.dart';
import '../services/library_service.dart';
import '../services/lossless_service.dart';
import '../services/player_service.dart';
import 'theme.dart';

class SettingsPage extends StatefulWidget {
  const SettingsPage({super.key});
  static const MethodChannel _systemChannel = MethodChannel('com.nabytune/system');

  @override
  State<SettingsPage> createState() => _SettingsPageState();
}

class _SettingsPageState extends State<SettingsPage> {
  String _cacheLabel = 'Calculating…';
  final TextEditingController _addonController = TextEditingController();
  bool _addingAddon = false;
  String? _addonError;

  @override
  void initState() {
    super.initState();
    _loadCacheSize();
  }

  @override
  void dispose() {
    _addonController.dispose();
    super.dispose();
  }

  Future<void> _addAddon() async {
    final raw = _addonController.text.trim();
    if (raw.isEmpty || _addingAddon) return;
    setState(() {
      _addingAddon = true;
      _addonError = null;
    });
    try {
      final addon = await LosslessAddonService.instance.addAddon(raw);
      if (!mounted) return;
      _addonController.clear();
      setState(() => _addingAddon = false);
      ScaffoldMessenger.of(context).showSnackBar(
        SnackBar(
          content: Text('Added ${addon.name} (v${addon.version})'),
          duration: const Duration(seconds: 2),
        ),
      );
    } catch (e) {
      if (!mounted) return;
      setState(() {
        _addingAddon = false;
        _addonError = e.toString().replaceFirst('Exception: ', '').replaceFirst('FormatException: ', '');
      });
    }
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
    final lossless = LosslessAddonService.instance;
    final player = PlayerService.instance;

    return ListenableBuilder(
      listenable: Listenable.merge([lib, lossless, player]),
      builder: (context, _) {
        final accent = lib.accentColor;
        final activeLossless = player.losslessInfo;
        final losslessSubtitle = activeLossless != null
            ? activeLossless.statusLabel
            : lossless.addons.isEmpty
                ? 'Add an addon below to enable FLAC playback'
                : lossless.enabled
                    ? 'Plays FLAC from installed addons when available'
                    : 'Disabled — playing standard audio';

        return Scaffold(
          appBar: AppBar(title: const Text('Settings')),
          body: ListView(
            padding: const EdgeInsets.fromLTRB(16, 8, 16, 40),
            children: [
              const Text(
                'Lossless',
                style: TextStyle(fontSize: 14, fontWeight: FontWeight.w700, color: NabyColors.textSecondary),
              ),
              const SizedBox(height: 10),
              Container(
                decoration: BoxDecoration(
                  color: NabyColors.surface,
                  borderRadius: BorderRadius.circular(14),
                  border: Border.all(color: NabyColors.stroke),
                ),
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    SwitchListTile(
                      contentPadding: const EdgeInsets.symmetric(horizontal: 14, vertical: 2),
                      title: const Text(
                        'Play lossless',
                        style: TextStyle(fontWeight: FontWeight.w600, fontSize: 15),
                      ),
                      subtitle: Text(
                        losslessSubtitle,
                        style: const TextStyle(fontSize: 12.5, color: NabyColors.textSecondary),
                      ),
                      value: lossless.enabled,
                      activeThumbColor: accent,
                      onChanged: lossless.setEnabled,
                    ),
                    const Divider(color: NabyColors.stroke, height: 1),
                    Padding(
                      padding: const EdgeInsets.fromLTRB(14, 12, 14, 12),
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          const Text(
                            'Quality',
                            style: TextStyle(fontWeight: FontWeight.w600, fontSize: 15),
                          ),
                          const SizedBox(height: 2),
                          const Text(
                            'Hi-Res is larger: up to 24-bit/192 kHz, where the addon has it',
                            style: TextStyle(fontSize: 12.5, color: NabyColors.textSecondary),
                          ),
                          const SizedBox(height: 10),
                          _QualitySelector(
                            selected: lossless.quality,
                            accent: accent,
                            onChanged: lossless.setQuality,
                          ),
                        ],
                      ),
                    ),
                    for (final addon in lossless.addons) ...[
                      const Divider(color: NabyColors.stroke, height: 1),
                      ListTile(
                        contentPadding: const EdgeInsets.fromLTRB(14, 2, 6, 2),
                        leading: Icon(Icons.music_note_rounded, color: accent),
                        title: Text(
                          '${addon.name} · v${addon.version}',
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          style: const TextStyle(fontWeight: FontWeight.w600, fontSize: 14.5),
                        ),
                        subtitle: Text(
                          addon.baseUrl,
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          style: const TextStyle(fontSize: 12.5, color: NabyColors.textSecondary),
                        ),
                        trailing: IconButton(
                          icon: const Icon(Icons.close_rounded, size: 20),
                          tooltip: 'Remove addon',
                          onPressed: () => lossless.removeAddon(addon.baseUrl),
                        ),
                      ),
                    ],
                    const Divider(color: NabyColors.stroke, height: 1),
                    Padding(
                      padding: const EdgeInsets.fromLTRB(14, 12, 14, 14),
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          const Text(
                            'Add an addon',
                            style: TextStyle(fontWeight: FontWeight.w600, fontSize: 15),
                          ),
                          const SizedBox(height: 2),
                          const Text(
                            "Paste an addon's address and press Enter. None is built in.",
                            style: TextStyle(fontSize: 12.5, color: NabyColors.textSecondary),
                          ),
                          const SizedBox(height: 10),
                          Row(
                            children: [
                              Expanded(
                                child: TextField(
                                  controller: _addonController,
                                  enabled: !_addingAddon,
                                  keyboardType: TextInputType.url,
                                  textInputAction: TextInputAction.done,
                                  onSubmitted: (_) => _addAddon(),
                                  style: const TextStyle(fontSize: 13.5),
                                  decoration: InputDecoration(
                                    hintText: 'Addon address (https://...)',
                                    hintStyle: const TextStyle(
                                      fontSize: 13.5,
                                      color: NabyColors.textTertiary,
                                    ),
                                    isDense: true,
                                    filled: true,
                                    fillColor: NabyColors.card,
                                    contentPadding: const EdgeInsets.symmetric(
                                      horizontal: 12,
                                      vertical: 11,
                                    ),
                                    border: OutlineInputBorder(
                                      borderRadius: BorderRadius.circular(10),
                                      borderSide: const BorderSide(color: NabyColors.stroke),
                                    ),
                                    enabledBorder: OutlineInputBorder(
                                      borderRadius: BorderRadius.circular(10),
                                      borderSide: const BorderSide(color: NabyColors.stroke),
                                    ),
                                    focusedBorder: OutlineInputBorder(
                                      borderRadius: BorderRadius.circular(10),
                                      borderSide: BorderSide(color: accent),
                                    ),
                                  ),
                                ),
                              ),
                              const SizedBox(width: 8),
                              FilledButton(
                                onPressed: _addingAddon ? null : _addAddon,
                                style: FilledButton.styleFrom(
                                  padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 11),
                                  shape: RoundedRectangleBorder(
                                    borderRadius: BorderRadius.circular(10),
                                  ),
                                ),
                                child: _addingAddon
                                    ? SizedBox(
                                        width: 16,
                                        height: 16,
                                        child: CircularProgressIndicator(
                                          strokeWidth: 2,
                                          color: onAccentColor(accent),
                                        ),
                                      )
                                    : const Text('Add'),
                              ),
                            ],
                          ),
                          if (_addonError != null) ...[
                            const SizedBox(height: 8),
                            Text(
                              _addonError!,
                              style: const TextStyle(fontSize: 12, color: Colors.redAccent),
                            ),
                          ],
                        ],
                      ),
                    ),
                  ],
                ),
              ),
              const Divider(color: NabyColors.stroke, height: 28),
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

class _QualitySelector extends StatelessWidget {
  const _QualitySelector({
    required this.selected,
    required this.accent,
    required this.onChanged,
  });

  final LosslessQuality selected;
  final Color accent;
  final ValueChanged<LosslessQuality> onChanged;

  @override
  Widget build(BuildContext context) {
    return Container(
      padding: const EdgeInsets.all(3),
      decoration: BoxDecoration(
        color: NabyColors.card,
        borderRadius: BorderRadius.circular(10),
        border: Border.all(color: NabyColors.stroke),
      ),
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          for (final q in LosslessQuality.values)
            GestureDetector(
              onTap: () => onChanged(q),
              child: AnimatedContainer(
                duration: const Duration(milliseconds: 160),
                padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 7),
                decoration: BoxDecoration(
                  color: selected == q
                      ? accent.withValues(alpha: 0.22)
                      : Colors.transparent,
                  borderRadius: BorderRadius.circular(8),
                  border: selected == q
                      ? Border.all(color: accent.withValues(alpha: 0.8))
                      : Border.all(color: Colors.transparent),
                ),
                child: Text(
                  q.label,
                  style: TextStyle(
                    fontSize: 12.5,
                    fontWeight: selected == q ? FontWeight.w700 : FontWeight.w500,
                    color: selected == q ? Colors.white : NabyColors.textSecondary,
                  ),
                ),
              ),
            ),
        ],
      ),
    );
  }
}
