package com.music.bitchord.phone

import androidx.compose.ui.graphics.Paint
import androidx.compose.ui.graphics.RenderEffect
import androidx.compose.ui.graphics.Shader
import androidx.compose.ui.graphics.asComposeShader
import androidx.compose.ui.graphics.skiaImageFilter
import androidx.compose.ui.graphics.skiaPaint
import org.jetbrains.skia.ImageFilter

// Compose's way to and from Skia changed names between the two versions this app builds with:
// Linux takes this one, Windows the older. See `skia-bridge` in build.gradle.kts.

internal val Paint.skia: org.jetbrains.skia.Paint get() = skiaPaint
internal val RenderEffect.skia: ImageFilter get() = skiaImageFilter
internal val org.jetbrains.skia.Shader.compose: Shader get() = asComposeShader()
