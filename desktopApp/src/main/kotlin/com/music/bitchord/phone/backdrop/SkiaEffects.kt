/*
 * Vendored from Kyant0/backdrop v2.0.0 (io.github.kyant0:backdrop)
 * https://github.com/Kyant0/backdrop — Copyright 2025 Kyant0, Apache License 2.0
 *
 * Vendored so the library ships as source with this app (binary AARs compiled
 * against older Compose broke at runtime) and to add a backdrop resolution
 * scale for cheaper effect rendering. KMP expect/actual declarations were
 * merged; this is the Skia side, for the desktop. Package renamed accordingly.
 */
@file:Suppress("PackageDirectoryMismatch")

package com.music.bitchord.ui.components.backdrop.internal

import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.graphics.Paint
import androidx.compose.ui.graphics.RenderEffect
import androidx.compose.ui.graphics.asComposeRenderEffect
import androidx.compose.ui.graphics.asSkiaColorFilter
import com.music.bitchord.ui.components.backdrop.RuntimeShader
import com.music.bitchord.ui.components.backdrop.asComposeShader
import com.music.bitchord.ui.components.backdrop.asImageFilter
import com.music.bitchord.phone.skia
import org.jetbrains.skia.FilterBlurMode
import org.jetbrains.skia.ImageFilter
import org.jetbrains.skia.MaskFilter

/** Android's blur radius to the standard deviation Skia takes, as Android converts it itself. */
private fun sigma(radius: Float): Float = radius * 0.57735f + 0.5f

internal fun Paint.blur(radius: Float) {
    skia.maskFilter =
        if (radius > 0f) MaskFilter.makeBlur(FilterBlurMode.NORMAL, sigma(radius)) else null
}

internal fun Paint.setRuntimeShader(runtimeShader: RuntimeShader?) {
    shader = runtimeShader?.asComposeShader()
}

internal fun RenderEffect?.chain(other: RenderEffect): RenderEffect =
    if (this != null) {
        ImageFilter.makeCompose(other.skia, this.skia).asComposeRenderEffect()
    } else {
        other
    }

internal fun RuntimeShaderEffect(runtimeShader: RuntimeShader, uniformShaderName: String): RenderEffect =
    runtimeShader.asImageFilter(uniformShaderName, input = null).asComposeRenderEffect()

internal fun ColorFilterEffect(renderEffect: RenderEffect?, colorFilter: ColorFilter): RenderEffect =
    ImageFilter.makeColorFilter(colorFilter.asSkiaColorFilter(), renderEffect?.skia, null)
        .asComposeRenderEffect()
