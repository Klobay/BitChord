import java.util.concurrent.TimeUnit
import java.util.zip.ZipFile
import org.jetbrains.compose.desktop.application.dsl.TargetFormat
import org.jetbrains.kotlin.gradle.dsl.JvmTarget

/** What the packages, the launcher and the settings footer all say. */
val appVersion: String = providers.gradleProperty("bitchord.version").orNull
    ?.removePrefix("v")
    ?.takeIf { it.isNotBlank() }
    ?: rootProject.extra["bitchordVersionName"] as String

/** Which platform this build is *for*, which is the host unless told otherwise. */
val hostIsWindows = System.getProperty("os.name").contains("Windows", ignoreCase = true)
val hostIsLinux = System.getProperty("os.name").contains("Linux", ignoreCase = true)
val hostIsMac = System.getProperty("os.name").contains("Mac", ignoreCase = true)
val targetOs: String = (providers.gradleProperty("bitchord.target").orNull ?: when {
    hostIsWindows -> "windows"
    hostIsLinux -> "linux"
    hostIsMac -> "macos"
    else -> error("BitChord desktop supports Linux, Windows, and macOS only")
}).lowercase()

val hostArch = System.getProperty("os.arch").lowercase()
val isArm64 = hostArch == "aarch64" || hostArch == "arm64"

// Windows installer metadata requires MAJOR.MINOR.BUILD even though the app's public version is
// intentionally displayed without a patch number (1.7 rather than 1.7.0).
// The build number is the phone's version code, so it moves with every release; it also keeps
// "-beta1" out of the numeric installer version.
val desktopVersionCode = rootProject.extra["bitchordVersionCode"] as Int
val nativePackageVersion = appVersion.substringBefore('-').split('.').take(2).joinToString(".") + ".$desktopVersionCode"

// FFmpeg decodes audio; see DesktopAudioDecoder.
val javacppVersion = "1.5.12"
val ffmpegVersion = "7.1.1-$javacppVersion"
val nativeClassifier = when (targetOs) {
    "windows" -> "windows-x86_64"
    "linux" -> "linux-x86_64"
    "macos" -> if (isArm64) "macosx-arm64" else "macosx-x86_64"
    else -> error("BitChord desktop supports Linux, Windows, and macOS only")
}
private fun localProperty(name: String): String = rootProject.file("local.properties")
    .takeIf { it.isFile }
    ?.readLines()
    ?.firstOrNull { it.startsWith("$name=") }
    ?.substringAfter('=')
    ?.trim()
    ?.takeIf { it.isNotBlank() }
    ?: System.getenv(name).orEmpty().trim()

val desktopModuleIndexUrl = localProperty("MODULE_INDEX_URL")

// Last.fm signs every request with these, so signing in from inside the app
// needs them at hand. Supplied locally and never committed, as on Android.
val listenTogetherServer = localProperty("LISTEN_TOGETHER_SERVER")
    // The phone's default (app/build.gradle.kts), so both land on the same party server.
    .ifBlank { "https://bitchord-listen-together.onrender.com" }
val lastfmApiKey = localProperty("LASTFM_API_KEY")
val lastfmSecret = localProperty("LASTFM_SECRET")

plugins {
    id("org.jetbrains.kotlin.jvm")
    id("org.jetbrains.kotlin.plugin.serialization")
    id("org.jetbrains.compose")
    id("org.jetbrains.kotlin.plugin.compose")
}

