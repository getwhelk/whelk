package app.whelk.net

import android.content.Context
import android.content.Intent
import android.net.VpnService

object OverlayConsent {
    fun intentIfWanted(context: Context): Intent? = VpnService.prepare(context.applicationContext)

    fun isGranted(context: Context): Boolean = intentIfWanted(context) == null
}
