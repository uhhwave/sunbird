# Installing this fork

This fork is `uhhwave/sunbird`. Its site is
<https://uhhwave.github.io/sunbird> and its releases are at
<https://github.com/uhhwave/sunbird/releases>. The Windows launcher and
the in-app catalog have those fork URLs baked in, so a normal install
pulls this fork's loader and plugins, not upstream's. Set the environment
variable `SUNBIRD_SITE` before launching if you ever need to point the
launcher at a different catalog.

You need Discord's native Phoenix client first on desktop (Windows,
Linux, macOS). The fork site and release pages link the supported build;
compare its SHA-256 with the one listed next to the download. The pinned
desktop build right now is 2.0.1 (build 2498) from
`web/discord.json` in this repo.

After installing, open Discord through Sunbird and go to
Settings, then Sunbird. Toggle plugins there, change their settings,
install plugins from a file or URL, and open the JavaScript console.
`Ctrl+Shift+X` (macOS: `Cmd+Shift+X`) opens DevTools on desktop.

## Windows

1. Install Discord Phoenix from the linked mirror and verify its
   SHA-256 against the site listing.
2. Download `sunbird-windows-x86_64.exe` (or
   `sunbird-windows-aarch64.exe` on Arm) from the fork's
   [latest release](https://github.com/uhhwave/sunbird/releases/latest)
   and run it once. It installs to `%LOCALAPPDATA%\Sunbird`, adds
   **Sunbird** and **Sunbird (access gate only)** shortcuts, and starts
   Discord with the mod loaded. SmartScreen may ask first: "More info",
   then "Run anyway".
3. Launch Discord from the Sunbird shortcut from then on, not the
   Discord shortcut, so the loader is injected. The launcher checks for
   a newer fork loader on every start.

To uninstall, run `%LOCALAPPDATA%\Sunbird\sunbird.exe --uninstall`. That
removes the shortcuts and the install folder and never touches Discord.

### Installing a locally built Windows build

Build first, then install over the shortcuts' copy. This pins
`auto_update=false`, so the official catalog cannot replace your fork
build; updates then come from rebuilding and reinstalling, or from fork
releases.

```powershell
.\scripts\dev.ps1 -Desktop -Release -Install
```

`-Release` uses the fast `release-fast` profile. Add `-Ship` instead for
the exact shipped fat-LTO build (much slower). To install an existing
build without rebuilding:

```powershell
.\scripts\install-desktop.ps1
```

For the quick dev loop (build, restart Discord through the injector,
debug shell on `127.0.0.1:4242`), run `.\scripts\dev.ps1 -Desktop`.
The debug shell answers anyone on loopback and can run code with your
Discord session, so leave it off outside development. Set
`CARGO_TARGET_DIR` to this repo's `target` folder if you use an external
build directory.

## Linux

Needs `brotli` or `node` for unpacking. The installer lists Discord
Phoenix builds with the supported one first, checks the SHA-256,
installs Discord into `~/.local/opt/discord-phoenix`, and adds
**Sunbird** and **Sunbird (access gate only)** to your app menu. Run it
again to switch Discord builds.

```sh
curl -fsSL https://uhhwave.github.io/sunbird/plugins/install-discord.sh | sh
```

Leave "Install Sunbird for it" selected. Launch Discord from the Sunbird
menu entry afterwards.

To uninstall, end the install command with `--uninstall`:

```sh
curl -fsSL https://uhhwave.github.io/sunbird/plugins/install-discord.sh | sh -s -- --uninstall
```

That removes Discord Phoenix's folder and keeps your login, then prints
the command that removes Sunbird too.

## Android

The site builds a ready-to-install Sunbird APK in the browser (either
`com.discord` or side by side as `com.discord.phoenix`, with your plugin
selections). There is no patcher page deployed on the fork Pages site
root yet, so the two ways in are:

1. Build the APK from this checkout. On Linux, use the Nix devshell:

   ```sh
   nix develop
   nu scripts/phoenix.nu base.apk config.<abi>.apk config.<dpi>.apk config.<lang>.apk
   ```

   Use the split files from the Discord build you are patching, and the
   ABI split for your device (`config.arm64_v8a` or
   `config.armeabi_v7a`). `phoenix.nu` ends in a blocking `adb logcat`
   tail, so run it in the background. Signing uses the keys in
   `crates/patcher/keys/`, so builds install over each other without
   losing your login; install over the existing app instead of
   uninstalling first (`adb install-multiple -r` for split APKs).
2. Or build a stock Sunbird APK from the upstream site patcher, then add
   this fork's plugins from files in Sunbird settings. That gets you
   upstream's loader and catalog, not the fork's, so prefer option 1
   when testing fork changes.

On first launch, Sunbird downloads the selected plugins into app
storage. Unfinished downloads retry on the next launch, and removed
plugins stay removed across updates.

## iOS

The site patches a decrypted Discord IPA in the browser, either one you
select or one it fetches from a third-party mirror after checking it
against a known SHA-256, then you sideload the result with a tool such
as AltStore or Sideloadly.

1. Build or obtain the patched IPA. The fork Pages site does not deploy
   the patcher page yet, so use the upstream site patcher for a stock
   Sunbird IPA, or build the IPA from this checkout with the patcher web
   build (`crates/patcher-web`) for a fork loader. Sideload the result
   with AltStore or Sideloadly.
2. Open Discord, switch it to the new native client where it asks, and
   relaunch it once. Sunbird cannot sign with your own key from the
   site flow, so sideloading tools handle expiry and refresh.

## macOS (brief)

Quit Discord Phoenix and Sunbird, then run the same installer command as
Linux in Terminal with `brotli` or `node` installed, and leave "Install
Sunbird for it" selected:

```sh
curl -fsSL https://uhhwave.github.io/sunbird/plugins/install-discord.sh | sh
```

Discord Phoenix goes in `~/Applications/Discord Phoenix`; Sunbird is a
separate re-signed copy that starts with the mod loaded. Open Sunbird
from the path the installer prints. If banners or Dock badges are
missing, enable notifications for it in System Settings.

## When a Discord update gets ahead of Sunbird

Phoenix builds move fast. If a new Discord build misbehaves, turn
plugins off in Settings, then Sunbird. On Windows and Linux the
**Sunbird (access gate only)** shortcut starts Phoenix without the
plugin runtime until Sunbird catches up, and the next start lists any
patches that failed to locate in the new build. Desktop launchers check
for a newer loader before every start, so a fork release is the usual
fix. On Android, install the updated patched APK over the old one.
