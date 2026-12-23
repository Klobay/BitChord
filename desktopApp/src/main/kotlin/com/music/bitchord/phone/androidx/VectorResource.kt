@file:Suppress("INVISIBLE_MEMBER", "PackageDirectoryMismatch")

package androidx.compose.ui.res

import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalDensity
import com.music.bitchord.phone.PhoneResources
import org.jetbrains.compose.resources.decodeToImageVector

@Composable
fun ImageVector.Companion.vectorResource(id: Int): ImageVector {
    val density = LocalDensity.current
    return remember(id, density) { PhoneResources.drawable(id).decodeToImageVector(density) }
}
