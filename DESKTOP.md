# BitChord Desktop

BitChord has a Kotlin Multiplatform shared module and a Compose Multiplatform
desktop application for macOS, Linux, and Windows. Desktop uses the JVM target, which is
the supported Compose Multiplatform desktop model.

The desktop app **is the phone app's interface**. Its screens, menus, player, icons, fonts and
wording are compiled from the phone's own source files in `app/src/main` (see `syncPhoneUi` in
`desktopApp/build.gradle.kts`), so a change to the phone's design reaches the PC with the next
build. Only what a computer needs on top is written here, in `desktop/shell`: the window's caption
buttons, right-click for a long press, and the keyboard.

From 900 dp wide the window is laid out for a mouse: the tabs in one long blurred bar across the
top, which is the title bar too, the playing song in another across the bottom, an album's cover
beside its songs, and the player's controls together in one place (`WideBars.kt`,
`LocalReleaseHeaderBeside`, `LocalPlayerControlsTogether`). A narrower window is the phone's layout,
floating bars and all. The phone app itself is the same as ever.

| Key | Does |
|---|---|
| Space | Play or pause |
| Escape, Alt+Left, the mouse's back button | Back: closes the top card, the player, then the page |
| Ctrl+F | Search |
| Ctrl+, | Settings |
| F5, Ctrl+R | Refresh the page |
| F11 | Full screen |

The desktop target uses Java 21.

On macOS (Apple Silicon or Intel), run it with a Java 21 JDK available in your environment:

```bash
./gradlew :desktopApp:run
```

On Linux, run it with the JDK and native libraries available in the shell:

On NixOS:
```bash
nix-shell -p jdk21 libglvnd glib gtk3 pango atk cairo cmake gdk-pixbuf libXtst libXxf86vm alsa-lib ffmpeg_6 --run '\
  export LD_LIBRARY_PATH="$(nix eval --raw nixpkgs#libglvnd.outPath)/lib:$(nix eval --raw nixpkgs#glib.out)/lib:$(nix eval --raw nixpkgs#gtk3.outPath)/lib:$(nix eval --raw nixpkgs#pango.out)/lib:$(nix eval --raw nixpkgs#atk.outPath)/lib:$(nix eval --raw nixpkgs#cairo.outPath)/lib:$(nix eval --raw nixpkgs#gdk-pixbuf.outPath)/lib:$(nix eval --raw nixpkgs#libXtst.outPath)/lib:$(nix eval --raw nixpkgs#libXxf86vm.outPath)/lib:$(nix eval --raw nixpkgs#alsa-lib.outPath)/lib:$(nix eval --raw nixpkgs#ffmpeg_6.lib)/lib:$HOME/.openjfx/cache/21.0.6+3/amd64:/run/opengl-driver/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"; \
  bash ./gradlew :desktopApp:run
'
```

On Windows, use a Java 21 shell or install and select a Java 21 JDK before
running `gradlew.bat :desktopApp:run`.

## Installing on Windows

GitHub builds the Windows app on every push that touches it. There are two places to get it:

- **A test build:** the repository's *Actions* tab, *Windows app*, the latest run, then
  *BitChord-windows* under *Artifacts*. You have to be signed in to GitHub.
- **A release:** the [releases page](https://github.com/Klobay/BitChord/releases), once one has
  been published. See [docs/DESKTOP_RELEASES.md](docs/DESKTOP_RELEASES.md).

Each download carries its own Java runtime, the FFmpeg and ONNX natives, the Automix analyser and
its models. No JDK or codec pack has to be installed first.

| Download | Notes |
|---|---|
| `BitChord-<version>-windows-x64-setup.exe` | The ordinary installer. Installs for the current user, so it never asks for an administrator. Run a newer one to update. |
| `BitChord-<version>-windows-x64.msi` | The same thing for anyone who deploys by MSI. |
| `BitChord-<version>-windows-x64-portable.zip` | Unzip anywhere and run `BitChord.exe`. Nothing to install. |

**"Windows protected your PC".** The app is not code-signed, so SmartScreen warns about an unknown
publisher the first time. Choose *More info*, then *Run anyway*.

**Uninstalling.** Use *Settings*, *Apps*, or `Uninstall.exe` in the app's folder. Downloaded songs
always stay. Settings, history and sign-ins stay too unless you switch on their removal.

**Without a window.** `setup.exe /S` installs, `/D=<folder>` says where, and `Uninstall.exe /S`
removes the app and keeps the settings.

There are no ready-made macOS or Linux downloads here. The app still builds for both; see
[Building the packages yourself](#building-the-packages-yourself).

**Windows and the Visual C++ runtime.** The Automix analyser is linked against a
static C runtime, so on almost every machine there is nothing to install. If
BitChord starts but Automix never analyses anything, install the
[Microsoft Visual C++ 2015–2022 Redistributable (x64)](https://aka.ms/vs/17/release/vc_redist.x64.exe)
and restart it — that is the one dependency the bundled runtime cannot carry
itself, because Windows expects it to be a system component.

## Building the packages yourself

jpackage builds a package by driving the target platform's own tooling, so each
one has to be built on the platform it is for. For Windows, CI does it; see
[`.github/workflows/windows.yml`](.github/workflows/windows.yml).

On macOS (the result is unsigned, so clear its quarantine flag with
`xattr -cr /Applications/BitChord.app` if Gatekeeper refuses to open it):

```bash
# Builds the disk image (.dmg) installer
./gradlew :desktopApp:packageDmg

# Builds the .pkg installer
./gradlew :desktopApp:packagePkg

# Standalone BitChord.app bundle
./gradlew :desktopApp:createDistributable
# Output is at: desktopApp/build/compose/binaries/main/app/BitChord.app
```

On Linux — `rpm`, `fakeroot` and `binutils` must be installed for the packages,
and `file` for the AppImage:

```bash
bash ./gradlew :desktopApp:packageDeb
bash ./gradlew :desktopApp:packageRpm

# The AppImage is wrapped around the app image jpackage produces.
bash ./gradlew :desktopApp:createDistributable
desktopApp/packaging/appimage.sh \
  desktopApp/build/compose/binaries/main/app/BitChord \
  dist/BitChord-linux-x86_64.AppImage
```

On Windows — [WiX Toolset 3](https://github.com/wixtoolset/wix3/releases) must
be on `PATH` for the `.msi`, which jpackage builds with it. The installer needs
[Rust](https://rustup.rs) instead:

```bat
gradlew.bat :desktopApp:packageMsi

REM The portable build is the app image, zipped.
gradlew.bat :desktopApp:createDistributable

REM The installer is its own small program with the app image packed inside it.
cd desktopApp\installer
cargo build --release
target\release\pack target\release\bitchord-setup.exe ^
  ..\build\compose\binaries\main\app\BitChord 1.11.1 BitChord-setup.exe
```

The installer's source is in [`desktopApp/installer`](desktopApp/installer). Its screens can be
looked at on any system, as pictures: `cargo run --bin pictures -- <folder>`.

Pass `-Pbitchord.version=1.2.3` to stamp a version other than the phone app's, which is in the root
`build.gradle.kts`; a release build takes it from the tag.
