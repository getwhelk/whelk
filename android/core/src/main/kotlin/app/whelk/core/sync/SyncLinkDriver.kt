package app.whelk.core.sync

import app.whelk.core.adapter.SyncClient
import app.whelk.core.storage.ServerConfig
import kotlinx.coroutines.delay
import uniffi.whelk_core.SyncLink
import uniffi.whelk_core.SyncLinkRole
import uniffi.whelk_core.syncLinkNew
import uniffi.whelk_core.SyncLinkException as CoreLinkException

class SyncLinkFailure(
    val reason: Reason,
) : Exception() {
    enum class Reason {
        CRYPTO,
        OUT_OF_ORDER,
        TIMED_OUT,
    }
}

class SyncLinkDriver(
    private val client: SyncClient,
    private val server: ServerConfig,
) {
    class Holder internal constructor(
        internal val link: SyncLink,
        val id: String,
    ) : AutoCloseable {
        override fun close() = link.close()
    }

    class Joiner internal constructor(
        internal val link: SyncLink,
        val id: String,
    ) : AutoCloseable {
        override fun close() = link.close()
    }

    suspend fun holderOffer(): Holder {
        val link = syncLinkNew(SyncLinkRole.HOLDER) ?: throw SyncLinkFailure(SyncLinkFailure.Reason.CRYPTO)
        val id = client.createLink(server)
        return Holder(link, id)
    }

    suspend fun holderCode(holder: Holder): String {
        val commitment = waitForSlot(holder.id, COMMITMENT)
        val public = step { holder.link.publicKey() }
        client.putSlot(server, holder.id, HOLDER, public)
        val joinerPublic = waitForSlot(holder.id, JOINER)
        return step { holder.link.acceptJoiner(joinerPublic, commitment) }
    }

    suspend fun holderDeliver(
        holder: Holder,
        syncKey: ByteArray,
    ) {
        val wrapped = step { holder.link.wrap(syncKey) }
        client.putSlot(server, holder.id, WRAPPED, wrapped)
    }

    suspend fun joinerBegin(id: String): Joiner {
        val link = syncLinkNew(SyncLinkRole.JOINER) ?: throw SyncLinkFailure(SyncLinkFailure.Reason.CRYPTO)
        val commitment = step { link.commitment() }
        client.putSlot(server, id, COMMITMENT, commitment)
        return Joiner(link, id)
    }

    suspend fun joinerCode(joiner: Joiner): String {
        val holderPublic = waitForSlot(joiner.id, HOLDER)
        val code = step { joiner.link.acceptHolder(holderPublic) }
        val public = step { joiner.link.publicKey() }
        client.putSlot(server, joiner.id, JOINER, public)
        return code
    }

    suspend fun joinerReceive(joiner: Joiner): ByteArray {
        val wrapped = waitForSlot(joiner.id, WRAPPED)
        return step { joiner.link.unwrap(wrapped) }
    }

    private inline fun <T> step(body: () -> T): T =
        try {
            body()
        } catch (fault: CoreLinkException) {
            throw SyncLinkFailure(
                when (fault) {
                    is CoreLinkException.WrongRole, is CoreLinkException.WrongStep ->
                        SyncLinkFailure.Reason.OUT_OF_ORDER
                    else -> SyncLinkFailure.Reason.CRYPTO
                },
            )
        }

    private suspend fun waitForSlot(
        link: String,
        slot: String,
    ): ByteArray {
        val deadline = System.nanoTime() + TIMEOUT_NANOS
        while (true) {
            client.getSlot(server, link, slot)?.let { return it }
            if (System.nanoTime() >= deadline) throw SyncLinkFailure(SyncLinkFailure.Reason.TIMED_OUT)
            delay(POLL_MILLIS)
        }
    }

    private companion object {
        const val COMMITMENT = "commitment"
        const val HOLDER = "holder"
        const val JOINER = "joiner"
        const val WRAPPED = "wrapped"
        const val POLL_MILLIS = 400L
        const val TIMEOUT_NANOS = 120_000_000_000L
    }
}
