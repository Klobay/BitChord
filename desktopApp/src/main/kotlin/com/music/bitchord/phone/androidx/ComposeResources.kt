@file:Suppress("INVISIBLE_MEMBER", "PackageDirectoryMismatch")

package androidx.compose.ui.res

import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.graphics.painter.Painter
import androidx.compose.ui.graphics.vector.rememberVectorPainter
import androidx.compose.ui.platform.LocalDensity
import com.music.bitchord.desktop.DesktopStrings
import com.music.bitchord.phone.PhoneResources
import org.jetbrains.compose.resources.decodeToImageVector

// Compose for Android's resource lookups, under the names the phone's files import.

@Composable
fun stringResource(id: Int): String {
    val language by DesktopStrings.language.collectAsState()
    return remember(id, language) { PhoneResources.string(id) }
}

@Composable
fun stringResource(id: Int, vararg formatArgs: Any): String {
    // Read so that choosing another language redraws this.
    val language by DesktopStrings.language.collectAsState()
    return remember(id, language, formatArgs.toList()) { PhoneResources.string(id, *formatArgs) }
}

@Composable
fun pluralStringResource(id: Int, count: Int): String {
    val language by DesktopStrings.language.collectAsState()
    return remember(id, language, count) { PhoneResources.plural(id, count) }
}

@Composable
fun pluralStringResource(id: Int, count: Int, vararg formatArgs: Any): String {
    val language by DesktopStrings.language.collectAsState()
    return remember(id, language, count, formatArgs.toList()) { PhoneResources.plural(id, count, *formatArgs) }
}

@Composable
fun painterResource(id: Int): Painter {
    val density = LocalDensity.current
    return rememberVectorPainter(remember(id, density) { PhoneResources.drawable(id).decodeToImageVector(density) })
}
