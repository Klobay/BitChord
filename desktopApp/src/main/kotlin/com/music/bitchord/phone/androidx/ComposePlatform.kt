@file:Suppress("PackageDirectoryMismatch")

package androidx.compose.ui.platform

import androidx.compose.runtime.staticCompositionLocalOf
import com.music.bitchord.phone.android.content.Context
import com.music.bitchord.phone.android.content.res.Configuration
import com.music.bitchord.phone.android.view.View

// The Android composition locals the phone's files read. There is one window and one context here,
// so none of them is ever provided.

val LocalContext = staticCompositionLocalOf<Context> { Context }

val LocalConfiguration = staticCompositionLocalOf { Configuration() }

val LocalView = staticCompositionLocalOf { View() }
