@file:Suppress("PackageDirectoryMismatch")

package com.music.bitchord.ui.screens

import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.rounded.Add
import androidx.compose.material.icons.rounded.Download
import androidx.compose.material.icons.rounded.DragHandle
import androidx.compose.material.icons.rounded.Extension
import androidx.compose.material.icons.rounded.FileDownloadOff
import androidx.compose.material.icons.rounded.GraphicEq
import androidx.compose.material.icons.rounded.PlayCircle
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.zIndex
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.music.bitchord.R
import com.music.bitchord.data.settings.AppSettings
import com.music.bitchord.data.settings.AudioQuality
import com.music.bitchord.desktop.DesktopAudioQuality
import com.music.bitchord.desktop.DesktopDetectedFormat
import com.music.bitchord.desktop.DesktopSourceConfig
import com.music.bitchord.desktop.DesktopSourceFormats
import com.music.bitchord.desktop.DesktopSourceKind
import com.music.bitchord.desktop.duplicateOf
import com.music.bitchord.ui.components.AddonEditorAlert
import com.music.bitchord.ui.components.IosSwitch
import com.music.bitchord.ui.icons.SfIcons
import dev.chrisbanes.haze.HazeState
import java.util.UUID
import kotlinx.coroutines.launch

/**
 * The phone's Sources page: every place a track can be streamed from, in the order they are asked.
 */
@Composable
internal fun SourcesScreen(
    configs: List<DesktopSourceConfig>,
    checkSource: suspend (DesktopSourceConfig) -> Result<String>,
    onEditSource: (DesktopSourceConfig) -> Unit,
    onSetEnabled: (DesktopSourceConfig, Boolean) -> Unit,
    onReorder: (List<DesktopSourceConfig>) -> Unit,
    contentPadding: PaddingValues,
    modifier: Modifier = Modifier,
) {
    val ceiling by AppSettings.audioQualityWifi.collectAsStateWithLifecycle()
    val allowed = DesktopAudioQuality.valueOf(ceiling.name)

    /** Last known reachability per source, filled in as the probes come back. */
    val health = remember { mutableStateMapOf<String, Result<String>>() }
    LaunchedEffect(configs.filter { it.kind.needsServer }.map { it.id to it.baseUrl }) {
        configs.filter { it.kind.needsServer && it.isComplete }.forEach { health[it.id] = checkSource(it) }
    }

    Column(
        modifier = modifier
            .fillMaxWidth()
            .verticalScroll(rememberScrollState())
            .padding(contentPadding),
    ) {
        SettingsPageTitle(stringResource(R.string.source))
        SettingsGroup(
            header = stringResource(R.string.sources_order_header),
            footer = buildString {
                append(stringResource(R.string.sources_order_footer))
                if (ceiling != AudioQuality.LOSSLESS) {
                    append("\n\n")
                    append(stringResource(R.string.sources_quality_capped))
                } else if (configs.none { it.enabled && it.isComplete && it.kind.supportsLossless }) {
                    append("\n\n")
                    append(stringResource(R.string.sources_no_lossless))
                }
            },
        ) {
            val addons = configs.filter { it.isUserAdded }
            val fixed = configs.filterNot { it.isUserAdded }.sortedBy { it.kind.rank }
            val row: @Composable (Int, DesktopSourceConfig, (@Composable () -> Unit)?) -> Unit =
                { position, config, handle ->
                    SourceRow(
                        position = position,
                        config = config,
                        health = health[config.id],
                        skippedByQuality = config.enabled && !allowed.permits(config.kind),
                        ceiling = ceiling,
                        onClick = if (config.kind.needsServer) ({ onEditSource(config) }) else null,
                        // The fallback every other source falls back to, so it is always on.
                        onToggle = if (config.kind == DesktopSourceKind.YOUTUBE) null else ({ onSetEnabled(config, it) }),
                        handle = handle,
                    )
                }
            ReorderableAddons(addons = addons, onReorder = onReorder, row = row)
            fixed.forEachIndexed { index, config ->
                if (index > 0) RowDivider()
                row(addons.size + index + 1, config, null)
            }
            RowDivider()
            AddSourceRow(
                onClick = {
                    onEditSource(DesktopSourceConfig(id = UUID.randomUUID().toString(), kind = DesktopSourceKind.ADDON))
                },
            )
        }
        Spacer(Modifier.height(32.dp))
    }
}

