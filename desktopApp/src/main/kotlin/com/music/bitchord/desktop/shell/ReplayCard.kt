package com.music.bitchord.desktop.shell

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.requiredHeight
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.ImageComposeScene
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.dp
import com.music.bitchord.R
import com.music.bitchord.data.settings.AppSettings
import com.music.bitchord.data.stats.ReplaySummary
import com.music.bitchord.desktop.DesktopTrackLog
import com.music.bitchord.ui.player.MeshGradientBackground
import com.music.bitchord.ui.player.rememberArtworkColors
import com.music.bitchord.ui.replay.ReplayStoryPage
import com.music.bitchord.ui.replay.StoryPage
import com.music.bitchord.ui.replay.localizedLabel
import com.music.bitchord.ui.replay.rotated
import com.music.bitchord.ui.replay.storyArtwork
import com.music.bitchord.ui.replay.storyHue
import com.music.bitchord.ui.theme.BitChordTheme
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import org.jetbrains.skia.EncodedImageFormat
import java.nio.file.Files
import java.nio.file.Path

/**
 * Saves a Replay card as a picture. The phone hands it to a share sheet, which a computer has none
 * of; what every app here can take is a file, so it goes where pictures go and says so.
 */
internal fun PhoneShell.saveReplayCard(summary: ReplaySummary, page: ReplayStoryPage) {
    scope.launch {
        val saved = runCatching {
            val scene = ImageComposeScene(CARD_WIDTH, CARD_HEIGHT, Density(CARD_DENSITY)) {
                BitChordTheme(darkTheme = true, font = AppSettings.appFont.value) { ReplayCard(summary, page) }
            }
            try {
                // Its covers arrive over the network, and it draws whatever has.
                repeat(CARD_FRAMES) { frame ->
                    scene.render(frame * FRAME_MS * 1_000_000L)
                    delay(FRAME_MS)
                }
                val png = scene.render(CARD_FRAMES * FRAME_MS * 1_000_000L).encodeToData(EncodedImageFormat.PNG)!!.bytes
                val folder = Files.createDirectories(Path.of(System.getProperty("user.home"), "Pictures", "BitChord"))
                Files.write(folder.resolve("Replay ${page.name.lowercase()} ${System.currentTimeMillis()}.png"), png)
            } finally {
                scene.close()
            }
        }.onFailure { DesktopTrackLog.log("replay: could not draw the card: ${it.message}") }.getOrNull()
        notify(saved?.let { "Saved to $it" } ?: text(R.string.couldnt_draw_picture))
    }
}

/** The story's card without the story's furniture: no cross, no progress, nothing to press. */
@Composable
private fun ReplayCard(summary: ReplaySummary, page: ReplayStoryPage) {
    val palette = rememberArtworkColors(summary.storyArtwork(page)).rotated(storyHue(page))
    BoxWithConstraints(Modifier.fillMaxSize().background(Color(0xFF17171A)).clipToBounds()) {
        val cardHeight = maxHeight
        MeshGradientBackground(palette = palette, trackKey = page.name, animated = false)
        Box(
            Modifier.fillMaxSize().background(
                Brush.verticalGradient(
                    0.0f to Color.Black.copy(alpha = 0.45f),
                    0.35f to Color.Black.copy(alpha = 0.10f),
                    1.0f to Color.Black.copy(alpha = 0.34f),
                ),
            ),
        )
        // Taller than the card by the row its share button sits in, which puts that off the edge.
        Box(Modifier.align(Alignment.TopCenter).fillMaxWidth().requiredHeight(cardHeight)) {
            Box(
                Modifier
                    .align(Alignment.TopCenter)
                    .fillMaxWidth()
                    .requiredHeight(cardHeight + SHARE_ROW)
                    .padding(top = SHARE_ROW / 2),
            ) { StoryPage(page = page, summary = summary, onShare = {}) }
        }
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 20.dp, vertical = 36.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                "Replay · ${summary.localizedLabel(LocalContext.current)}",
                style = MaterialTheme.typography.titleMedium,
                fontWeight = FontWeight.W700,
                color = Color.White,
                modifier = Modifier.weight(1f),
            )
            Icon(
                painter = painterResource(R.drawable.ic_logo),
                contentDescription = null,
                tint = Color.White.copy(alpha = 0.9f),
                modifier = Modifier.size(width = 26.dp, height = 17.dp),
            )
        }
    }
}

private const val CARD_WIDTH = 1080
private const val CARD_HEIGHT = 1920
private const val CARD_DENSITY = 2.75f
private const val CARD_FRAMES = 60
private const val FRAME_MS = 40L
private val SHARE_ROW = 62.dp
