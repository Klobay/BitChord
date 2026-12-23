@file:Suppress("PackageDirectoryMismatch")

package com.music.bitchord.data.listentogether

import com.music.bitchord.desktop.DesktopListenTogether
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.withTimeoutOrNull
import java.net.URI

sealed interface ServerUrlError {
    data object Whitespace : ServerUrlError
    data object InvalidScheme : ServerUrlError
    data object InvalidHost : ServerUrlError
    data object InvalidPort : ServerUrlError
    data object InvalidPath : ServerUrlError
    data object HasPath : ServerUrlError
    data object HasQuery : ServerUrlError
    data object HasFragment : ServerUrlError
    data object Malformed : ServerUrlError
}

sealed interface ServerUrlValidationResult {
    data class Valid(val normalizedUrl: String) : ServerUrlValidationResult
    data class Invalid(val error: ServerUrlError) : ServerUrlValidationResult
}

sealed interface ServerConnectionState {
    data object Checking : ServerConnectionState
    data class DefaultOnline(val latencyMs: Long) : ServerConnectionState
    data class CustomOnline(val latencyMs: Long) : ServerConnectionState
    data class CustomFallback(val latencyMs: Long) : ServerConnectionState
    data object Offline : ServerConnectionState
}

data class ProbeResult(val isOnline: Boolean, val latencyMs: Long = 0L)

val ServerConnectionState.latencyMs: Long?
    get() = when (this) {
        is ServerConnectionState.DefaultOnline -> latencyMs
        is ServerConnectionState.CustomOnline -> latencyMs
        is ServerConnectionState.CustomFallback -> latencyMs
        ServerConnectionState.Checking, ServerConnectionState.Offline -> null
    }

val ServerConnectionState.isFallback: Boolean
    get() = this is ServerConnectionState.CustomFallback

internal val ServerConnectionState.health: ListenTogether.Health
    get() = when (this) {
        ServerConnectionState.Checking -> ListenTogether.Health.CHECKING
        ServerConnectionState.Offline -> ListenTogether.Health.OFFLINE
        else -> ListenTogether.Health.ONLINE
    }

/** The phone's party, under the phone's names, on top of [DesktopListenTogether]. */
internal object ListenTogether {
    typealias State = DesktopListenTogether.State
    typealias Connection = DesktopListenTogether.Connection

    enum class Health { UNKNOWN, CHECKING, ONLINE, OFFLINE }

    data class ServerStatus(
        val health: Health = Health.UNKNOWN,
        val latencyMs: Long = 0,
        val isFallback: Boolean = false,
    )

    sealed interface SwitchPartyResult {
        data class Success(val partyCode: String) : SwitchPartyResult
        data class TargetFailedRecovered(val partyCode: String, val targetError: String) : SwitchPartyResult
        data class TargetFailedNoParty(val targetError: String) : SwitchPartyResult
    }

