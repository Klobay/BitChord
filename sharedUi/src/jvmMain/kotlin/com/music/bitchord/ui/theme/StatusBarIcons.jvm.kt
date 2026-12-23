package com.music.bitchord.ui.theme

import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.runtime.Composable
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.ui.unit.dp

/**
 * How much of the window's top its own caption takes: the strip with the minimise, maximise and
 * close buttons, which this app draws itself on Windows and macOS. The phone's pages keep clear of
 * it the way they keep clear of the status bar.
 */
val LocalCaptionHeight = compositionLocalOf { 0.dp }

// A desktop window has no status bar to tint.
@Composable
actual fun StatusBarIcons(dark: Boolean) = Unit

// Nor one to hide.
@Composable
actual fun HideStatusBar(hidden: Boolean) = Unit

@Composable
actual fun HideSystemBars(hidden: Boolean) = Unit

@Composable
actual fun stableStatusBarInsets(): WindowInsets = WindowInsets(top = LocalCaptionHeight.current)
