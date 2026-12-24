import 'dart:async';
import 'dart:ui';
import 'package:flutter/material.dart';
import 'package:just_audio_background/just_audio_background.dart';
import 'services/library_service.dart';
import 'ui/home_page.dart';
import 'ui/library_page.dart';
import 'ui/mini_player.dart';
import 'ui/search_page.dart';
import 'ui/theme.dart';

Future<void> main() async {
  WidgetsFlutterBinding.ensureInitialized();

  // Prevent unhandled framework or async errors from force-closing the app on Android/MIUI.
  FlutterError.onError = (details) {
    FlutterError.presentError(details);
  };
  PlatformDispatcher.instance.onError = (error, stack) {
    return true;
  };

  try {
    await JustAudioBackground.init(
      androidNotificationChannelId: 'com.nabytune.nabytune_flutter.media',
      androidNotificationChannelName: 'NabyTune Playback',
      androidNotificationIcon: 'drawable/ic_stat_nabytune',
      androidNotificationOngoing: true,
      androidStopForegroundOnPause: true,
      preloadArtwork: true,
    );
  } catch (_) {
    // Continue running even if an OEM ROM restricts background service binding on cold start
  }

  try {
    await LibraryService.instance.init();
  } catch (_) {}

  runApp(const NabyTuneApp());
}

class NabyTuneApp extends StatelessWidget {
  const NabyTuneApp({super.key});

  @override
  Widget build(BuildContext context) {
    return ListenableBuilder(
      listenable: LibraryService.instance,
      builder: (context, _) {
        return MaterialApp(
          title: 'NabyTune',
          debugShowCheckedModeBanner: false,
          theme: buildNabyTheme(LibraryService.instance.accentColor),
          home: const _MainShell(),
        );
      },
    );
  }
}

class _MainShell extends StatefulWidget {
  const _MainShell();

  @override
  State<_MainShell> createState() => _MainShellState();
}

class _MainShellState extends State<_MainShell> {
  int _index = 0;

  static const _pages = [
    HomePage(),
    SearchPage(),
    LibraryPage(),
  ];

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      body: Stack(
        children: [
          IndexedStack(index: _index, children: _pages),
          const Positioned(
            left: 0,
            right: 0,
            bottom: 0,
            child: MiniPlayer(),
          ),
        ],
      ),
      bottomNavigationBar: NavigationBar(
        selectedIndex: _index,
        onDestinationSelected: (i) => setState(() => _index = i),
        destinations: const [
          NavigationDestination(
            icon: Icon(Icons.home_outlined),
            selectedIcon: Icon(Icons.home_rounded),
            label: 'Home',
          ),
          NavigationDestination(
            icon: Icon(Icons.search_rounded),
            selectedIcon: Icon(Icons.search_rounded),
            label: 'Search',
          ),
          NavigationDestination(
            icon: Icon(Icons.library_music_outlined),
            selectedIcon: Icon(Icons.library_music_rounded),
            label: 'Library',
          ),
        ],
      ),
    );
  }
}
