@file:Suppress("PackageDirectoryMismatch")

package com.music.bitchord.phone.android.view

/** There is no Android view under this window, which is what "in edit mode" tells the phone's code. */
class View {
    val isInEditMode: Boolean get() = true
    val parent: Any? get() = null
}

/** The player rises inside the one window here, so it has none of its own to configure. */
class Window {
    @Suppress("UNUSED_PARAMETER")
    fun setDimAmount(amount: Float) = Unit

    val attributes = Attributes()

    @Suppress("UNUSED_PARAMETER")
    fun setWindowAnimations(animations: Int) = Unit

    @Suppress("UNUSED_PARAMETER")
    fun addFlags(flags: Int) = Unit

    @Suppress("UNUSED_PARAMETER")
    fun clearFlags(flags: Int) = Unit

    class Attributes {
        val windowAnimations = 0
    }
}

class WindowManager private constructor() {
    object LayoutParams {
        const val FLAG_NOT_TOUCHABLE = 0x10
    }
}
