package com.music.bitchord.desktop.shell

import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.layout.Column
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.music.bitchord.R
import com.music.bitchord.data.settings.AppSettings
import com.music.bitchord.desktop.DesktopExternalLinks
import com.music.bitchord.desktop.DesktopLicenses
import com.music.bitchord.desktop.DesktopScrobbleSettings
import com.music.bitchord.desktop.DesktopScrobbling
import com.music.bitchord.desktop.DesktopSourceConfig
import com.music.bitchord.desktop.DesktopStrings
import com.music.bitchord.ui.components.AlertAction
import com.music.bitchord.ui.components.AlertRule
import com.music.bitchord.ui.components.AlertScaffold
import com.music.bitchord.ui.components.EditorField
import com.music.bitchord.ui.components.ListenBrainzTokenAlert
import com.music.bitchord.ui.components.LyricsSourcesDialog
import com.music.bitchord.ui.components.ResonanceLoginDialog
import com.music.bitchord.ui.components.ServerEditorAlert
import com.music.bitchord.ui.components.TextValueAlert
import com.music.bitchord.ui.components.TranslationLanguageDialog
import com.music.bitchord.ui.navigation.AppRoute
import com.music.bitchord.ui.replay.ReplayStoryPage
import com.music.bitchord.ui.screens.AccountAndScrobblingScreen
import com.music.bitchord.ui.screens.DiscordDialog
import com.music.bitchord.ui.screens.DiscordDialogHost
import com.music.bitchord.ui.screens.DiscordScreen
import com.music.bitchord.ui.screens.EqualizerPresetPage
import com.music.bitchord.ui.screens.EqualizerScreen
import com.music.bitchord.ui.screens.ListenTogetherScreen
import com.music.bitchord.ui.screens.PartyServerEditor
import com.music.bitchord.ui.screens.SettingsChoiceKind
import com.music.bitchord.ui.screens.SettingsChoicePage
import com.music.bitchord.ui.screens.SettingsScreen
import com.music.bitchord.ui.screens.SignatureApiEditor
import com.music.bitchord.ui.screens.SourceEditorAlert
import com.music.bitchord.ui.screens.SourcesScreen
import dev.chrisbanes.haze.HazeState
import kotlinx.coroutines.launch

/** What the settings pages ask of the app beyond [AppSettings]: the account, the sources, the engine. */
internal interface PhoneSettingsHost {
    /** What the output stage is doing, in the engine's own words. */
    val outputSummary: String
    val channelName: String?

    /** The accounts kept here, and which one is in force. */
    fun openAccounts()
    fun signOut()

    val sources: List<DesktopSourceConfig>
    suspend fun checkSource(config: DesktopSourceConfig): Result<String>
    fun setSourceEnabled(config: DesktopSourceConfig, enabled: Boolean)
    fun saveSource(config: DesktopSourceConfig)
    fun removeSource(config: DesktopSourceConfig)
    fun reorderSources(order: List<DesktopSourceConfig>)

    fun signInToSpotify()
    fun openSpotifyToken()
    fun chooseMusicFolder()
    fun clearCache()

    /** The signal chain and what was tried to get here, for a bug report. */
    fun copyLog()
}

/** The card up over a settings page. */
internal sealed interface SettingsPrompt {
    data object ListenBrainz : SettingsPrompt
    data object Lastfm : SettingsPrompt
    data object Resonance : SettingsPrompt
    data object SpotifyToken : SettingsPrompt
    data object LyricsSources : SettingsPrompt
    data object TranslationLanguage : SettingsPrompt
    data object PartyServer : SettingsPrompt
    data object SignatureApi : SettingsPrompt
    data object Licenses : SettingsPrompt
    data class Source(val config: DesktopSourceConfig) : SettingsPrompt
    data class Discord(val which: DiscordDialog) : SettingsPrompt
}