dependencies {
    // Already on the classpath through the NewPipe extractor.
    implementation("org.jsoup:jsoup:1.22.2")
    implementation("com.google.zxing:core:3.5.3")

    implementation(project(":shared"))
    // The phone's own player and pages, line for line.
    implementation(project(":sharedUi"))
    // SF Symbols, as the phone's menus and settings draw them. Without its own dependencies, for
    // the reason app/build.gradle.kts gives: the vectors need nothing this Compose lacks.
    implementation("com.github.cosmictaserdev-creator.Jetpack_SF_Symbols:sfsymbols-jvm:1.1.1") {
        isTransitive = false
    }
    // Part of Android itself, so the phone's artwork lookups parse with it.
    implementation("org.json:json:20240303")
    // BotGuard, for the PoTokens YouTube's web clients need: the phone runs it in an Android
    // WebView, the desktop in JavaFX's (WebKit). Per-platform jars carry the natives.
    val javafxClassifier = when (targetOs) {
        "windows" -> "win"
        "macos" -> if (isArm64) "mac-aarch64" else "mac"
        else -> "linux"
    }
    listOf("base", "graphics", "controls", "media", "web").forEach { module ->
        implementation("org.openjfx:javafx-$module:21.0.10:$javafxClassifier")
    }

    // The shared player loads artwork through Coil, as the phone does.
    implementation("io.coil-kt.coil3:coil-network-okhttp:3.0.4")

    // Automix runs the same two models the Android build does.
    implementation("com.microsoft.onnxruntime:onnxruntime:1.29.0")

    // Decoding, resampling and demuxing for the audio engine.
    implementation("org.bytedeco:javacpp:$javacppVersion")
    implementation("org.bytedeco:javacpp:$javacppVersion:$nativeClassifier")
    implementation("org.bytedeco:ffmpeg:$ffmpegVersion")
    implementation("org.bytedeco:ffmpeg:$ffmpegVersion:$nativeClassifier")

    // The same backdrop blur the Android build uses for its floating bars.
    // On Windows, 1.7.2 keeps this Compose Desktop 1.10.3 app on the matching UI/text/animation
    // runtime. Preserve Linux's existing dependency graph exactly as it was.
    val desktopHazeVersion = if (targetOs == "windows") "1.7.2" else "1.7.3"
    implementation("dev.chrisbanes.haze:haze:$desktopHazeVersion")
    implementation("dev.chrisbanes.haze:haze-materials:$desktopHazeVersion")

    implementation(compose.runtime)
    implementation(compose.foundation)
    implementation(compose.material3)
    implementation(compose.components.resources)
    implementation(compose.materialIconsExtended)
    // The Skiko runtime rides in on this, and Skiko is per-platform.
    implementation(
        when (targetOs) {
            "windows" -> compose.desktop.windows_x64
            "macos" -> if (isArm64) compose.desktop.macos_arm64 else compose.desktop.macos_x64
            else -> compose.desktop.linux_x64
        }
    )

    implementation("io.ktor:ktor-client-core:3.0.3")
    implementation("io.ktor:ktor-client-cio:3.0.3")
    implementation("io.ktor:ktor-client-content-negotiation:3.0.3")
    // Listen Together speaks over a WebSocket; the Discord gateway already uses the same engine.
    implementation("io.ktor:ktor-client-websockets:3.0.3")
    implementation("io.ktor:ktor-serialization-kotlinx-json:3.0.3")
    implementation("org.jetbrains.kotlinx:kotlinx-serialization-json:1.7.3")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-swing:1.9.0")
    implementation("org.slf4j:slf4j-nop:2.0.16")

    // Browsers keep their cookies in SQLite, and importing a session from one is how this app signs
    // in — see DesktopBrowserCookies.
    implementation("org.xerial:sqlite-jdbc:3.47.1.0")
    // Chromium protects its Windows master key with DPAPI. JNA's platform helpers let the app
    // unwrap that key in the same Windows user session without invoking a shell or exposing it.
    implementation("net.java.dev.jna:jna-platform:5.19.1")

    // Linux desktop media controls use the standard session-bus MPRIS interfaces.
    implementation("com.github.hypfvieh:dbus-java-core:5.2.0")
    implementation("com.github.hypfvieh:dbus-java-transport-junixsocket:5.2.0")

    // Same URL deobfuscation helper used by Android's StreamResolver.
    implementation("com.github.TeamNewPipe:NewPipeExtractor:v0.26.3")

    // JVM equivalent of Android's QuickJS module host.
    implementation("org.graalvm.polyglot:polyglot:24.1.2")
    implementation("org.graalvm.polyglot:js:24.1.2")
    implementation("org.graalvm.js:js-language:24.1.2")

    testImplementation(kotlin("test"))
}

tasks.withType<Test> {
    systemProperty("java.awt.headless", "true")
}

kotlin {
    compilerOptions {
        jvmTarget.set(JvmTarget.JVM_21)
    }
}

java {
    toolchain {
        languageVersion.set(JavaLanguageVersion.of(21))
    }
}

/** Builds the Automix analyser from the same C++ the Android app compiles. */
// Per target, because both write the library under the same name and a Windows cross-build
// otherwise left a `.dll` where the next Linux run looked for its `.so`.
val analysisNativeDir = layout.buildDirectory.dir("native/$targetOs")

/** The tiny Windows frame bridge is independent of the optional analyser and SMTC libraries. */
val windowNativeDir = layout.buildDirectory.dir("native-window/$targetOs")

/**
 * Whether this build is producing the analyser for a platform that is not the one running the
 * build.
 */
val crossBuildingForWindows = targetOs == "windows" && !hostIsWindows

/**
 * An executable's absolute path, from the PATH this build was invoked with.
 *
 * Resolved here rather than left to the child process. Gradle runs external
 * commands from the daemon, whose own PATH is whatever it was started with, so
 * a daemon reused from a shell that had no cmake cannot find the one the
 * current shell does — it fails with a bare "No such file or directory" while
 * `cmake --version` works fine in the terminal beside it.
 */
