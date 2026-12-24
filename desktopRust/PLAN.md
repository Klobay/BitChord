# BitChord for Windows, in Rust

The desktop app rewritten as one native program: no Java, no web view, same design, same motion.
`desktopApp/` (Kotlin) stays the reference, and the shipped app, until this one can do everything it does.

## How it is built

| Crate | Holds |
|---|---|
| `kit` | The UI layer, on Skia. Lays out as Compose does (constraints, ordered modifiers, weights), so a screen ports line by line with its numbers unchanged. Same springs, easings, text engine. |
| `core` | Everything without a window: models, YouTube Music, streams, lyrics, queue, settings, downloads, accounts. |
| `app` | The window, the screens, audio output, Windows integration. |

- A frame rebuilds the visible tree, lays it out, paints it. Nothing runs when nothing moves.
- Slow work runs on threads and comes back to the window's thread as a closure over the app's state.
- Windows draws with Direct3D 12, falling back to its software device. Linux (for development) with OpenGL or on the CPU.
- Pictures of both apps, on the same made-up account, are compared to check the design.

## Order of work

- [x] 1 kit: layout, text, input, animation, lists, images, blur, window
- [x] 2 core: models, HTTP, YouTube Music pages, search, artwork colours
- [x] 3 window frame, bars, page transitions, Home, Explore, Radio, Library, Search, detail pages
- [x] 4 streams and audio: decode, output, queue, volume, equaliser, crossfade
- [x] 5 full player: artwork backdrop, controls, queue, lyrics
- [x] 6 menus, dialogs, settings, downloads, local music, Replay
- [x] 7 sign-in, Spotify import, scrobbling, Discord, Listen Together, media keys, tray
- [x] 8 Automix (the desktop app never had karaoke)
- [ ] 9 measurements on Windows (done: the old app's settings and sign-ins carried over, installer)
