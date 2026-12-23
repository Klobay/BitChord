@file:Suppress("PackageDirectoryMismatch")

package com.music.bitchord.auth

import com.music.bitchord.data.settings.AppSettings
import com.music.bitchord.desktop.DesktopDiscordRpc
import com.music.bitchord.desktop.DesktopGoogleAccount
import com.music.bitchord.desktop.DesktopYouTubeProfile

/** The desktop's stored logins carry everything the phone's account pages read of theirs. */
typealias GoogleAccountSession = DesktopGoogleAccount

typealias YouTubeProfile = DesktopYouTubeProfile

fun clearSpotifyWebSession() = AppSettings.setSpotifySpdcToken("")

fun clearDiscordWebSession() = DesktopDiscordRpc.signOut()