/**
 * Whether a tool on the PATH can actually be started.
 *
 * A PATH entry can be a wrapper script whose own interpreter is gone; it is a file, it is
 * executable, and it fails only at exec time — which surfaces as a build failure rather than as the
 * missing-tool path this build already handles.
 */
fun runs(tool: File): Boolean = runCatching {
    val process = ProcessBuilder(tool.absolutePath, "--version")
        .redirectOutput(ProcessBuilder.Redirect.DISCARD)
        .redirectError(ProcessBuilder.Redirect.DISCARD)
        .start()
    if (!process.waitFor(10, TimeUnit.SECONDS)) {
        process.destroyForcibly()
        false
    } else {
        process.exitValue() == 0
    }
}.getOrDefault(false)

fun findOnPath(tool: String): File? {
    // Windows keeps the extension on the file and off the command line, so a bare name matches
    // nothing on disk: PATHEXT is the list a shell would have tried.
    val names = if (!hostIsWindows) {
        listOf(tool)
    } else {
        val extensions = System.getenv("PATHEXT").orEmpty()
            .ifBlank { ".COM;.EXE;.BAT;.CMD" }
            .split(';')
            .filter(String::isNotBlank)
        listOf(tool) + extensions.map { tool + it.lowercase() }
    }
    return System.getenv("PATH").orEmpty()
        .split(File.pathSeparator)
        .filter(String::isNotBlank)
        .flatMap { directory -> names.map { File(directory, it) } }
        // A PATHEXT match is executable by definition, and Windows' own canExecute is unreliable.
        .firstOrNull { it.isFile && (hostIsWindows || it.canExecute()) && runs(it) }
}

fun cmakeBinary(): String = findOnPath("cmake")?.absolutePath ?: "cmake"

val buildAnalysisNative by tasks.registering {
    val cmakeSource = project.file("native")
    val outputDir = analysisNativeDir.get().asFile
    val crossing = crossBuildingForWindows
    val toolchain = project.file("native/mingw-w64.cmake")
    inputs.dir(rootProject.file("native/analyzer"))
    inputs.dir(rootProject.file("app/src/main/cpp/jni"))
    inputs.dir(project.file("native"))
    inputs.property("target", targetOs)
    outputs.dir(outputDir)
    onlyIf {
        val cmake = findOnPath("cmake")
        if (cmake == null) {
            logger.lifecycle(
                "no usable cmake — building without the Automix analyser. If cmake is installed, " +
                    "a Gradle daemon started before it was on PATH may be in use: ./gradlew --stop",
            )
        }
        val compilerName = if (crossing) "x86_64-w64-mingw32-g++" else "g++"
        val compiler = targetOs != "windows" || findOnPath(compilerName) != null
        val ninja = targetOs != "windows" || findOnPath("ninja") != null
        if (cmake != null && (!compiler || !ninja)) {
            logger.lifecycle(
                "$compilerName or Ninja not found — the Windows build will have no Automix analyser. " +
                    "Install a MinGW C++ compiler and Ninja, then rebuild.",
            )
        }
        cmake != null && compiler && ninja
    }
    doLast {
        val javaHome = System.getProperty("java.home")
        val compiler = if (targetOs == "windows") {
            findOnPath(if (crossing) "x86_64-w64-mingw32-g++" else "g++")
                ?: error("the Windows C++ compiler disappeared while building the analyser")
        } else {
            null
        }
        val ninja = if (targetOs == "windows") {
            findOnPath("ninja") ?: error("Ninja disappeared while building the analyser")
        } else {
            null
        }
        providers.exec {
            commandLine(
                buildList {
                    addAll(listOf(cmakeBinary(), "-S", cmakeSource.absolutePath, "-B", outputDir.absolutePath))
                    if (targetOs == "windows") {
                        // The host may not have Visual Studio/nmake. Select the MinGW toolchain we
                        // checked above and discard any generator cached by an earlier configure.
                        addAll(
                            listOf(
                                "--fresh",
                                "-G", "Ninja",
                                "-DCMAKE_MAKE_PROGRAM=${ninja!!.absolutePath}",
                                "-DCMAKE_CXX_COMPILER=${compiler!!.absolutePath}",
                            ),
                        )
                    }
                    add("-DCMAKE_BUILD_TYPE=Release")
                    if (crossing) add("-DCMAKE_TOOLCHAIN_FILE=${toolchain.absolutePath}")
                },
            )
            environment("JAVA_HOME", javaHome)
        }.result.get().assertNormalExitValue()
        providers.exec {
            commandLine(cmakeBinary(), "--build", outputDir.absolutePath, "--config", "Release", "-j", "4")
            environment("JAVA_HOME", javaHome)
        }.result.get().assertNormalExitValue()
    }
}

