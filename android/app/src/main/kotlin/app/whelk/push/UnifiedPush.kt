package app.whelk.push

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import app.whelk.whelk
import kotlinx.coroutines.launch
import uniffi.whelk_core.SessionMode

object UnifiedPush {
    const val ACTION_NEW_ENDPOINT = "org.unifiedpush.android.connector.NEW_ENDPOINT"
    const val ACTION_UNREGISTERED = "org.unifiedpush.android.connector.UNREGISTERED"
    const val ACTION_MESSAGE = "org.unifiedpush.android.connector.MESSAGE"
    const val ACTION_REGISTRATION_FAILED = "org.unifiedpush.android.connector.REGISTRATION_FAILED"

    private const val ACTION_REGISTER = "org.unifiedpush.android.distributor.REGISTER"
    private const val ACTION_UNREGISTER = "org.unifiedpush.android.distributor.UNREGISTER"
    private const val EXTRA_APPLICATION = "application"
    internal const val EXTRA_TOKEN = "token"

    private const val KEY_INSTANCE = "instance"

    internal fun instance(context: Context): String {
        val prefs = prefs(context)
        prefs.getString(KEY_INSTANCE, null)?.let { return it }
        val minted =
            java.util.UUID
                .randomUUID()
                .toString()
        prefs.edit().putString(KEY_INSTANCE, minted).apply()
        return minted
    }

    private const val PREFS = "whelk.push"
    private const val KEY_ENDPOINT = "endpoint"
    private const val KEY_DISTRIBUTOR = "distributor"

    fun distributors(context: Context): List<String> {
        val intent = Intent(ACTION_REGISTER)
        return context.packageManager
            .queryBroadcastReceivers(intent, 0)
            .mapNotNull { it.activityInfo?.packageName }
            .distinct()
    }

    fun endpoint(context: Context): String? = prefs(context).getString(KEY_ENDPOINT, null)

    fun savedDistributor(context: Context): String? = prefs(context).getString(KEY_DISTRIBUTOR, null)

    fun register(
        context: Context,
        distributor: String,
    ) {
        prefs(context).edit().putString(KEY_DISTRIBUTOR, distributor).apply()
        val intent =
            Intent(ACTION_REGISTER).apply {
                `package` = distributor
                putExtra(EXTRA_APPLICATION, context.packageName)
                putExtra(EXTRA_TOKEN, instance(context))
            }
        context.sendBroadcast(intent)
    }

    fun unregister(context: Context) {
        val distributor = savedDistributor(context) ?: return
        val intent =
            Intent(ACTION_UNREGISTER).apply {
                `package` = distributor
                putExtra(EXTRA_TOKEN, instance(context))
            }
        context.sendBroadcast(intent)
        prefs(context)
            .edit()
            .remove(KEY_ENDPOINT)
            .remove(KEY_DISTRIBUTOR)
            .apply()
    }

    internal fun forget(context: Context) {
        prefs(context)
            .edit()
            .remove(KEY_ENDPOINT)
            .remove(KEY_DISTRIBUTOR)
            .apply()
    }

    internal fun storeEndpoint(
        context: Context,
        endpoint: String?,
    ) {
        val editor = prefs(context).edit()
        if (endpoint.isNullOrBlank()) editor.remove(KEY_ENDPOINT) else editor.putString(KEY_ENDPOINT, endpoint)
        editor.apply()
    }

    private fun prefs(context: Context) = context.applicationContext.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
}

class UnifiedPushReceiver : BroadcastReceiver() {
    override fun onReceive(
        context: Context,
        intent: Intent,
    ) {
        if (intent.getStringExtra(UnifiedPush.EXTRA_TOKEN) != UnifiedPush.instance(context)) return

        when (intent.action) {
            UnifiedPush.ACTION_NEW_ENDPOINT -> {
                val endpoint = intent.getStringExtra("endpoint") ?: return
                val stale = UnifiedPush.endpoint(context)?.takeIf { it != endpoint }
                val pending = if (stale != null) goAsync() else null
                UnifiedPush.storeEndpoint(context, endpoint)
                stale?.let { WakeRegistration.unregisterFromHubs(context, it) { pending?.finish() } }
                WakeReconcileWorker.enqueue(context)
            }

            UnifiedPush.ACTION_UNREGISTERED -> {
                val endpoint = UnifiedPush.endpoint(context)
                UnifiedPush.storeEndpoint(context, null)
                if (endpoint == null) return
                val pending = goAsync()
                WakeRegistration.unregisterFromHubs(context, endpoint) { pending.finish() }
            }

            UnifiedPush.ACTION_REGISTRATION_FAILED -> {
                UnifiedPush.forget(context)
            }

            UnifiedPush.ACTION_MESSAGE -> {
                // The push carries nothing. Attach to every armed session so
                // the parked question reaches the record, and post the plain
                // wake only when no conversation is armed at all.
                val pending = goAsync()
                val container = context.whelk
                container.tails.attachAll()
                kotlinx.coroutines.CoroutineScope(kotlinx.coroutines.Dispatchers.IO).launch {
                    try {
                        val armed = container.conversations.all().any { it.mode == SessionMode.WORK }
                        if (!armed) WakeNotification.show(context)
                    } finally {
                        pending.finish()
                    }
                }
            }

            else -> Unit
        }
    }
}
