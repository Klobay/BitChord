package com.music.bitchord.desktop.shell

import androidx.activity.compose.AlertBackHandler
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.music.bitchord.R
import com.music.bitchord.desktop.DesktopBrowserCookies
import com.music.bitchord.desktop.DesktopExternalLinks
import com.music.bitchord.desktop.DesktopGoogleAccount
import com.music.bitchord.desktop.DesktopPlatform
import com.music.bitchord.desktop.DesktopStrings
import com.music.bitchord.desktop.DesktopUpdateChecker
import com.music.bitchord.desktop.DesktopWebSignIn
import com.music.bitchord.desktop.DesktopYouTubeProfile
import com.music.bitchord.desktop.WEB_SIGN_IN
import com.music.bitchord.ui.components.AccountProfileSelector
import com.music.bitchord.ui.components.AlertAction
import com.music.bitchord.ui.components.AlertRule
import com.music.bitchord.ui.components.AlertScaffold
import com.music.bitchord.ui.components.ConfirmationAlert
import com.music.bitchord.ui.components.TextValueAlert
import dev.chrisbanes.haze.HazeState
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** Who is listening: the account switcher, the ways to sign in, and the notice of a new version. */
@Composable
internal fun PhoneAccountPrompts(
    haze: HazeState,
    accountsOpen: Boolean,
    accounts: List<DesktopGoogleAccount>,
    activeAccountId: String?,
    activeProfileId: String?,
    onSelect: (DesktopGoogleAccount, DesktopYouTubeProfile) -> Unit,
    onAddAccount: () -> Unit,
    onRemoveAccount: (DesktopGoogleAccount) -> Unit,
    onOpenSettings: () -> Unit,
    onDismissAccounts: () -> Unit,
    signInOpen: Boolean,
    /** Which way of signing in is under way, by its label. */
    busy: String?,
    error: String?,
    onWebSignIn: () -> Unit,
    onImport: (DesktopBrowserCookies.Profile) -> Unit,
    onPaste: (String) -> Unit,
    onDismissSignIn: () -> Unit,
    update: DesktopUpdateChecker.UpdateInfo?,
    onDismissUpdate: () -> Unit,
) {
    if (accountsOpen) {
        AlertBackHandler(onDismissAccounts)
        AccountProfileSelector(
            accounts = accounts,
            activeAccountId = activeAccountId,
            activeProfileId = activeProfileId,
            hazeState = haze,
            onSelect = onSelect,
            onAddAccount = onAddAccount,
            onRemoveAccount = onRemoveAccount,
            onOpenSettings = onOpenSettings,
            onDismiss = onDismissAccounts,
        )
    }
    if (signInOpen) SignInAlert(haze, busy, error, onWebSignIn, onImport, onPaste, onDismissSignIn)
    if (update != null) {
        ConfirmationAlert(
            hazeState = haze,
            title = stringResource(R.string.update_available, update.version),
            description = update.notes?.takeIf(String::isNotBlank)?.take(600)
                ?: stringResource(R.string.update_available_body, update.version),
            confirmLabel = DesktopStrings["d_download", "Download"],
            onConfirm = {
                DesktopExternalLinks.open(update.downloadUrl)
                onDismissUpdate()
            },
            onDismiss = onDismissUpdate,
        )
    }
}

/**
 * Google signs in inside a browser and hands back a session, so this offers the ways a computer
 * has of getting one: a sign-in window of the app's own, a browser already signed in, or the
 * cookie itself.
 */