/**
 * Builds the Win32/DWM frame bridge even when the much larger analyser build is skipped during a
 * desktop UI run. It is intentionally absent from Linux builds, whose window manager remains the
 * sole owner of decoration and behaviour.
 */
val buildWindowNative by tasks.registering {
    val cmakeSource = project.file("native/window")
    val outputDir = windowNativeDir.get().asFile
    val crossing = crossBuildingForWindows
    val toolchain = project.file("native/mingw-w64.cmake")
    inputs.dir(cmakeSource)
    inputs.property("target", targetOs)
    outputs.dir(outputDir)
    onlyIf {
        if (targetOs != "windows") return@onlyIf false
        val cmake = findOnPath("cmake")
        val compiler = findOnPath(if (crossing) "x86_64-w64-mingw32-g++" else "g++")
        val ninja = findOnPath("ninja")
        if (cmake == null || compiler == null || ninja == null) {
            logger.lifecycle(
                "cmake, Ninja, or a MinGW C++ compiler is unavailable — the Windows build will " +
                    "fall back to Compose's frameless window behaviour.",
            )
        }
        cmake != null && compiler != null && ninja != null
    }
    doLast {
        val javaHome = System.getProperty("java.home")
        val compiler = findOnPath(if (crossing) "x86_64-w64-mingw32-g++" else "g++")
            ?: error("MinGW C++ compiler disappeared while building the Windows frame")
        val ninja = findOnPath("ninja")
            ?: error("Ninja disappeared while building the Windows frame")
        providers.exec {
            commandLine(
                buildList {
                    addAll(
                        listOf(
                            cmakeBinary(),
                            "-S", cmakeSource.absolutePath,
                            "-B", outputDir.absolutePath,
                            "-G", "Ninja",
                            "-DCMAKE_MAKE_PROGRAM=${ninja.absolutePath}",
                            "-DCMAKE_CXX_COMPILER=${compiler.absolutePath}",
                            "-DCMAKE_BUILD_TYPE=Release",
                        ),
                    )
                    if (crossing) add("-DCMAKE_TOOLCHAIN_FILE=${toolchain.absolutePath}")
                },
            )
            environment("JAVA_HOME", javaHome)
        }.result.get().assertNormalExitValue()
        providers.exec {
            commandLine(cmakeBinary(), "--build", outputDir.absolutePath, "-j", "4")
            environment("JAVA_HOME", javaHome)
        }.result.get().assertNormalExitValue()
    }
}

/**
 * The phone app's own shell — its theme, tab bar, mini player, top bar, menus and pages — compiled
 * here from the very files the Android app is built from, so the two cannot drift apart.
 *
 * Only files that draw are listed. What they ask Android for (string resources, `Build`, a
 * `Context`) is answered by the small stand-ins in `phone/`, and what they ask the app for (its
 * settings, its downloads) by objects of the same name there, backed by this app's own stores.
 */
val phoneUiFiles = listOf(
    "data/ArtistPortraits.kt",
    "data/LocalGroups.kt",
    "data/PlaylistSuggestions.kt",
    "data/canvas/AppleArtistArt.kt",
    "data/canvas/ArtistSignatures.kt",
    "data/discord/DiscordAudioQuality.kt",
    "data/scrobbling/PrimaryArtist.kt",
    "data/scrobbling/ResonanceManager.kt",
    "data/stats/ArtistFacts.kt",
    "data/stats/BucketMath.kt",
    "data/stats/ListeningStats.kt",
    "data/stats/PeerListening.kt",
    "download/DownloadSession.kt",
    "ui/components/AccountAlerts.kt",
    "ui/components/AccountProfileSelector.kt",
    "ui/components/ArtistPickerDialog.kt",
    "ui/components/AudioPopupCard.kt",
    "ui/components/BottomFadeScrim.kt",
    "ui/components/BrowseActionsMenu.kt",
    "ui/components/ContinuousCornerShape.kt",
    "ui/components/CoverPlaceholder.kt",
    "ui/components/DownloadManagerSheet.kt",
    "ui/components/FloatingBottomBar.kt",
    "ui/components/FrostedTopBar.kt",
    "ui/components/GlassNavBar.kt",
    "ui/components/HeldContextMenu.kt",
    "ui/components/HomeLayoutDialog.kt",
    "ui/components/IosMenu.kt",
    "ui/components/IosSwitch.kt",
    "ui/components/LiquidGlass.kt",
    "ui/components/MiniPlayer.kt",
    "ui/components/PlaylistFilter.kt",
    "ui/components/PlaylistPickerSheet.kt",
    "ui/components/LyricsSourcesDialog.kt",
    "ui/components/QrCode.kt",
    "ui/components/QueueActionNotice.kt",
    "ui/components/RemoteArtwork.kt",
    "ui/components/ReorderPlaylistPage.kt",
    "ui/components/SongActionsMenu.kt",
    "ui/components/SongInfoDialog.kt",
    "ui/components/SpotifyImportAlert.kt",
    "ui/components/TopFadeBlur.kt",
    "ui/components/TranslationLanguageDialog.kt",
    "ui/components/backdrop/**",
    "ui/components/floatingtabbar/**",
    "ui/icons/**",
    "ui/navigation/AppNavigator.kt",
    "ui/player/PlayerSheetMotion.kt",
    "ui/replay/ReplayModel.kt",
    "ui/replay/ReplayScreen.kt",
    "ui/replay/ReplayStories.kt",
    "ui/screens/AccountAndScrobblingScreen.kt",
    "ui/screens/DetailScreen.kt",
    "ui/screens/DiscordScreen.kt",
    "ui/screens/EqualizerScreen.kt",
    "ui/screens/HistoryScreen.kt",
    "ui/screens/LibraryPhoneParts.kt",
    "ui/screens/ListenTogetherScreen.kt",
    "ui/screens/ListenTogetherSheets.kt",
    "ui/screens/LocalFolder.kt",
    "ui/screens/PartyServerEditor.kt",
    "ui/screens/SignatureApiEditor.kt",
    "ui/screens/SpotifyLibraryScreen.kt",
    "ui/theme/Theme.kt",
    "ui/utils/IosOverscroll.kt",
)

