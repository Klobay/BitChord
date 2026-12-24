# Desktop releases and the update check

How a Windows build gets its version, how a release is made, and how the app finds out a newer one
exists.

## 1. Making a release

1. Raise `bitchordVersionName` and `bitchordVersionCode` in the root `build.gradle.kts`, and push.
2. Push a tag named `v` plus that version, such as `v1.11.1`.
3. `.github/workflows/windows.yml` runs the tests, builds the three files and puts them on a
   **draft** release.
4. Try the installer, then publish the draft from the releases page.

Nobody is told about the release until it is published. GitHub's "latest release" leaves out drafts
and pre-releases, and that is what the app reads.

## 2. The version

- The version is a plain string such as `1.12` or `1.12-beta1`, with no leading `v`.
- `desktopApp/build.gradle.kts` reads it from `-Pbitchord.version=...` and falls back to the phone
  app's. CI passes the tag without its `v`.
- The app reads the same value at runtime from the `bitchord.version` system property, which
  `jvmArgs("-Dbitchord.version=$appVersion")` bakes into every package. Without that line the update
  check has nothing to compare.

The MSI accepts only numbers, so `nativePackageVersion` makes a separate one:
`major.minor.bitchordVersionCode`, for example `1.11.47`.

- Raise `bitchordVersionCode` for **every** build you publish, betas included. Windows upgrades in
  place only when this number goes up.
- Never change the Windows `upgradeUuid`, or a new version installs beside the old one. The
  installer has it too, as `MSI_FAMILY` in `desktopApp/installer/src/system.rs`: that is how it
  finds and removes a copy the MSI put in.

The setup program carries the plain version and replaces whatever is there, older or newer.

## 3. File names

| File | Used for |
|---|---|
| `BitChord-<v>-windows-x64-setup.exe` | What the update check downloads |
| `BitChord-<v>-windows-x64.msi` | Managed installs |
| `BitChord-<v>-windows-x64-portable.zip` | Running without installing |

The update check looks for the ending `-windows-x64-setup.exe`. Renaming that file stops it working.

CI installs, updates and uninstalls the app with the new setup program before a build counts as
good. It is `desktopApp/installer/check.ps1`, and the pictures it takes are on the run's page as
*installer-pictures*.

## 4. How the app finds an update

`DesktopUpdateChecker.kt`, shown as a dialog from `BitChordDesktopApp` in `DesktopApp.kt`:

1. At launch it asks GitHub for the latest release of `Klobay/BitChord`.
2. It compares the tag with the running version, number by number. `1.12-beta1` is older than
   `1.12`.
3. If the release is newer **and has an installer for this platform**, it shows "Update available"
   with Download and Later. Download opens the file in the browser; nothing is installed
   automatically. A release with only an APK is ignored.
4. No internet means no dialog.

## 5. Trying the check

Once a release is published, run an old build against it:

```bash
./gradlew :desktopApp:run -Pbitchord.version=0.1
```

The dialog should appear. It should not appear for the published version itself.

## 6. The native app

`desktopRust/` is the same app rewritten as one native program. Until it can do everything, releases
are still made from `desktopApp/`.

- `.github/workflows/windows-rust.yml` builds it, puts it in the same installer and tries that out.
  The files have the names above and are on the run's page as *BitChord-rust*.
- Its version is the phone app's; `BITCHORD_RELEASE` in the environment overrides it.
- It installs over the Java app, whose files are then removed. The first time it runs it takes over
  that app's settings, sign-ins, playlists, downloads and listening history
  (`desktopRust/app/src/carry.rs`), and leaves the originals where they are.
- It keeps its own things in `%APPDATA%\BitChord`.
