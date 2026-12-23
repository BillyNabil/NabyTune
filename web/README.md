# NabyTune for the web

Open the [interactive website](https://nabytune.vercel.app/) for [NabyTune for Windows](https://github.com/BillyNabil/NabyTune). Spin a CD, switch lyric layouts, try the equalizer and browse sample Wrapped designs.

## Run locally

Use Node.js 22 or newer. In this folder run the following commands.

```sh
npm ci
npm run dev
```

Open the printed address, normally [http://127.0.0.1:4176](http://127.0.0.1:4176). The development server rebuilds on startup. Run `npm run build` again and reload after editing source files. A local HTTP origin is needed for the YouTube player and WebGL image textures.

The prebuilt Windows bundle also includes `Open NabyTune.cmd`. Launch it with Node installed and leave the terminal open while you explore the site. Press Ctrl+C to stop the loopback server.

## Build and verify

```sh
npm run build
npm test
node test.mjs --online
```

The first two commands build and check the static output, app links, all three players, lyrics parser, asset references, and local HTTP byte ranges for both films. The optional online check requests YouTube metadata, validates the three timed lyric sheets and checks the two Windows release downloads. To check deployed assets use `node test.mjs --url=https://your-domain.example/` after a local build.

Serve only `dist/`. In Vercel, select the directory that contains this README as the project root (`web/` in the NabyTune repository). The included configuration installs the pinned dependencies, runs the build and checks, and serves `dist/`. No API key or server-side application is needed.

## Controls

- Use the physical buttons or choose the track name to open the three-song list. Drag the disc in a circle to seek. Space toggles playback with focus outside other controls.
- Scroll to the player, choose a layout, then select a lyric line to play from that point. Use the language control for original, romanized or stacked lyrics. Use Escape to dismiss popovers, the expanded view or the media viewer.
- Try the mini player and desktop lyrics under Features. Drag each widget across its desktop. The equalizer works on a local test loop or an audio file opened in that browser.
- Drag the Wrapped gallery, tap a card to center it, or use the left and right keys while the carousel has focus. Select the center card to enlarge it.

## Implementation

- `src/hifi.js`, `src/finishes.js` and `src/deck.js` build the Three.js player. A CSS version uses the same motion path when WebGL 2 is unavailable.
- `src/main.js` and `src/interlude.js` drive GSAP, ScrollTrigger, Flip, Lenis and the travelling disc. The site respects reduced motion.
- `src/catalog.js` is the track list. `src/stream.js` keeps one visible YouTube iframe mounted as it moves between sections. `src/music.js` coordinates playback, seek, the queue, the highlighted text and the desktop widgets.
- `src/lyrics.js` fetches line timings from LRCLIB. `src/reading-data.js` supplies a small token dictionary and segmentation hints. Original text stays available if a reading is missing. The lyric fill interpolates within each line. Kaiju includes an offset for the official video's intro.
- `src/chapters.js` handles the feature controls, Windows screenshots and gallery. `src/equalizer.js` handles the five Web Audio filters and live meter.
- `build.mjs` renders the HTML, inlines SVG controls, bundles scripts and CSS with esbuild and copies the media. Set the Windows release version once in `build.mjs`. Both download links, the release notes and the page metadata use it.

## Media and privacy

The three commercial recordings play from the official YouTube embeds after a user action. Suzume opens at its first verse and Kaiju skips part of the music video intro. Use the restart icon to begin at zero. YouTube availability can vary by region and browser settings. If playback fails, retry or follow the direct track link. An internet connection is also needed for lyric lookup and Windows release downloads.

The site has no account system, upload endpoint or site analytics. It requests the selected lyric sheet from LRCLIB and loads YouTube when the listener starts a song. A file selected in the equalizer stays in the browser. The equalizer cannot modify the cross-origin YouTube stream. The wave on the CD deck is decorative. The meter in the equalizer reads real audio.

## Credits

| Track | Recording | Cover and release |
| --- | --- | --- |
| Suzume · RADWIMPS feat. Toaka | [YouTube](https://www.youtube.com/watch?v=9LW9DpmhrPE) | [Single](https://music.apple.com/us/album/1647111945) |
| Haru wo Tsugeru · yama | [YouTube](https://www.youtube.com/watch?v=EwpKUV0ECvQ) | [Single](https://music.apple.com/us/album/1506186425) |
| Kaiju · sakanaction | [YouTube](https://www.youtube.com/watch?v=a8dgNdJVluc) | [Single](https://music.apple.com/us/album/kaiju/1795905599?i=1795905600) |

NabyTune by BillyNabil builds on [BitChord](https://github.com/kushagrasinghx/BitChord). Screenshots and Wrapped examples come from the [NabyTune project](https://github.com/BillyNabil/NabyTune/tree/main/docs/screenshots). The film in both orientations features [Car – Car Promo Beat](https://pixabay.com/music/beats-car-car-promo-beat-566168/) by vaitsez and sound design from Botanica v4. The EQ test loop was made for this site.

Timed lines come from [LRCLIB](https://lrclib.net/). Readings use IPADIC via Kuromoji and WanaKana. See [IPADIC notice](assets/notices/ipadic.txt), [Geist OFL](assets/fonts/OFL.txt), [Three.js license](assets/notices/three.txt), [Lenis license](assets/notices/lenis.txt) and [GSAP terms](https://gsap.com/standard-license). Recordings, lyrics, artwork and film audio remain subject to their respective owners' rights. Credits do not grant permission to redistribute the underlying media.