/** Drawn with Android's own graphics classes; `phone/backdrop` has the Skia versions. */
val phoneUiReplaced = listOf(
    "ui/components/backdrop/RuntimeShader.kt",
    "ui/components/backdrop/internal/Paint.kt",
    "ui/components/backdrop/internal/RenderEffect.kt",
)

val syncPhoneUi by tasks.registering(Sync::class) {
    description = "Copies the phone's shared-by-source UI files in for the desktop to compile."
    from(rootProject.file("app/src/main/java")) {
        include(phoneUiFiles.map { "com/music/bitchord/$it" })
        exclude(phoneUiReplaced.map { "com/music/bitchord/$it" })
    }
    // The stand-ins live under this app's own package: a class called `android.os.Build` on the
    // runtime classpath would tell every library that probes for one that this is a phone.
    // The rewriting below is this script's, and a change of it is a change of what is generated.
    inputs.file(buildFile)
    filteringCharset = "UTF-8"
    filter { line: String ->
        if (line.contains("const val USER_AGENT")) {
            // The version is known when this app starts rather than when it is compiled.
            line.replace("const val", "val")
        } else if (line.startsWith("import android.")) {
            line.replace("import android.", "import com.music.bitchord.phone.android.")
        } else {
            // Android's own "OK", and a dialog property only Android has.
            line.replace("android.R.string.ok", "R.string.done")
                .replace(", decorFitsSystemWindows = false", "")
                // One card on its own is what a shared Replay is drawn from here.
                .replace("private fun StoryPage(", "internal fun StoryPage(")
                // Every alert closes on Escape, without the phone's having to say so.
                .replace(
                    "    val shape = RoundedCornerShape(ALERT_CORNER)",
                    "    val shape = RoundedCornerShape(ALERT_CORNER)\n" +
                        "    androidx.activity.compose.AlertBackHandler(onDismiss)",
                )
        }
    }
    into(layout.buildDirectory.dir("generated/phoneUi/kotlin"))
}