@Composable
internal fun PhoneSettingsRoute(
    shell: PhoneShell,
    app: PhoneApp,
    route: AppRoute,
    padding: PaddingValues,
    windowWidth: Dp,
) {
    val navigator = shell.navigator
    val host = app.settings
    when (route) {
        AppRoute.Discord -> DiscordScreen(
            song = app.song,
            positionMs = app.position.positionMs,
            durationMs = app.durationMs,
            onOpenLogin = { shell.settingsPrompt = SettingsPrompt.Discord(DiscordDialog.TOKEN) },
            onOpenDialog = { shell.settingsPrompt = SettingsPrompt.Discord(it) },
            contentPadding = padding,
        )
        AppRoute.AccountScrobbling -> AccountAndScrobblingScreen(
            signedIn = app.signedIn,
            account = app.account,
            channelName = host.channelName,
            onSignIn = app::signIn,
            onSwitchChannel = host::openAccounts,
            onSignOut = host::signOut,
            onOpenListenBrainzLogin = { shell.settingsPrompt = SettingsPrompt.ListenBrainz },
            onOpenLastfmLogin = { shell.settingsPrompt = SettingsPrompt.Lastfm },
            onOpenResonanceLogin = { shell.settingsPrompt = SettingsPrompt.Resonance },
            onOpenDiscord = { navigator.push(AppRoute.Discord) },
            onOpenSpotify = { navigator.push(AppRoute.Spotify) },
            contentPadding = padding,
        )
        AppRoute.Sources -> SourcesScreen(
            configs = host.sources,
            checkSource = host::checkSource,
            onEditSource = { shell.settingsPrompt = SettingsPrompt.Source(it) },
            onSetEnabled = host::setSourceEnabled,
            onReorder = host::reorderSources,
            contentPadding = padding,
        )
        AppRoute.ListenTogether -> ListenTogetherScreen(
            signedIn = app.signedIn,
            onSignIn = app::signIn,
            contentPadding = padding,
            onEditServer = { shell.settingsPrompt = SettingsPrompt.PartyServer },
        )
        AppRoute.Equalizer -> EqualizerScreen(
            contentPadding = padding,
            onOpenPresets = { navigator.push(AppRoute.EqualizerPresets) },
        )
        AppRoute.EqualizerPresets -> EqualizerPresetPage(onChosen = { navigator.pop() }, contentPadding = padding)
        is AppRoute.SettingsChoice -> SettingsChoicePage(
            choice = route.choice,
            onChosen = { navigator.pop() },
            contentPadding = padding,
        )
        else -> SettingsScreen(
            windowWidth = windowWidth,
            section = (route as? AppRoute.SettingsSection)?.category,
            onOpenSection = { navigator.push(AppRoute.SettingsSection(it)) },
            onOpenChoice = { navigator.push(AppRoute.SettingsChoice(it)) },
            signedIn = app.signedIn,
            account = app.account,
            outputSummary = host.outputSummary,
            onAccountScrobbling = { navigator.push(AppRoute.AccountScrobbling) },
            onEqualizer = { navigator.push(AppRoute.Equalizer) },
            onOpenReplay = {
                shell.replayLanding = ReplayStoryPage.INTRO
                navigator.push(AppRoute.Replay)
            },
            onLyricsSources = { shell.settingsPrompt = SettingsPrompt.LyricsSources },
            onCustomizeHome = { shell.homeLayoutOpen = true },
            onTranslationLanguage = { shell.settingsPrompt = SettingsPrompt.TranslationLanguage },
            onSources = { navigator.push(AppRoute.Sources) },
            onListenTogether = { navigator.push(AppRoute.ListenTogether) },
            onSpotifyCanvasAuth = { shell.settingsPrompt = SettingsPrompt.SpotifyToken },
            onAppLanguage = { navigator.push(AppRoute.SettingsChoice(SettingsChoiceKind.LANGUAGE)) },
            onEditSignatureApi = { shell.settingsPrompt = SettingsPrompt.SignatureApi },
            onChooseMusicFolder = host::chooseMusicFolder,
            onClearCache = host::clearCache,
            onLicenses = { shell.settingsPrompt = SettingsPrompt.Licenses },
            contentPadding = padding,
        )
    }
}

/** Whichever card a settings page has raised, over the bars as well as the page. */
@Composable
internal fun PhoneSettingsPrompts(shell: PhoneShell, app: PhoneApp, haze: HazeState) {
    val close = { shell.settingsPrompt = null }
    when (val prompt = shell.settingsPrompt) {
        null -> Unit
        SettingsPrompt.ListenBrainz -> {
            var token by remember { mutableStateOf(AppSettings.listenBrainzToken.value) }
            ListenBrainzTokenAlert(
                hazeState = haze,
                tokenInput = token,
                onTokenInputChange = { token = it },
                onSave = {
                    AppSettings.setListenBrainzToken(token.trim())
                    if (token.isNotBlank()) AppSettings.setListenBrainzEnabled(true)
                    close()
                },
                onDismiss = close,
            )
        }
        SettingsPrompt.Lastfm -> LastfmAlert(haze, close)
        SettingsPrompt.Resonance -> ResonanceLoginDialog(haze, close)
        SettingsPrompt.SpotifyToken -> {
            var token by remember { mutableStateOf(AppSettings.spotifySpdcToken.value) }
            TextValueAlert(
                hazeState = haze,
                title = stringResource(R.string.spotify_canvas_setup),
                message = stringResource(R.string.spotify_canvas_setup_description) + "\n\n" +
                    stringResource(R.string.spotify_canvas_setup_steps),
                placeholder = stringResource(R.string.spdc_token),
                value = token,
                onValueChange = { token = it },
                onSave = {
                    AppSettings.setSpotifySpdcToken(token.trim())
                    close()
                },
                onDismiss = close,
                saveEnabled = token.isNotBlank(),
                onRemove = if (AppSettings.spotifySpdcToken.value.isBlank()) {
                    null
                } else {
                    {
                        AppSettings.setSpotifySpdcToken("")
                        close()
                    }
                },
            )
        }
        SettingsPrompt.LyricsSources -> LyricsSourcesDialog(hazeState = haze, onDismiss = close)
        SettingsPrompt.TranslationLanguage -> TranslationLanguageDialog(hazeState = haze, onDismiss = close)
        SettingsPrompt.PartyServer -> PartyServerEditor(haze, close)
        SettingsPrompt.SignatureApi -> SignatureApiEditor(haze, close)
        SettingsPrompt.Licenses -> LicensesAlert(haze, close)
        is SettingsPrompt.Source -> SourceEditorAlert(
            hazeState = haze,
            config = prompt.config,
            configured = app.settings.sources,
            onSave = {
                app.settings.saveSource(it)
                close()
            },
            onDelete = {
                app.settings.removeSource(prompt.config)
                close()
            },
            onDismiss = close,
        )
        is SettingsPrompt.Discord -> DiscordDialogHost(prompt.which, haze, close)
    }
}