@Composable
private fun SourceRow(
    position: Int,
    config: DesktopSourceConfig,
    health: Result<String>?,
    onClick: (() -> Unit)?,
    /** Null for a source that cannot be switched off, which gets a label instead. */
    onToggle: ((Boolean) -> Unit)?,
    /** On, but skipped by the quality ceiling. */
    skippedByQuality: Boolean,
    ceiling: AudioQuality,
    handle: (@Composable () -> Unit)?,
) {
    val dimmed = !config.enabled || skippedByQuality
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clickable(enabled = onClick != null) { onClick?.invoke() }
            .heightIn(min = 60.dp)
            .padding(horizontal = ROW_INSET, vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            text = "$position",
            style = MaterialTheme.typography.bodyLarge,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.width(18.dp).alpha(if (dimmed) 0.4f else 1f),
        )
        Spacer(Modifier.width(6.dp))
        Icon(
            imageVector = when (config.kind) {
                DesktopSourceKind.JIOSAAVN -> SfIcons.GraphicEq
                DesktopSourceKind.YOUTUBE -> SfIcons.PlayCircle
                else -> SfIcons.Extension
            },
            contentDescription = null,
            tint = MaterialTheme.colorScheme.onBackground,
            modifier = Modifier.size(ICON_SIZE).alpha(if (dimmed) 0.4f else 1f),
        )
        Spacer(Modifier.width(ICON_GAP))
        Column(Modifier.weight(1f).alpha(if (dimmed) 0.4f else 1f)) {
            Text(
                text = config.displayName,
                style = MaterialTheme.typography.bodyLarge,
                color = MaterialTheme.colorScheme.onBackground,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            Text(
                text = if (skippedByQuality) {
                    stringResource(
                        R.string.source_skipped_by_quality,
                        stringResource(R.string.audio_quality),
                        ceiling.label,
                    )
                } else {
                    config.statusLine(health)
                },
                style = MaterialTheme.typography.bodyMedium,
                color = if (health?.isFailure == true && !skippedByQuality) {
                    MaterialTheme.colorScheme.error
                } else {
                    MaterialTheme.colorScheme.onSurfaceVariant
                },
            )
            if (config.kind == DesktopSourceKind.ADDON && config.isComplete) {
                Row(modifier = Modifier.padding(top = 2.dp), verticalAlignment = Alignment.CenterVertically) {
                    Icon(
                        imageVector = if (config.allowDownloads) SfIcons.Download else SfIcons.FileDownloadOff,
                        contentDescription = null,
                        tint = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.size(14.dp),
                    )
                    Spacer(Modifier.width(4.dp))
                    Text(
                        text = stringResource(
                            if (config.allowDownloads) R.string.source_downloads_on else R.string.source_downloads_off,
                        ),
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        maxLines = 1,
                    )
                }
            }
        }
        Spacer(Modifier.width(8.dp))
        if (onToggle == null) {
            Text(
                text = stringResource(R.string.always_on),
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        } else {
            IosSwitch(checked = config.enabled, onCheckedChange = onToggle)
        }
        if (handle != null) {
            Spacer(Modifier.width(4.dp))
            handle()
        }
    }
}

/** The second line of a row: what this source is, or what is wrong with it. */
@Composable
private fun DesktopSourceConfig.statusLine(health: Result<String>?): String {
    val labels = kind.labels.take(3).joinToString(" · ")
    return when {
        !isComplete -> stringResource(R.string.source_setup_required)
        kind == DesktopSourceKind.JIOSAAVN -> stringResource(R.string.jiosaavn_mismatch_warning)
        !kind.needsServer -> labels
        health == null -> stringResource(R.string.checking)
        health.isSuccess -> listOf(health.getOrThrow(), labels).filter(String::isNotBlank).joinToString(" · ")
        else -> stringResource(R.string.source_unreachable, health.exceptionOrNull()?.message.orEmpty())
    }
}

/** An addon's address, checked for what is actually there before it is kept. */
@Composable
internal fun SourceEditorAlert(
    hazeState: HazeState,
    config: DesktopSourceConfig,
    configured: List<DesktopSourceConfig>,
    onSave: (DesktopSourceConfig) -> Unit,
    onDelete: () -> Unit,
    onDismiss: () -> Unit,
) {
    val isNew = configured.none { it.id == config.id }
    var baseUrl by remember { mutableStateOf(config.baseUrl) }
    var busy by remember { mutableStateOf(false) }
    var status by remember { mutableStateOf<String?>(null) }
    var statusIsGood by remember { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    val connected = stringResource(R.string.connected)
    val unreadable = stringResource(R.string.source_unrecognised)
    val alreadyAdded = stringResource(R.string.source_already_added)

    /** What is at the address, or the reason nothing here can use it. */
    suspend fun identify(): Result<Pair<DesktopSourceConfig, String>> =
        DesktopSourceFormats.identify(baseUrl.trim()).mapCatching { found ->
            when (found) {
                is DesktopDetectedFormat.Addon -> config.copy(
                    kind = DesktopSourceKind.ADDON,
                    baseUrl = found.baseUrl,
                    label = found.manifest.displayName,
                    allowDownloads = found.manifest.downloadsAllowed,
                ) to found.manifest.displayName
                is DesktopDetectedFormat.ModuleIndex -> config.copy(
                    kind = DesktopSourceKind.CUSTOM_MODULE,
                    baseUrl = found.url.ifBlank { baseUrl.trim() },
                ) to "${found.moduleCount} modules"
                is DesktopDetectedFormat.Unsupported -> error(found.reason)
            }
        }

    fun run(thenSave: Boolean) {
        if (busy) return
        busy = true
        status = null
        scope.launch {
            val found = identify()
            busy = false
            val (candidate, detail) = found.getOrElse {
                statusIsGood = false
                status = it.message ?: unreadable
                return@launch
            }
            // Checked against what the address turned out to be, so an addon's root and its
            // manifest.json are known for the one source they are.
            val twin = configured.duplicateOf(candidate.baseUrl, exceptId = config.id)
            statusIsGood = twin == null
            status = twin?.let { String.format(alreadyAdded, it.displayName) } ?: "$connected · $detail"
            if (twin == null && thenSave) onSave(candidate)
        }
    }

    AddonEditorAlert(
        hazeState = hazeState,
        title = if (isNew) stringResource(R.string.add_addon) else config.displayName,
        description = stringResource(R.string.addon_url_description),
        urlValue = baseUrl,
        // A result describes the address it was run against.
        onUrlChange = { baseUrl = it; status = null },
        urlPlaceholder = "https://my-addon.example.com",
        status = status,
        statusIsGood = statusIsGood,
        testing = busy,
        canSubmit = baseUrl.isNotBlank(),
        onTest = { run(thenSave = false) },
        onSave = { run(thenSave = true) },
        onRemove = if (isNew) null else onDelete,
        onDismiss = onDismiss,
    )
}

/**
 * The added sources, dragged by their grip into the order they are asked in. With one there is
 * nothing to reorder, and a grip that cannot move anything is a control that lies.
 */
@Composable
private fun ReorderableAddons(
    addons: List<DesktopSourceConfig>,
    onReorder: (List<DesktopSourceConfig>) -> Unit,
    row: @Composable (Int, DesktopSourceConfig, (@Composable () -> Unit)?) -> Unit,
) {
    if (addons.isEmpty()) return
    if (addons.size == 1) {
        row(1, addons.first(), null)
        // The same trailing rule the reorderable rows below emit, so the row
        // that follows this block is separated whichever branch drew it.
        RowDivider()
        return
    }

    var liveOrder by remember(addons) { mutableStateOf(addons) }
    var dragged by remember { mutableStateOf<String?>(null) }

    /** Distance the finger has covered since this gesture began, in pixels. */
    var totalDrag by remember { mutableFloatStateOf(0f) }

    /** Which slot of [liveOrder] it began on. */
    var startIndex by remember { mutableIntStateOf(0) }

    // Each row's height — the row plus its trailing hairline, measured off the
    // wrapper holding both — by addon id. Per row rather than one shared pitch,
    // because a row's status line wraps to as many lines as its message needs,
    // so an addon with an error stands taller than its neighbours. Frozen for
    // the duration of a gesture so a relayout mid-drag cannot move the
    // boundaries the drag is being measured against underneath it.
    val heights = remember { mutableStateMapOf<String, Float>() }
    var lockedHeights by remember { mutableStateOf<Map<String, Float>>(emptyMap()) }

    /** How far the dragged row's slot has moved since the gesture began: the heights of the rows it has passed. */
    var slotShift by remember { mutableFloatStateOf(0f) }

    liveOrder.forEachIndexed { index, config ->
        // Keyed on the config's id so this composable — gesture and all —
        // follows that addon from slot to slot. Matched by position instead,
        // the first swap would change the key under the finger, restart the
        // `pointerInput` coroutine mid-gesture, and stall the drag one swap
        // after it started.
        key(config.id) {
            val isDragging = config.id == dragged
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .zIndex(if (isDragging) 1f else 0f)
                    .onSizeChanged { heights[config.id] = it.height.toFloat() }
                    .graphicsLayer {
                        // Read in the draw phase, so a drag moves the row
                        // without recomposing the list at all. The row sits
                        // wherever the finger has carried it from where it was
                        // picked up, less whatever the swaps have already moved
                        // its slot — so a swap relocates the slot and shortens
                        // this by exactly as much, and the row does not budge.
                        translationY = if (isDragging) totalDrag - slotShift else 0f
                    },
            ) {
                row(index + 1, config) {
                    Icon(
                        imageVector = SfIcons.DragHandle,
                        contentDescription = stringResource(R.string.drag_to_reorder),
                        tint = MaterialTheme.colorScheme.onSurface.copy(alpha = 0.35f),
                        modifier = Modifier
                            .size(20.dp)
                            // A constant key on purpose: the row is pinned by
                            // [key] above, so nothing about a reorder should
                            // restart this coroutine.
                            .pointerInput(Unit) {
                                detectDragGestures(
                                    onDragStart = {
                                        dragged = config.id
                                        totalDrag = 0f
                                        slotShift = 0f
                                        startIndex = liveOrder.indexOfFirst { it.id == config.id }
                                        lockedHeights = heights.toMap()
                                    },
                                    onDrag = { change, delta ->
                                        change.consume()
                                        val height = { id: String -> lockedHeights[id] ?: 0f }
                                        var at = liveOrder.indexOfFirst { it.id == config.id }
                                        if (at < 0 || lockedHeights.isEmpty()) return@detectDragGestures

                                        // Held past either end the row stops
                                        // there under the finger, rather than
                                        // running off the list and having to be
                                        // dragged all the way back. The ends are
                                        // the rows above and below the slot it
                                        // started in, taken from the current
                                        // order with the swaps undone.
                                        val others = liveOrder.filterNot { it.id == config.id }
                                        totalDrag = (totalDrag + delta.y).coerceIn(
                                            -others.take(startIndex).sumOf { height(it.id).toDouble() }.toFloat(),
                                            others.drop(startIndex).sumOf { height(it.id).toDouble() }.toFloat(),
                                        )

                                        // A loop, not an `if`: one pointer event
                                        // can cover several rows when the finger
                                        // is quick, and settling one row per
                                        // event would leave the list trailing.
                                        // A swap with a neighbour moves the slot
                                        // by that neighbour's height, so the
                                        // threshold is a share of the row being
                                        // passed, whatever height either row is.
                                        while (true) {
                                            val offset = totalDrag - slotShift
                                            val below = liveOrder.getOrNull(at + 1)?.let { height(it.id) }
                                            val above = liveOrder.getOrNull(at - 1)?.let { height(it.id) }
                                            if (below != null && below > 0f && offset > below * SWAP_THRESHOLD) {
                                                liveOrder = liveOrder.toMutableList()
                                                    .apply { add(at + 1, removeAt(at)) }
                                                slotShift += below
                                                at++
                                            } else if (above != null && above > 0f && offset < -above * SWAP_THRESHOLD) {
                                                liveOrder = liveOrder.toMutableList()
                                                    .apply { add(at - 1, removeAt(at)) }
                                                slotShift -= above
                                                at--
                                            } else {
                                                break
                                            }
                                        }
                                    },
                                    onDragEnd = {
                                        dragged = null
                                        totalDrag = 0f
                                        slotShift = 0f
                                        onReorder(liveOrder)
                                    },
                                    onDragCancel = {
                                        dragged = null
                                        totalDrag = 0f
                                        slotShift = 0f
                                        liveOrder = addons
                                    },
                                )
                            },
                    )
                }
                // After the row, not before it, so every wrapper is exactly one
                // row plus one hairline — the height the drag measures it by.
                // With the divider leading, the first wrapper was short by a
                // rule.
                RowDivider()
            }
        }
    }
}

/** How far past a neighbour a row is carried before the two trade places, as a share of its height. */
private const val SWAP_THRESHOLD = 0.6f

/** The one row on the page that adds something rather than describing something. */
@Composable
private fun AddSourceRow(onClick: () -> Unit) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clickable(onClick = onClick)
            .heightIn(min = 60.dp)
            .padding(horizontal = ROW_INSET, vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        // Aligned with the numbers above it rather than with their icons, so
        // the plus reads as belonging to the same column the list is indexed by.
        Spacer(Modifier.width(24.dp))
        Icon(
            imageVector = SfIcons.Add,
            contentDescription = null,
            tint = MaterialTheme.colorScheme.primary,
            modifier = Modifier.size(ICON_SIZE),
        )
        Spacer(Modifier.width(ICON_GAP))
        Column(Modifier.weight(1f)) {
            Text(
                text = stringResource(R.string.add_addon),
                style = MaterialTheme.typography.bodyLarge,
                color = MaterialTheme.colorScheme.primary,
            )
            Text(
                text = stringResource(R.string.add_addon_detail),
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = 2,
            )
        }
    }
}
