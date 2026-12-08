package app.whelk.push

import android.content.Context
import androidx.work.BackoffPolicy
import androidx.work.Constraints
import androidx.work.CoroutineWorker
import androidx.work.ExistingWorkPolicy
import androidx.work.NetworkType
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.WorkerParameters
import app.whelk.core.adapter.AdapterError
import app.whelk.core.adapter.AdapterException
import app.whelk.core.adapter.HubPushClient
import app.whelk.hubBearer
import app.whelk.whelk
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.coroutineScope
import java.util.concurrent.TimeUnit

class WakeReconcileWorker(
    context: Context,
    parameters: WorkerParameters,
) : CoroutineWorker(context, parameters) {
    override suspend fun doWork(): Result {
        val context = applicationContext
        val endpoint = UnifiedPush.endpoint(context) ?: return Result.success()
        val hubs =
            context.whelk.servers
                .all()
                .filter { it.kind.isAgentBackend }
        if (hubs.isEmpty()) return Result.success()

        val client = HubPushClient()
        val outcomes =
            coroutineScope {
                hubs
                    .map { server ->
                        async { server.id to register(client, server, endpoint) }
                    }.awaitAll()
            }

        val current = UnifiedPush.endpoint(context)
        if (current != endpoint) return if (current == null) Result.success() else Result.retry()

        val known = hubs.map { it.id }.toSet()
        val added =
            context.whelk.servers
                .all()
                .any { it.kind.isAgentBackend && it.id !in known }
        if (added) return Result.retry()

        WakeRegistration.recordConfirmed(
            context,
            endpoint,
            outcomes.filter { it.second == Outcome.ACCEPTED }.map { it.first },
        )

        return when (verdictFor(outcomes.map { it.second }, runAttemptCount)) {
            Verdict.DONE -> Result.success()
            Verdict.RETRY -> Result.retry()
            Verdict.GIVE_UP -> Result.failure()
        }
    }

    internal enum class Outcome { ACCEPTED, REFUSED, UNREACHABLE }

    internal enum class Verdict { DONE, RETRY, GIVE_UP }

    private suspend fun register(
        client: HubPushClient,
        server: app.whelk.core.storage.ServerConfig,
        endpoint: String,
    ): Outcome =
        runCatching {
            val whelk = applicationContext.whelk
            client.registerEndpoint(server, endpoint, hubBearer(server.id, whelk.secrets, whelk.settings))
        }.fold({ Outcome.ACCEPTED }) { failure ->
            val status = ((failure as? AdapterException)?.error as? AdapterError.Http)?.status
            if (status != null && status in 400..499) Outcome.REFUSED else Outcome.UNREACHABLE
        }

    companion object {
        private const val WORK_NAME = "whelk.wake.reconcile"

        fun enqueue(context: Context) {
            val request =
                OneTimeWorkRequestBuilder<WakeReconcileWorker>()
                    .setConstraints(
                        Constraints
                            .Builder()
                            .setRequiredNetworkType(NetworkType.CONNECTED)
                            .build(),
                    ).setBackoffCriteria(BackoffPolicy.EXPONENTIAL, 30, TimeUnit.SECONDS)
                    .build()
            WorkManager
                .getInstance(context.applicationContext)
                .enqueueUniqueWork(WORK_NAME, ExistingWorkPolicy.KEEP, request)
        }

        internal fun verdictFor(
            outcomes: List<Outcome>,
            attempt: Int,
        ): Verdict =
            when {
                outcomes.all { it == Outcome.ACCEPTED } -> Verdict.DONE
                outcomes.any { it == Outcome.UNREACHABLE } && attempt < MAX_ATTEMPTS -> Verdict.RETRY
                else -> Verdict.GIVE_UP
            }

        fun cancel(context: Context) {
            WorkManager.getInstance(context.applicationContext).cancelUniqueWork(WORK_NAME)
        }

        internal const val MAX_ATTEMPTS = 8
    }
}