/** The phone's `R`, as far as its UI reads it: names by number, looked up again by `phone/Resources.kt`. */
val generatePhoneResources by tasks.registering {
    val values = rootProject.file("app/src/main/res/values")
    val drawables = rootProject.file("app/src/main/res/drawable")
    val fonts = rootProject.file("app/src/main/res/font")
    val output = layout.buildDirectory.dir("generated/phoneR/kotlin")
    inputs.dir(values)
    inputs.dir(drawables)
    inputs.dir(fonts)
    outputs.dir(output)
    doLast {
        val xml = values.listFiles().orEmpty().filter { it.extension == "xml" }.sorted()
            .joinToString("\n") { it.readText() }
        fun named(tag: String) = Regex("<$tag\\s[^>]*?name=\"([a-zA-Z0-9_.]+)\"").findAll(xml)
            .map { it.groupValues[1].replace('.', '_') }.distinct().sorted().toList()
        fun files(directory: File) = directory.listFiles().orEmpty().map { it.nameWithoutExtension }.sorted()
        val types = linkedMapOf(
            "string" to named("string"),
            "plurals" to named("plurals"),
            "drawable" to files(drawables),
            "font" to files(fonts),
        )
        val target = output.get().file("com/music/bitchord/R.kt").asFile
        target.parentFile.mkdirs()
        target.writeText(
            buildString {
                appendLine("package com.music.bitchord")
                appendLine()
                appendLine("@Suppress(\"ClassName\", \"ConstPropertyName\", \"unused\")")
                appendLine("object R {")
                types.entries.forEachIndexed { type, (name, entries) ->
                    appendLine("    object $name {")
                    entries.forEachIndexed { index, entry ->
                        appendLine("        const val $entry = ${(type + 1) * 0x10000 + index}")
                    }
                    appendLine("    }")
                }
                appendLine("}")
            },
        )
        // Split by type, since one method cannot hold every name as a constant.
        val names = output.get().file("com/music/bitchord/phone/ResourceNames.kt").asFile
        names.parentFile.mkdirs()
        names.writeText(
            buildString {
                appendLine("package com.music.bitchord.phone")
                appendLine()
                appendLine("internal object ResourceNames {")
                types.forEach { (name, entries) ->
                    appendLine("    val $name: List<String> by lazy {")
                    entries.joinToString(" ").chunked(30_000).forEachIndexed { index, chunk ->
                        append(if (index == 0) "        (" else " +\n            ")
                        append("\"$chunk\"")
                    }
                    if (entries.isEmpty()) append("        (\"\"")
                    appendLine(").split(' ')")
                    appendLine("    }")
                }
                appendLine("}")
            },
        )
    }
}

kotlin.sourceSets.named("main") {
    kotlin.srcDir(syncPhoneUi)
    kotlin.srcDir(generatePhoneResources)
    // skia-bridge: the phone's glass talks to Skia, by names that differ between the Compose
    // versions sharedUi picks for each system.
    kotlin.srcDir("src/compose-${if (targetOs == "windows") "1.10" else "1.12"}/kotlin")
}

tasks.named<ProcessResources>("processResources") {
    dependsOn(buildAnalysisNative, buildWindowNative)
    from(analysisNativeDir) {
        include("*.so", "*.dll", "*.dylib")
        into("native")
    }
    from(windowNativeDir) {
        include("*.dll")
        into("native")
    }
    // The Automix models, taken from the Android module rather than copied into this one.
    from(rootProject.file("app/src/main/assets")) {
        include("*.onnx")
        into("models")
    }
    // The phone's catalogues, fonts and glyphs, read back by name in `phone/Resources.kt`.
    from(rootProject.file("app/src/main/res")) {
        include("values*/strings.xml", "font/*", "drawable/ic_*.xml")
        into("phone")
    }
}

// Kotlin 2.4 no longer contributes this JVM target's compiler output to Gradle's plain `jar`
// task in this project. Compose's dev runner and the portable launcher both use that jar, so add
// the output explicitly instead of producing a resources-only application archive.
tasks.named<Jar>("jar") {
    val kotlinClasses = tasks.named<org.jetbrains.kotlin.gradle.tasks.KotlinCompile>("compileKotlin")
    dependsOn(kotlinClasses)
    from(kotlinClasses.flatMap { it.destinationDirectory })
}

/** A Windows build that can be assembled here, since an installer cannot be. */
val windowsPortableDir = layout.buildDirectory.dir("windows-portable")