    const val CODE_LENGTH = DesktopListenTogether.CODE_LENGTH

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)

    val state: StateFlow<State> get() = DesktopListenTogether.state
    val activity: StateFlow<List<PartyActivity>> get() = DesktopListenTogether.activity
    val customServerUrl: StateFlow<String> get() = DesktopListenTogether.customServerUrl
    val hasServer: Boolean get() = DesktopListenTogether.hasServer

    val serverConnectionState: StateFlow<ServerConnectionState> =
        DesktopListenTogether.serverStatus.map(::connectionState)
            .stateIn(scope, SharingStarted.Eagerly, connectionState(DesktopListenTogether.serverStatus.value))

    private fun connectionState(status: DesktopListenTogether.ServerStatus): ServerConnectionState =
        when (status.health) {
            DesktopListenTogether.Health.CHECKING -> ServerConnectionState.Checking
            DesktopListenTogether.Health.OFFLINE -> ServerConnectionState.Offline
            DesktopListenTogether.Health.ONLINE -> when {
                status.isFallback -> ServerConnectionState.CustomFallback(status.latencyMs)
                customServerUrl.value.isNotBlank() -> ServerConnectionState.CustomOnline(status.latencyMs)
                else -> ServerConnectionState.DefaultOnline(status.latencyMs)
            }
        }

    fun nickname(): String = DesktopListenTogether.nickname()
    fun setNickname(value: String) = DesktopListenTogether.setNickname(value)
    fun myAvatarUrl(): String? = DesktopListenTogether.myAvatarUrl()
    fun inviteLink(code: String): String = DesktopListenTogether.inviteUrl(code)
    fun partyPositionMs(): Long? = DesktopListenTogether.partyPositionMs()
    fun activePartyServerBase(): String? = DesktopListenTogether.activeServer()
    fun effectiveIdleServerBase(): String = DesktopListenTogether.idleServer()

    fun resolveSwitchTarget(inviteServer: String?, customServer: String): String =
        inviteServer ?: customServer.ifBlank { effectiveIdleServerBase() }

    /** The socket here opens with the party and mends itself, so there is nothing to restore. */
    fun ensureConnected() = Unit

    fun setScreenActive(active: Boolean) {
        if (active && !state.value.inParty) DesktopListenTogether.refreshServerHealth()
    }

    fun parseAndNormalizeServerUrl(raw: String): ServerUrlValidationResult {
        val trimmed = raw.trim()
        if (trimmed.any(Char::isWhitespace)) return ServerUrlValidationResult.Invalid(ServerUrlError.Whitespace)
        DesktopListenTogether.normalizeServerUrl(trimmed).onSuccess {
            return ServerUrlValidationResult.Valid(it)
        }
        val uri = runCatching { URI(if ("://" in trimmed) trimmed else "https://$trimmed") }.getOrNull()
        return ServerUrlValidationResult.Invalid(
            when {
                uri == null -> ServerUrlError.Malformed
                uri.scheme?.lowercase() !in setOf("http", "https") -> ServerUrlError.InvalidScheme
                uri.rawQuery != null -> ServerUrlError.HasQuery
                uri.rawFragment != null -> ServerUrlError.HasFragment
                uri.port != -1 && uri.port !in 1..65535 -> ServerUrlError.InvalidPort
                uri.rawPath.orEmpty().split('/').any { it == "." || it == ".." } -> ServerUrlError.InvalidPath
                else -> ServerUrlError.InvalidHost
            },
        )
    }

    suspend fun probeHealthWithLatency(serverUrl: String, timeoutMs: Long): ProbeResult {
        val (online, latencyMs) = DesktopListenTogether.probeHealth(serverUrl.trimEnd('/'), timeoutMs)
        return ProbeResult(online, latencyMs)
    }

    /** Saves the address, then answers with what trying it found. */
    suspend fun setCustomServerUrl(normalizedUrl: String): ServerConnectionState {
        DesktopListenTogether.setCustomServerUrl(normalizedUrl)
            .onFailure { return serverConnectionState.value }
        val settled = withTimeoutOrNull(PROBE_LIMIT_MS) {
            DesktopListenTogether.serverStatus.first { it.health != DesktopListenTogether.Health.CHECKING }
        }
        return settled?.let(::connectionState) ?: ServerConnectionState.Offline
    }

    suspend fun createParty(nickname: String = nickname(), maxMembers: Int = 5): Result<String> =
        DesktopListenTogether.createParty(nickname, maxMembers)

    suspend fun joinParty(code: String, nickname: String = nickname()): Result<String> =
        DesktopListenTogether.joinParty(code, nickname)

    suspend fun previewParty(code: String, server: String? = null): Result<PartyPreview> =
        DesktopListenTogether.previewParty(code, server)

    suspend fun leaveParty() = DesktopListenTogether.leaveParty()

    /** Leaves for another party, and comes back to this one if the other turns the listener away. */
    suspend fun switchPartyWithRecovery(
        targetCustomServer: String,
        targetCode: String,
        nickname: String = nickname(),
    ): SwitchPartyResult {
        val previousCode = state.value.code
        val previousServer = customServerUrl.value
        leaveParty()
        if (targetCustomServer != effectiveIdleServerBase()) setCustomServerUrl(targetCustomServer)
        val joined = joinParty(targetCode, nickname)
        joined.onSuccess { return SwitchPartyResult.Success(it) }
        val problem = joined.exceptionOrNull()?.message ?: joined.toString()
        if (customServerUrl.value != previousServer) setCustomServerUrl(previousServer)
        val back = previousCode?.let { joinParty(it, nickname).getOrNull() }
        return if (back != null) {
            SwitchPartyResult.TargetFailedRecovered(back, problem)
        } else {
            SwitchPartyResult.TargetFailedNoParty(problem)
        }
    }

    fun setMaxMembers(value: Int) = DesktopListenTogether.setMaxMembers(value)
    fun setHostOnlyControl(enabled: Boolean) = DesktopListenTogether.setHostOnlyControl(enabled)
    fun kick(memberId: String) = DesktopListenTogether.kick(memberId)

    private const val PROBE_LIMIT_MS = 15_000L
}
