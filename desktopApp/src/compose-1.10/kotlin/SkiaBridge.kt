package com.music.bitchord.phone

import androidx.compose.ui.graphics.Paint
import androidx.compose.ui.graphics.RenderEffect
import androidx.compose.ui.graphics.Shader
import org.jetbrains.skia.ImageFilter

// Compose's way to and from Skia changed names between the two versions this app builds with:
// Windows takes this one, Linux the newer. See `skia-bridge` in build.gradle.kts.

internal val Paint.skia: org.jetbrains.skia.Paint get() = asFrameworkPaint()
internal val RenderEffect.skia: ImageFilter get() = asSkiaImageFilter()
internal val org.jetbrains.skia.Shader.compose: Shader get() = this
