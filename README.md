<div align="center">

<br/>
<br/>

<img src="Logo.png" alt="BitChord app icon" width="200" />

# BitChord for Windows

### The YouTube Music client with the phone app's design, as one native program written in Rust

<br/>

[![Windows 10 and 11](https://img.shields.io/badge/Windows-10%20%7C%2011-blue?style=for-the-badge&labelColor=0d1117)](#download)
[![Written in Rust](https://img.shields.io/badge/Rust-native-orange?style=for-the-badge&labelColor=0d1117)](desktopRust)
[![License](https://img.shields.io/badge/License-GPLv3-green?style=for-the-badge&labelColor=0d1117)](LICENSE)

<br/>

[**Download**](#download) · [**Features**](#features) · [**Keyboard**](#keyboard) · [**Build it**](#build) · [**Credits**](#credits) · [**Disclaimer**](#disclaimer)

<br/>

<img src="docs/screenshots/desktop-player.webp" alt="The full player: the cover on the left, the controls on the right, over a backdrop in the cover's colours" width="100%" />

<table>
  <tr>
    <td width="50%"><img src="docs/screenshots/desktop-album.webp" alt="An album page: the cover beside its songs" /></td>
    <td width="50%"><img src="docs/screenshots/desktop-explore.webp" alt="The Explore page: moods and genres" /></td>
  </tr>
</table>

</div>

> [!IMPORTANT]
> BitChord is not affiliated with, endorsed by, or connected to YouTube or Google in any way. Use it at your own discretion.

This is a fork of [BitChord](https://github.com/kushagrasinghx/BitChord), the Android app, with a desktop version of its own. It has the phone app's screens, colours, springs and transitions, laid out for a mouse and a wide window. There is no Java and no web page behind it: the window is drawn on the graphics card with Direct3D 12, and nothing is redrawn while nothing moves.

> [!NOTE]
> The Rust app is new. So far it has been tested under Wine and by its automated tests, and not yet confirmed on real Windows PCs.

---

<h1 align="center"><a id="features"></a>Features</h1>

<table>
  <tr>
    <td width="50%" valign="top">

#### Playback
- **Search, browse and play** anything available on YouTube Music.
- **Lossless audio** from a module source you set up, with YouTube Music as fallback.
- **Gapless playback and crossfade**, adjustable from 0 to 12 seconds.
- **Automix [Beta]**: transitions with matched beats and tempo.
- **Downloads** for listening offline.
- **Local music** from a folder you choose.
- **Equalizer**, spatial audio, skip silence, and speed from 0.5× to 2×.
- **Sleep timer**, with an optional fade-out.

#### Accounts
- **Google sign-in**, with several accounts and profiles.
- **Spotify import**: bring playlists over from a link or your account.
- **Discord Rich Presence**.
- **Scrobbling** to Last.fm and ListenBrainz.
- **Listen Together**: the same song, in sync, with friends.
- **Listening history** that follows your account: what you play here is told to YouTube Music, and Recents is fetched again after every song.

#### Your phone
- **BitChord on your phone, linked**: open the phone button at the top, pick the phone and check that both show the same code. No server is involved, only your own network.
- **See and control** what the phone plays, from the PC.
- **Move the music** to the phone or back, with its queue and position.

    </td>
    <td width="50%" valign="top">

#### Experience
- **Word-by-word lyrics** from eleven sources, with translation.
- **Animated covers** and artist videos.
- **Colours from the cover** across the player and its bars.
- **Blurred bars**, with an optional liquid-glass look.
- **Replay**: your minutes, top songs, artists and genres.
- **Light and dark**, in 20 languages.

#### Made for a PC
- **One bar across the top** for the tabs, which is the title bar too, and one across the bottom for the song.
- **Windows media controls** and media keys.
- **Tray icon**, and playing on when the window is closed.
- **Choice of sound output**, in 16-bit or 32-bit float.
- **A narrow window** becomes the phone's layout.
- **An installer and uninstaller** in the app's own style.

    </td>
  </tr>
</table>

---

<h1 align="center"><a id="download"></a>Download</h1>

Finished versions go on the [releases page](https://github.com/Klobay/BitChord/releases). For a test build, open the [Actions tab](https://github.com/Klobay/BitChord/actions/workflows/windows-rust.yml), choose the latest successful run and take **BitChord-rust** under *Artifacts*. You have to be signed in to GitHub for that.

| File | What it is |
|---|---|
| `BitChord-<version>-windows-x64-setup.exe` | The installer. It installs for you alone, so it never asks for an administrator. Run a newer one to update. |
| `BitChord-<version>-windows-x64-portable.zip` | Unzip it anywhere and run `BitChord.exe`. |

- **"Windows protected your PC"**: the app isn't code-signed, so Windows warns about an unknown publisher the first time. Choose *More info*, then *Run anyway*.
- **Coming from the earlier desktop app**: install over it. Settings and sign-ins are carried over.
- **Uninstalling** keeps your downloaded songs. Settings, history and sign-ins stay too, unless you choose to remove them.
- **Signing in with Google** uses Microsoft Edge WebView2, which Windows 11 and most Windows 10 PCs already have.

---

<h1 align="center"><a id="keyboard"></a>Keyboard</h1>

| Key | Does |
|---|---|
| Space | Play or pause |
| Escape, Alt+Left, the mouse's back button | Back |
| Ctrl+F | Search |
| Ctrl+, | Settings |
| F5, Ctrl+R | Refresh the page |
| F11 | Full screen |

---

<h1 align="center"><a id="phone"></a>Linking your phone</h1>

1. Have both on the same Wi-Fi or Ethernet network. The phone's hotspot and USB tethering work too.
2. On the phone, use BitChord 1.11 or newer and turn on *Settings › Connect to PC › Visible to your PC*.
3. On the PC, choose the phone button in the top bar, then your phone.
4. Both show a code. If it is the same, allow it on the phone.

After that they find each other by themselves. If the app ever goes wrong, `%APPDATA%\BitChord\problems.txt` says what happened, which helps in a bug report.

---

<h1 align="center"><a id="build"></a>Build it</h1>

You need [Rust](https://rustup.rs) and, on Windows, the *Desktop development with C++* tools of Visual Studio. [NASM](https://www.nasm.us) is optional and makes animated covers quicker to decode.

```bash
cd desktopRust
cargo run --release -p bitchord
```

Run the tests:

```bash
cargo test
```

Last.fm sign-in and a default Listen Together server need `LASTFM_API_KEY`, `LASTFM_API_SECRET` and `LISTEN_TOGETHER_SERVER` set in the environment while building. Everything else works without them.

The app also runs on Linux, which is meant for development. It needs the ALSA, Fontconfig and FreeType development packages.

| Folder | Holds |
|---|---|
| [`desktopRust/app`](desktopRust/app) | The window, the screens, the player |
| [`desktopRust/kit`](desktopRust/kit) | The interface layer, on Skia: layout, text, animation, blur |
| [`desktopRust/core`](desktopRust/core) | YouTube Music, streams, lyrics, accounts |
| [`desktopRust/audio`](desktopRust/audio), [`mix`](desktopRust/mix), [`clip`](desktopRust/clip) | Decoding and output, Automix, animated covers |
| [`desktopRust/host`](desktopRust/host) | What belongs to Windows: media controls, tray, sign-in window |
| [`desktopApp/installer`](desktopApp/installer) | The installer and uninstaller |

[PLAN.md](desktopRust/PLAN.md) says how it fits together. [windows-rust.yml](.github/workflows/windows-rust.yml) has every step from source to installer.

### The other apps in this repository

- **Android**: the original app, in [`app`](app). Get it from [its own releases](https://github.com/kushagrasinghx/BitChord/releases).
- **The earlier desktop app**, in Kotlin: see [DESKTOP.md](DESKTOP.md).

---

<h1 align="center"><a id="credits"></a>Credits</h1>

BitChord is made by [kushagrasinghx](https://github.com/kushagrasinghx/BitChord) and [its contributors](https://github.com/kushagrasinghx/BitChord/graphs/contributors). The design, the idea and most of what this app knows about YouTube Music come from them. If BitChord has earned a spot in your rotation, support its author on [Ko-fi](https://ko-fi.com/kushagrasinghx) or [PayPal](https://paypal.me/kuxhagrasingh).

- **Lyrics**: [lrc.red](https://lrc.red), [BiniLyrics](https://github.com/binimum), [BetterLyrics](https://github.com/better-lyrics/better-lyrics), [LyricsPlus](https://github.com/ibratabian17/YouLyPlus), [Unison](https://unison.boidu.dev), [KuGou](https://www.kugou.com), [LRCLIB](https://lrclib.net) and [Genius](https://genius.com).
- **Lyrics animation**: [binimum](https://github.com/binimum/am-lyrics).

To contribute, read the [Contributing Guide](CONTRIBUTING.md) and the [Code of Conduct](CODE_OF_CONDUCT.md) first.

Covers and names in the screenshots belong to their owners.

---

<div align="center">

<h1><a id="disclaimer"></a>Disclaimer & Legal Notice</h1>

BitChord is an independent, community-driven third-party audio player and client. It is **not** associated with Google LLC, YouTube Music, Deezer, Telegram, or any of their parent companies.

* **No Media Hosting:** BitChord does not host, upload, or store copyrighted music files. It operates strictly as an interface to scan local device storage or stream media directly from public, public-facing, or user-authenticated APIs.
* **Fair Use & API Usage:** This software is created solely for personal research, educational, and fair-use purposes. The user is entirely responsible for ensuring their usage aligns with their local copyright laws and YouTube Terms of Service.
* **No Ad-Blocking Guarantee:** While BitChord focuses on providing a clean listening environment, it does not guarantee permanent bypasses or modifications to commercial third-party platform conditions.
* **Copyleft:** BitChord is free software under the GPLv3. The license does not let anyone forbid others from selling or redistributing copies, but any distribution must come with the Corresponding Source under the same license.

</div>

---

<div align="center">

<h1><a id="license"></a>License</h1>

This project is licensed under the **GNU General Public License v3.0 (GPLv3)**. See the [LICENSE](LICENSE) file for details.

</div>