val windowsPortableAssemble by tasks.registering {
    group = "distribution"
    description = "Lays out a Windows-runnable folder: application jars, Windows natives, launcher."
    dependsOn(tasks.named("jar"))
    val stage = windowsPortableDir.map { it.dir("BitChord") }
    val appJar = tasks.named<Jar>("jar").flatMap { it.archiveFile }
    val runtime = configurations.named("runtimeClasspath")
    val version = appVersion
    val moduleIndex = desktopModuleIndexUrl
    val lastfmKey = lastfmApiKey
    val lastfmSharedSecret = lastfmSecret
    val mainClass = composeMainClass
    // Declared, not implied.
    inputs.file(appJar)
    inputs.files(runtime)
    inputs.property("version", version)
    inputs.property("moduleIndex", moduleIndex)
    inputs.property("lastfm", lastfmKey.isNotBlank())
    inputs.property("mainClass", mainClass)
    outputs.dir(stage)
    doLast {
        val target = stage.get().asFile
        val lib = File(target, "lib")
        lib.deleteRecursively()
        lib.mkdirs()

        // Named by coordinate rather than by file name.
        runtime.get().incoming.artifacts.artifacts.forEach { artifact ->
            val id = artifact.id.componentIdentifier
            val group = (id as? org.gradle.api.artifacts.component.ModuleComponentIdentifier)?.group
            val name = if (group.isNullOrBlank()) artifact.file.name else "$group.${artifact.file.name}"
            artifact.file.copyTo(File(lib, name), overwrite = true)
        }
        appJar.get().asFile.copyTo(File(lib, "bitchord-app.jar"), overwrite = true)

        // `lib\*` rather than a spelled-out classpath: the wildcard is what keeps this working when
        // a dependency is added, and the JVM is what expands it.
        File(target, "BitChord.bat").writeText(
            buildString {
                appendLine("@echo off")
                appendLine("setlocal")
                appendLine("rem BitChord, portable. Needs a Java 21+ runtime on PATH or in JAVA_HOME.")
                appendLine("set \"HERE=%~dp0\"")
                appendLine("set \"RUNNER=java\"")
                appendLine("if defined JAVA_HOME set \"RUNNER=%JAVA_HOME%\\bin\\java\"")
                append("\"%RUNNER%\" -Dbitchord.version=$version")
                if (moduleIndex.isNotBlank()) append(" -Dbitchord.module.index=$moduleIndex")
                if (lastfmKey.isNotBlank() && lastfmSharedSecret.isNotBlank()) {
                    append(" -Dbitchord.lastfm.key=$lastfmKey -Dbitchord.lastfm.secret=$lastfmSharedSecret")
                }
                appendLine(" -cp \"%HERE%lib\\*\" $mainClass %*")
                appendLine("endlocal")
            },
        )

        // What "it builds" is not the same as "it runs", and the difference is exactly what shipped
        // a broken archive.
        val jars = lib.listFiles { file: File -> file.name.endsWith(".jar") }.orEmpty()
        fun holds(entry: String) = jars.any { jar ->
            ZipFile(jar).use { zip -> zip.getEntry(entry) != null }
        }
        val problems = buildList {
            if (!holds("com/music/bitchord/desktop/MainKt.class")) {
                add("the BitChord desktop entry point is missing")
            }
            if (!holds("androidx/compose/runtime/Composer.class")) {
                add("the Compose runtime is missing")
            }
            if (jars.none { it.name.contains("skiko-awt-runtime-windows") }) {
                add("the Windows Skiko renderer is missing")
            }
            if (jars.any { it.name.contains("skiko-awt-runtime-linux") }) {
                add("a Linux Skiko renderer is in a Windows archive")
            }
            if (!holds("org/bytedeco/ffmpeg/windows-x86_64/avformat.dll") &&
                jars.none { it.name.contains("ffmpeg") && it.name.contains("windows-x86_64") }
            ) {
                add("the Windows FFmpeg natives are missing")
            }
        }
        check(problems.isEmpty()) { "windowsPortable: " + problems.joinToString("; ") }

        val analyser = File(analysisNativeDir.get().asFile, "bitchord_analysis.dll").isFile
        logger.lifecycle(
            if (analyser) {
                "windowsPortable: verified — Compose runtime, Windows renderer, Windows FFmpeg, Automix analyser."
            } else {
                "windowsPortable: verified, but no bitchord_analysis.dll — Automix will not run in this archive. " +
                    "Rebuild with: nix-shell -p cmake pkgsCross.mingwW64.buildPackages.gcc"
            },
        )
    }
}

val windowsPortable by tasks.registering(Zip::class) {
    group = "distribution"
    description = "Zips the portable Windows folder for copying to a Windows machine."
    dependsOn(windowsPortableAssemble)
    from(windowsPortableDir)
    archiveFileName.set("BitChord-$appVersion-windows-portable.zip")
    destinationDirectory.set(layout.buildDirectory.dir("distributions"))
    doLast { logger.lifecycle("windowsPortable: ${archiveFile.get().asFile.absolutePath}") }
}

val composeMainClass = "com.music.bitchord.desktop.MainKt"

