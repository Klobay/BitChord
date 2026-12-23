@file:Suppress("PackageDirectoryMismatch")

package androidx.compose.ui.text.font

import com.music.bitchord.phone.PhoneResources

/**
 * Android's `Font(resId, weight)`, from the same font files. Read when the text first asks for the
 * weight and let go of once Skia has it: the families name fifteen files of two megabytes, and a
 * window draws with four or five.
 */
fun Font(resId: Int, weight: FontWeight = FontWeight.Normal, style: FontStyle = FontStyle.Normal): Font =
    androidx.compose.ui.text.platform.Font(
        identity = "phone-font-$resId",
        getData = { PhoneResources.font(resId).declaring(weight.weight) },
        weight = weight,
        style = style,
    )

/**
 * This font file, saying it is as heavy as the family declares it to be. SF Pro's bold file calls
 * itself a 600, which Android goes by the declaration over; Skia goes by the file, finds it short
 * of the 700 asked for and thickens it by smearing.
 */
private fun ByteArray.declaring(weight: Int): ByteArray {
    fun u16(at: Int) = (this[at].toInt() and 0xff shl 8) or (this[at + 1].toInt() and 0xff)
    val record = (0 until u16(4)).map { 12 + it * 16 }
        .firstOrNull { String(this, it, 4, Charsets.US_ASCII) == "OS/2" } ?: return this
    val weightClass = (u16(record + 8) shl 16 or u16(record + 10)) + 4
    this[weightClass] = (weight shr 8).toByte()
    this[weightClass + 1] = weight.toByte()
    return this
}
