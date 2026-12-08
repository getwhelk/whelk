package app.whelk.ondevice

import android.content.Context
import app.whelk.core.ondevice.NoOnDeviceEngine
import app.whelk.core.ondevice.OnDeviceEngine

object OnDeviceEngineFactory {
    fun create(context: Context): OnDeviceEngine = NoOnDeviceEngine
}
