@file:Suppress("PackageDirectoryMismatch")

package coil3.request

import com.music.bitchord.data.canvas.SignatureInkTransformation

/** Never asked for — see [SignatureInkTransformation]. */
@Suppress("UNUSED_PARAMETER")
fun ImageRequest.Builder.transformations(transformation: SignatureInkTransformation): ImageRequest.Builder = this
