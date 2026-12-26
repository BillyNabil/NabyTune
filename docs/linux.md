# NabyTune on Linux

Build the AppImage with `package-linux.sh`, or run `cargo run --release`
(needs the ALSA, D-Bus, xkbcommon, xcb and WebKitGTK 4.1 development files).

**Files.** Settings, library, listening history and the session: `$XDG_DATA_HOME/NabyTune`
(`~/.local/share/NabyTune`). Caches and `errors.log`: `$XDG_CACHE_HOME/NabyTune`.

**Signing in** uses the system's WebKitGTK 4.1. Without it, pass a signed-in `Cookie` header of
music.youtube.com on standard input: `NabyTune.AppImage --import-cookie`.

**Where the sign-in is kept.** In `account.bin`, readable by you only and encrypted (AES-256-GCM)
with a key NabyTune keeps in the system keyring, whichever answers for the Secret Service: GNOME
Keyring, KWallet, KeePassXC, pass. The proxy's password (`proxy.bin`) is kept the same way.

- *The system has no keyring:* the files are not encrypted, and only their permissions (0600) guard
  them. Anything running as you, or reading your disk or its backups, can use the session.
- *There is one, but it's locked or fails:* NabyTune says so and stays signed out until it opens;
  **Try again** is in Settings > Account. It never falls back to an unencrypted file by itself, and
  a proxy whose settings can't be read blocks the network rather than being skipped.
- *You'd rather it didn't ask* (a keyring behind a password or a smart card):
  **Keep the sign-in out of the keyring** in Settings > Account chooses the unencrypted file.

**Window materials.** Mica and Mica Alt are worked out from the wallpaper (Noctalia, swaybg, swww,
hyprpaper, KDE, GNOME; `mica_wallpaper=/path` in `gpui-proto.ini` picks another). Acrylic is the
compositor's blur, through ext-background-effect-v1 or KWin's protocol; where there is neither,
the window is only see-through.

**Title bar.** NabyTune draws its own. On X11 with no compositor running, the system draws one, and
NabyTune leaves its own window buttons out.

**The tray.** The icon is a StatusNotifierItem: KDE, Noctalia and Waybar show it, GNOME needs its
AppIndicator extension. With "Keep running in the tray" on (as it is unless turned off), the close button leaves NabyTune
playing; a click on the icon, or starting NabyTune again, brings the window back. The middle
button plays and pauses. Where nothing shows the icon, closing quits.

**Not there yet:** saving Wrapped cards, and desktop lyrics as an overlay (they open
as an ordinary window). Updates are announced but not installed.
