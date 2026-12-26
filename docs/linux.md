# NabyTune on Linux

Build the AppImage with `package-linux.sh`, or run `cargo run --release`
(needs the ALSA, D-Bus, xkbcommon, xcb and WebKitGTK 4.1 development files).

**Files.** Settings, library, listening history and the session: `$XDG_DATA_HOME/NabyTune`
(`~/.local/share/NabyTune`). Caches and `errors.log`: `$XDG_CACHE_HOME/NabyTune`.

**Signing in** uses WebKitGTK 4.1 and requires explicit confirmation of your channel.
To save your sign-in or SOCKS5 settings, install and unlock a Secret Service provider
such as GNOME Keyring or KWallet. NabyTune encrypts account.bin and proxy.bin with
a key stored there. If Secret Service is missing or unavailable, saving fails and
existing files stay unchanged. Guest playback works without a keyring when no proxy
is configured. If saved proxy settings cannot be opened, network requests stay blocked.
Unlock the keyring and try again. Local playback remains available.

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