@Composable
private fun SignInAlert(
    haze: HazeState,
    busy: String?,
    error: String?,
    onWebSignIn: () -> Unit,
    onImport: (DesktopBrowserCookies.Profile) -> Unit,
    onPaste: (String) -> Unit,
    onDismiss: () -> Unit,
) {
    var profiles by remember { mutableStateOf<List<DesktopBrowserCookies.Profile>?>(null) }
    var pasting by remember { mutableStateOf(false) }
    var pasted by remember { mutableStateOf("") }
    LaunchedEffect(Unit) {
        profiles = withContext(Dispatchers.IO) {
            // Chromium keeps its cookies on Windows under a key only the browser itself may use.
            DesktopBrowserCookies.profiles().filterNot {
                DesktopPlatform.isWindows && it.family == DesktopBrowserCookies.Family.CHROMIUM
            }
        }
    }
    val title = DesktopStrings["sign_in_youtube_music", "Sign in to YouTube Music"]
    if (pasting) {
        TextValueAlert(
            hazeState = haze,
            title = title,
            message = error
                ?: DesktopStrings["d_paste_the_cookie_header_for_music_youtube_com", "Paste the Cookie header for music.youtube.com."],
            placeholder = "Cookie",
            value = pasted,
            onValueChange = { pasted = it },
            onSave = { onPaste(pasted.trim()) },
            onDismiss = { pasting = false },
            saveEnabled = pasted.isNotBlank() && busy == null,
        )
        return
    }
    // A tap beside the card is not a way out: leaving would cancel a sign-in window still open.
    AlertScaffold(hazeState = haze, onDismiss = { if (busy == null) onDismiss() }) {
        Column(
            modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 19.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Text(
                title,
                style = MaterialTheme.typography.bodyLarge.copy(fontSize = 17.sp, fontWeight = FontWeight.W600),
                color = MaterialTheme.colorScheme.onSurface,
                textAlign = TextAlign.Center,
            )
            Text(
                error ?: if (DesktopWebSignIn.available) {
                    "Sign in with Google in a BitChord window, then choose \"Use this profile\"."
                } else {
                    DesktopStrings[
                        "d_google_signs_in_inside_a_browser",
                        "Google signs in inside a browser and hands back a session. Pick a browser " +
                            "here that is already signed in and BitChord will use its session.",
                    ]
                },
                modifier = Modifier.padding(top = 4.dp),
                style = MaterialTheme.typography.bodyMedium.copy(fontSize = 13.sp, lineHeight = 17.sp),
                color = if (error != null) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurface,
                textAlign = TextAlign.Center,
            )
        }
        Column(Modifier.heightIn(max = 300.dp).verticalScroll(rememberScrollState())) {
            if (DesktopWebSignIn.available) {
                AlertRule()
                SignInRow("Sign in with Google", busy == WEB_SIGN_IN, enabled = busy == null, onClick = onWebSignIn)
            }
            val found = profiles
            if (found == null) {
                AlertRule()
                SignInRow(DesktopStrings["d_looking_for_browsers", "Looking for browsers…"], working = true, enabled = false) {}
            }
            found.orEmpty().forEach { profile ->
                AlertRule()
                SignInRow(profile.label, busy == profile.label, enabled = busy == null) { onImport(profile) }
            }
            AlertRule()
            SignInRow(
                DesktopStrings["d_paste_a_cookie_instead", "Paste a cookie instead"],
                working = false,
                enabled = busy == null,
            ) { pasting = true }
        }
        AlertRule()
        AlertAction(label = stringResource(R.string.cancel), emphasised = false, onClick = onDismiss)
    }
}

@Composable
private fun SignInRow(label: String, working: Boolean, enabled: Boolean, onClick: () -> Unit) {
    Row(
        Modifier
            .fillMaxWidth()
            .heightIn(min = 44.dp)
            .clickable(enabled = enabled, onClick = onClick)
            .padding(horizontal = 16.dp, vertical = 9.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            label,
            style = MaterialTheme.typography.bodyLarge.copy(fontSize = 15.sp),
            color = MaterialTheme.colorScheme.onSurface,
            modifier = Modifier.weight(1f),
        )
        if (working) CircularProgressIndicator(strokeWidth = 2.dp, modifier = Modifier.size(16.dp))
    }
}
