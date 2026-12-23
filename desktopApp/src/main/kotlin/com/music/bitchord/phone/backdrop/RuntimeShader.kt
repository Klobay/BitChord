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

package com.music.bitchord.ui.components.backdrop

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shader
import com.music.bitchord.phone.compose
import org.jetbrains.skia.ImageFilter
import org.jetbrains.skia.RuntimeEffect
import org.jetbrains.skia.RuntimeShaderBuilder

// AGSL is SkSL under another name, so the shaders themselves are the phone's, unchanged.

fun RuntimeShader(shaderString: String): RuntimeShader =
    SkiaRuntimeShader(RuntimeShaderBuilder(RuntimeEffect.makeForShader(shaderString)))

fun RuntimeShader.asComposeShader(): Shader = (this as SkiaRuntimeShader).builder.makeShader().compose

/** The shader run over what a layer drew, which it reads through its [uniformShaderName] child. */
internal fun RuntimeShader.asImageFilter(uniformShaderName: String, input: ImageFilter?): ImageFilter =
    ImageFilter.makeRuntimeShader((this as SkiaRuntimeShader).builder, uniformShaderName, input)

internal class SkiaRuntimeShader(val builder: RuntimeShaderBuilder) : RuntimeShader {

    override fun setFloatUniform(name: String, value: Float) = builder.uniform(name, value)

    override fun setFloatUniform(name: String, value1: Float, value2: Float) =
        builder.uniform(name, value1, value2)

    override fun setFloatUniform(name: String, value1: Float, value2: Float, value3: Float) =
        builder.uniform(name, value1, value2, value3)

    override fun setFloatUniform(name: String, value1: Float, value2: Float, value3: Float, value4: Float) =
        builder.uniform(name, value1, value2, value3, value4)

    override fun setFloatUniform(name: String, values: FloatArray) = builder.uniform(name, values)

    override fun setIntUniform(name: String, value: Int) = builder.uniform(name, value)

    override fun setIntUniform(name: String, value1: Int, value2: Int) =
        builder.uniform(name, value1, value2)

    override fun setIntUniform(name: String, value1: Int, value2: Int, value3: Int) =
        builder.uniform(name, value1, value2, value3)

    override fun setIntUniform(name: String, value1: Int, value2: Int, value3: Int, value4: Int) =
        builder.uniform(name, value1, value2, value3, value4)

    override fun setIntUniform(name: String, values: IntArray) = when (values.size) {
        1 -> setIntUniform(name, values[0])
        2 -> setIntUniform(name, values[0], values[1])
        3 -> setIntUniform(name, values[0], values[1], values[2])
        else -> setIntUniform(name, values[0], values[1], values[2], values[3])
    }

    override fun setColorUniform(name: String, color: Color) =
        builder.uniform(name, color.red, color.green, color.blue, color.alpha)
}

interface RuntimeShader {

    fun setFloatUniform(name: String, value: Float)
    fun setFloatUniform(name: String, value1: Float, value2: Float)
    fun setFloatUniform(name: String, value1: Float, value2: Float, value3: Float)
    fun setFloatUniform(name: String, value1: Float, value2: Float, value3: Float, value4: Float)
    fun setFloatUniform(name: String, values: FloatArray)

    fun setIntUniform(name: String, value: Int)
    fun setIntUniform(name: String, value1: Int, value2: Int)
    fun setIntUniform(name: String, value1: Int, value2: Int, value3: Int)
    fun setIntUniform(name: String, value1: Int, value2: Int, value3: Int, value4: Int)
    fun setIntUniform(name: String, values: IntArray)

    fun setColorUniform(name: String, color: Color)
}