compose.desktop {
    application {
        javaHome = javaToolchains.launcherFor(java.toolchain).map {
            it.metadata.installationPath.asFile.absolutePath
        }.get()
        mainClass = composeMainClass
        // About 30 MB of it is ever in use; the ratios make G1 give the rest back rather than grow
        // into the ceiling, which is there for analysing a long track. Two threads collect a heap
        // that small as fast as one per core would, without each core's worth of bookkeeping.
        jvmArgs("-Xms32m", "-Xmx384m", "-XX:MinHeapFreeRatio=10", "-XX:MaxHeapFreeRatio=30")
        jvmArgs("-XX:+UseG1GC", "-XX:G1PeriodicGCInterval=15000", "-XX:G1PeriodicGCSystemLoadThreshold=0")
        jvmArgs("-XX:ParallelGCThreads=2", "-XX:ConcGCThreads=1")
        // What Skia may keep on the graphics card, which on most laptops is the same memory. It takes
        // 256 MB when not told; a page and its blurs need a fraction of this even on a large screen.
        jvmArgs("-Dskiko.gpu.resourceCacheLimit=128M")
        // The app's classes as Java had them ready last time, which halves the time to open. The
        // Windows build opens the app once so that it ships with the file; without one that fits its
        // jars, Java writes it when the app quits. Only a packaged app has a folder for it, and the
        // installer knows it by this name (engine.rs).
        if (gradle.startParameter.taskNames.none { it.substringAfterLast(':').startsWith("run") }) {
            jvmArgs("-XX:+AutoCreateSharedArchive", "-XX:SharedArchiveFile=\$APPDIR/bitchord.jsa")
        }
        jvmArgs("-Dbitchord.version=$appVersion")
        if (desktopModuleIndexUrl.isNotBlank()) {
            jvmArgs("-Dbitchord.module.index=$desktopModuleIndexUrl")
        }
        if (lastfmApiKey.isNotBlank() && lastfmSecret.isNotBlank()) {
            jvmArgs("-Dbitchord.lastfm.key=$lastfmApiKey", "-Dbitchord.lastfm.secret=$lastfmSecret")
        }
        if (listenTogetherServer.isNotBlank()) {
            jvmArgs("-Dbitchord.listentogether.server=$listenTogetherServer")
        }

        buildTypes.release.proguard {
            isEnabled.set(false)
            obfuscate.set(false)
            optimize.set(false)
            configurationFiles.from(project.file("packaging/proguard-rules.pro"))
        }

        nativeDistributions {
            targetFormats(
                TargetFormat.Dmg,
                TargetFormat.Pkg,
                TargetFormat.Exe,
                TargetFormat.Msi,
                TargetFormat.Deb,
                TargetFormat.Rpm,
            )
            packageName = "BitChord"
            packageVersion = nativePackageVersion
            description = if (targetOs == "windows") "BitChord" else "Aesthetic YouTube Music client"
            vendor = "BitChord contributors"
            copyright = "Copyright © 2026 BitChord contributors"

            modules(
                "java.base",
                "java.desktop",
                "java.instrument",
                "java.logging",
                "java.management",
                "java.naming",
                "java.net.http",
                "java.prefs",
                "java.scripting",
                "java.sql",
                "java.xml",
                "jdk.crypto.ec",
                "jdk.dynalink",
                // JavaFX WebEngine returns JavaScript objects through netscape.javascript.JSObject.
                // Without this module the slim production runtime crashes in twkExecuteScript,
                // while development runs work because the full JDK already contains it.
                "jdk.jsobject",
                "jdk.localedata",
                "jdk.security.auth",
                "jdk.unsupported",
                "jdk.zipfs",
            )

            macOS {
                iconFile.set(project.file("packaging/icons/AppIcon.icns"))
                bundleID = "com.music.bitchord"
                appCategory = "public.app-category.music"
                dockName = "BitChord"
                infoPlist {
                    extraKeysRawXml = """
                        <key>NSRequiresAquaSystemAppearance</key>
                        <false/>
                    """.trimIndent()
                }
            }

            linux {
                iconFile.set(project.file("packaging/icons/AppIcon.png"))
                menuGroup = "Audio"
                appCategory = "AudioVideo;Audio;Player"
                debMaintainer = "85984486+AbhiTheModder@users.noreply.github.com"
                rpmLicenseType = "GPL-3.0"
            }

            windows {
                iconFile.set(project.file("packaging/icons/AppIcon.ico"))
                upgradeUuid = "8f3c1d24-6a2b-4f5e-9c17-2b8d54e0a913"
                menuGroup = "BitChord"
                shortcut = true
                dirChooser = false
                perUserInstall = true
            }
        }
    }

}

/**
 * Java's archive of its own classes, which jlink leaves out of the runtime it makes and which the
 * app's archive (see `jvmArgs` above) can only be built on top of. The runtime has no `java` to write it
 * with, so it borrows this JDK's for the purpose.
 */
tasks.matching { it.name == "createRuntimeImage" }.configureEach {
    doLast {
        val image = outputs.files.files.map { it.walkTopDown().firstOrNull { file -> file.name == "modules" } }
            .firstNotNullOf { it }.parentFile.parentFile
        val name = if (System.getProperty("os.name").startsWith("Windows")) "java.exe" else "java"
        val borrowed = image.resolve("bin/$name")
        check(!borrowed.exists()) { "the runtime has a java of its own now; use that" }
        borrowed.parentFile.mkdirs()
        File(System.getProperty("java.home"), "bin/$name").copyTo(borrowed).setExecutable(true)
        try {
            val dump = ProcessBuilder(borrowed.path, "-Xshare:dump").redirectErrorStream(true).start()
            val said = dump.inputStream.bufferedReader().readText()
            check(dump.waitFor() == 0 && image.walkTopDown().any { it.name == "classes.jsa" }) { "no class archive:\n$said" }
        } finally {
            borrowed.delete()
        }
    }
}
