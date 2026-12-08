package app.whelk.core.security

import android.content.Context
import app.whelk.core.R
import uniffi.whelk_core.ServerExposure

val ServerExposure.isRisky: Boolean
    get() = this == ServerExposure.EXPOSED || this == ServerExposure.AMBIGUOUS_HOST

fun ServerExposure.warning(context: Context): String? =
    when (this) {
        ServerExposure.EXPOSED -> context.getString(R.string.exposure_cleartext_public)
        ServerExposure.AMBIGUOUS_HOST -> context.getString(R.string.exposure_ambiguous_host)
        ServerExposure.TUNNELED -> context.getString(R.string.exposure_tunneled)
        ServerExposure.LOOPBACK, ServerExposure.PRIVATE_NETWORK, ServerExposure.ENCRYPTED -> null
    }
