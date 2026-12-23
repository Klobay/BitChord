@file:Suppress("PackageDirectoryMismatch")

package com.music.bitchord.playback

import com.music.bitchord.phone.android.content.Context
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow

/** Every route out of this app goes through its own mixer, so the equalizer always has a say. */
class AudioOutputStatus private constructor(val dspAvailable: Boolean) {
    companion object {
        val current: StateFlow<AudioOutputStatus> = MutableStateFlow(AudioOutputStatus(dspAvailable = true))
    }
}