/**
 * Last.fm by name and password, which its desktop sign-in takes directly. A build with no app key
 * of its own asks for the listener's as well.
 */
@Composable
private fun LastfmAlert(haze: HazeState, onDismiss: () -> Unit) {
    val needsKey = !DesktopScrobbling.hasBuiltInLastFmKey
    var key by remember { mutableStateOf(DesktopScrobbleSettings.lastfmApiKey.value) }
    var secret by remember { mutableStateOf(DesktopScrobbleSettings.lastfmApiSecret.value) }
    var username by remember { mutableStateOf(DesktopScrobbleSettings.lastfmUsername.value) }
    var password by remember { mutableStateOf("") }
    var status by remember { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }
    val scope = rememberCoroutineScope()

    fun submit() {
        if (busy) return
        busy = true
        status = null
        if (needsKey) {
            DesktopScrobbleSettings.setLastfmApiKey(key.trim())
            DesktopScrobbleSettings.setLastfmApiSecret(secret.trim())
        }
        scope.launch {
            DesktopScrobbling.signInToLastFm(username.trim(), password)
                .onSuccess { onDismiss() }
                .onFailure { status = it.message ?: text(R.string.login_failed) }
            busy = false
        }
    }

    ServerEditorAlert(
        hazeState = haze,
        title = DesktopStrings["d_sign_in_to_last_fm", "Sign in to Last.fm"],
        description = if (needsKey) {
            "Your password is sent to Last.fm once and never stored. The API key and secret come from last.fm/api."
        } else {
            "Your password is sent to Last.fm once and never stored."
        },
        fields = buildList {
            if (needsKey) {
                add(EditorField(key, { key = it }, "API key"))
                add(EditorField(secret, { secret = it }, "API secret", isPassword = true))
            }
            add(EditorField(username, { username = it }, stringResource(R.string.username)))
            add(EditorField(password, { password = it }, stringResource(R.string.password), isPassword = true))
        },
        status = status,
        statusIsGood = false,
        testing = busy,
        canSubmit = username.isNotBlank() && password.isNotBlank() &&
            (!needsKey || (key.isNotBlank() && secret.isNotBlank())),
        onTest = ::submit,
        onSave = ::submit,
        onDismiss = onDismiss,
    )
}

/** Everything this build is made of, and the terms each part came under. */
@Composable
private fun LicensesAlert(haze: HazeState, onDismiss: () -> Unit) {
    AlertScaffold(hazeState = haze, onDismiss = onDismiss) {
        Column(
            Modifier
                .fillMaxWidth()
                .heightIn(max = 440.dp)
                .verticalScroll(rememberScrollState())
                .padding(horizontal = 16.dp, vertical = 19.dp),
        ) {
            Text(
                DesktopStrings["d_third_party_licenses", "Third-party licenses"],
                style = MaterialTheme.typography.titleMedium,
                color = MaterialTheme.colorScheme.onSurface,
            )
            DesktopLicenses.groups.forEach { group ->
                Text(
                    group.title,
                    style = MaterialTheme.typography.labelLarge,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(top = 16.dp, bottom = 4.dp),
                )
                group.entries.forEach { entry ->
                    Text(entry.name, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurface)
                    Text(
                        "${entry.license} · ${entry.url}",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.padding(bottom = 8.dp),
                    )
                }
            }
        }
        AlertRule()
        AlertAction(label = stringResource(R.string.done), emphasised = true, onClick = onDismiss)
    }
}
