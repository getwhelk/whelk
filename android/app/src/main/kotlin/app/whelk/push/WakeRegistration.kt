package app.whelk.push

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import app.whelk.R
import app.whelk.WhelkActivity
import app.whelk.core.adapter.HubPushClient
import app.whelk.core.event.WhelkJson
import app.whelk.core.storage.ServerConfig
import app.whelk.hubBearer
import app.whelk.whelk
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.launch
import kotlinx.serialization.Serializable

object WakeRegistration {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    fun confirmedHubs(
        context: Context,
        endpoint: String,
    ): Set<String> {
        val raw = prefs(context).getString(KEY_CONFIRMED, null) ?: return emptySet()
        val stored = runCatching { WhelkJson.decodeFromString<Confirmation>(raw) }.getOrNull()
        return if (stored?.endpoint == endpoint) stored.hubs.toSet() else emptySet()
    }

    internal fun recordConfirmed(
        context: Context,
        endpoint: String,
        hubs: Collection<String>,
    ) = synchronized(confirmationLock) {
        prefs(context)
            .edit()
            .putString(KEY_CONFIRMED, WhelkJson.encodeToString(Confirmation(endpoint, hubs.toList())))
            .apply()
    }

    private val confirmationLock = Any()

    fun everyHubConfirmed(
        context: Context,
        hubIds: List<String>,
    ): Boolean {
        val endpoint = UnifiedPush.endpoint(context) ?: return false
        return confirmedHubs(context, endpoint).containsAll(hubIds)
    }

    private fun forgetConfirmations(
        context: Context,
        endpoint: String,
    ) = synchronized(confirmationLock) {
        val stored =
            prefs(context).getString(KEY_CONFIRMED, null)?.let {
                runCatching { WhelkJson.decodeFromString<Confirmation>(it) }.getOrNull()
            }
        if (stored?.endpoint == endpoint) {
            prefs(context).edit().remove(KEY_CONFIRMED).apply()
        }
    }

    private fun prefs(context: Context) = context.applicationContext.getSharedPreferences(PREFS, Context.MODE_PRIVATE)

    @Serializable
    private data class Confirmation(
        val endpoint: String,
        val hubs: List<String>,
    )

    private const val PREFS = "whelk.push"
    private const val KEY_CONFIRMED = "confirmed"

    fun unregisterFromHubs(
        context: Context,
        endpoint: String,
        onFinished: () -> Unit = {},
    ) = forEachHub(context, onFinished, { forgetConfirmations(context, endpoint) }) { server, client, bearer ->
        client.unregisterEndpoint(server, endpoint, bearer)
    }

    private fun forEachHub(
        context: Context,
        onFinished: () -> Unit,
        onOutcome: () -> Unit = {},
        block: suspend (ServerConfig, HubPushClient, String?) -> Unit,
    ) {
        val container = context.applicationContext.whelk
        scope.launch {
            try {
                val client = HubPushClient()
                val hubs = container.servers.all().filter { it.kind.isAgentBackend }
                hubs
                    .map { server ->
                        async {
                            runCatching {
                                block(server, client, hubBearer(server.id, container.secrets, container.settings))
                            }
                        }
                    }.awaitAll()
                onOutcome()
            } finally {
                onFinished()
            }
        }
    }
}

object WakeNotification {
    private const val CHANNEL = "whelk.work"
    private const val ID = 1
    internal const val PLAIN_ID = ID
    private const val OPTIONS_SHOWN = 3
    const val EXTRA_OPEN_CONVERSATION = "app.whelk.OPEN_CONVERSATION"
    const val EXTRA_OPEN_WAITING = "app.whelk.OPEN_WAITING"

    // / The options that become buttons: the first three, in the server's order.
    internal fun <T> actionsShown(options: List<T>): List<T> = options.take(OPTIONS_SHOWN)

    private fun channel(context: Context): NotificationManager? {
        val manager = context.getSystemService(NotificationManager::class.java) ?: return null
        manager.createNotificationChannel(
            NotificationChannel(
                CHANNEL,
                context.getString(R.string.wake_channel_name),
                NotificationManager.IMPORTANCE_HIGH,
            ),
        )
        return manager
    }

    internal fun parkedId(conversationId: String): Int = 0x5000 + (conversationId.hashCode() and 0x0fff_ffff)

    fun showParked(
        context: Context,
        conversationId: String,
        sessionId: String,
        title: String,
        host: String?,
        request: app.whelk.core.event.PermissionRequest,
    ) {
        val manager = channel(context) ?: return
        val open =
            PendingIntent.getActivity(
                context,
                parkedId(conversationId),
                Intent(context, WhelkActivity::class.java)
                    .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP)
                    .putExtra(EXTRA_OPEN_WAITING, true),
                PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
            )
        val showQuestion = context.whelk.settings.alertQuestion.value
        val alertTitle =
            if (showQuestion && title.isNotBlank()) {
                title
            } else {
                context.getString(R.string.wake_title)
            }
        val alertBody =
            if (showQuestion && request.title.isNotBlank()) {
                request.title
            } else {
                context.getString(R.string.wake_body)
            }
        val builder =
            Notification
                .Builder(context, CHANNEL)
                .setSmallIcon(R.drawable.ic_launcher_foreground)
                .setContentTitle(alertTitle)
                .setContentText(alertBody)
                .setSubText(host)
                .setContentIntent(open)
                .setAutoCancel(true)
        actionsShown(request.options).forEachIndexed { index, option ->
            val answer =
                PendingIntent.getBroadcast(
                    context,
                    parkedId(conversationId) * OPTIONS_SHOWN + index + 1,
                    Intent(context, WakeAnswerReceiver::class.java)
                        .setAction(WakeAnswerReceiver.ACTION)
                        .putExtra(WakeAnswerReceiver.EXTRA_CONVERSATION, conversationId)
                        .putExtra(WakeAnswerReceiver.EXTRA_SESSION, sessionId)
                        .putExtra(WakeAnswerReceiver.EXTRA_REQUEST, request.requestId)
                        .putExtra(WakeAnswerReceiver.EXTRA_OPTION, option.id),
                    PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
                )
            @Suppress("DEPRECATION")
            builder.addAction(Notification.Action.Builder(null, option.label, answer).build())
        }
        runCatching { manager.notify(parkedId(conversationId), builder.build()) }
    }

    fun cancelParked(
        context: Context,
        conversationId: String,
    ) {
        val manager = context.getSystemService(NotificationManager::class.java) ?: return
        runCatching { manager.cancel(parkedId(conversationId)) }
    }

    // / The content-free wake with nothing parked yet: the app will read the
    // / record and replace this with the question itself.
    fun show(context: Context) {
        val manager = channel(context) ?: return

        val open =
            PendingIntent.getActivity(
                context,
                0,
                Intent(context, WhelkActivity::class.java)
                    .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP)
                    .putExtra(EXTRA_OPEN_WAITING, true),
                PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
            )

        val notification =
            Notification
                .Builder(context, CHANNEL)
                .setSmallIcon(R.drawable.ic_launcher_foreground)
                .setContentTitle(context.getString(R.string.wake_title))
                .setContentText(context.getString(R.string.wake_body))
                .setContentIntent(open)
                .setAutoCancel(true)
                .build()

        runCatching { manager.notify(ID, notification) }
    }
}
