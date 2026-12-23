package com.music.bitchord.desktop

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.music.bitchord.R
import com.music.bitchord.ui.components.AudioPopupCard
import com.music.bitchord.ui.components.PipelineRule
import com.music.bitchord.ui.icons.SfIcons
import dev.chrisbanes.haze.HazeState

/**
 * The signal chain behind what is playing, stage by stage: the stream that arrived, the decoder,
 * whether anything is being resampled, the processing on top, and the device it lands on. The
 * phone's `AudioPipelineDialog`, in the same card, over this engine's own readings.
 */
@Composable
internal fun DesktopAudioPipelineDialog(
    hazeState: HazeState,
    format: DesktopStreamFormat?,
    sourceName: String?,
    pipeline: DesktopAudioPipeline,
    onDismiss: () -> Unit,
) {
    // The engine's own copy, so Source and Decoder cannot disagree while an upgrade lands.
    val source = pipeline.sourceFormat ?: format
    val on = DesktopStrings["d_on", "On"]
    val off = stringResource(R.string.off)
    AudioPopupCard(
        hazeState = hazeState,
        title = stringResource(R.string.audio_pipeline),
        subtitle = stringResource(R.string.audio_pipeline_subtitle),
        doneLabel = stringResource(R.string.done),
        onDismiss = onDismiss,
    ) {
        Column(Modifier.fillMaxWidth()) {
            Stage(
                SfIcons.GraphicEq,
                DesktopStrings["pipeline_source", "Source"],
                DesktopStrings["pipeline_format", "Format"] to source?.codecLabel,
                DesktopStrings["pipeline_bitrate", "Bitrate"] to source?.kbps?.let { "$it kbps" },
                DesktopStrings["pipeline_sample_rate", "Sample rate"] to source?.sampleRateHz?.let(::rate),
                DesktopStrings["pipeline_bit_depth", "Bit depth"] to source?.bitDepth?.let { "$it-bit" },
                DesktopStrings["pipeline_channels", "Channels"] to channelLabel(source?.channels),
                DesktopStrings["source", "Source"] to sourceName,
            )
            PipelineRule()
            Stage(
                SfIcons.Extension,
                DesktopStrings["pipeline_decoder", "Decoder"],
                DesktopStrings["pipeline_decoder_name", "Decoder"] to pipeline.decoderLabel,
                DesktopStrings["pipeline_io_rate", "Decoded rate"] to pipeline.decodedSampleRateHz?.let(::rate),
                DesktopStrings["pipeline_channels", "Channels"] to channelLabel(pipeline.decodedChannels),
            )
            PipelineRule()
            Stage(
                SfIcons.Performance,
                DesktopStrings["pipeline_resampler", "Resampler"],
                DesktopStrings["pipeline_resampler", "Resampler"] to if (pipeline.resampling) {
                    "${pipeline.decodedSampleRateHz?.let(::rate)} → ${pipeline.outputSampleRateHz?.let(::rate)}"
                } else {
                    DesktopStrings["d_bit_perfect", "Bit-perfect · no conversion"]
                },
            )
            PipelineRule()
            Stage(
                SfIcons.Sliders,
                DesktopStrings["pipeline_dsp", "DSP"],
                DesktopStrings["equalizer", "Equalizer"] to if (pipeline.equalizerEnabled) on else off,
                DesktopStrings["skip_silence", "Skip silence"] to if (pipeline.skipSilence) on else off,
            )
            PipelineRule()
            Stage(
                SfIcons.VolumeUp,
                DesktopStrings["pipeline_output_device", "Output"],
                DesktopStrings["pipeline_device_name", "Device"] to pipeline.deviceName,
                DesktopStrings["pipeline_pcm_format", "PCM format"] to pipeline.outputBytesPerSample?.let {
                    if (pipeline.outputIsFloat == true) "32-bit float" else "${it * 8}-bit"
                },
                DesktopStrings["pipeline_sample_rate", "Sample rate"] to pipeline.outputSampleRateHz?.let(::rate),
                DesktopStrings["pipeline_channels", "Channels"] to channelLabel(pipeline.outputChannels),
                DesktopStrings["pipeline_buffers", "Buffer"] to
                    pipeline.bufferBytes.takeIf { it > 0 }?.let { "${it / 1024} KB" },
            )
        }
    }
}

/** One stage. Nothing the engine cannot answer is listed at all, rather than shown as "—". */
@Composable
private fun Stage(icon: ImageVector, title: String, vararg rows: Pair<String, String?>) {
    Row(Modifier.fillMaxWidth().padding(start = 14.dp, end = 16.dp, top = 12.dp, bottom = 12.dp)) {
        Box(Modifier.width(26.dp).padding(top = 1.dp), contentAlignment = Alignment.TopCenter) {
            Icon(icon, contentDescription = null, tint = Color.White, modifier = Modifier.size(15.dp))
        }
        Spacer(Modifier.width(12.dp))
        Column {
            Text(
                title,
                style = MaterialTheme.typography.bodyMedium.copy(fontSize = 14.sp, fontWeight = FontWeight.W600),
                color = Color.White,
            )
            rows.forEach { (label, value) ->
                if (value.isNullOrBlank()) return@forEach
                Text(
                    buildAnnotatedString {
                        withStyle(SpanStyle(fontWeight = FontWeight.SemiBold, color = Color.White)) { append("$label: ") }
                        withStyle(SpanStyle(color = Color.White.copy(alpha = 0.82f))) { append(value) }
                    },
                    style = MaterialTheme.typography.bodySmall.copy(fontSize = 12.5.sp, lineHeight = 17.sp),
                    modifier = Modifier.padding(vertical = 1.dp),
                )
            }
        }
    }
}

private fun rate(hz: Int): String = "${hz / 1000.0} kHz"

private fun channelLabel(channels: Int?): String? = when (channels) {
    null -> null
    1 -> DesktopStrings["mono", "Mono"]
    2 -> DesktopStrings["stereo", "Stereo"]
    else -> "$channels ch"
}
