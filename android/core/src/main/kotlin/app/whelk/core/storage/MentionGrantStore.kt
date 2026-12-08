package app.whelk.core.storage

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import uniffi.whelk_record.MentionGrantRow
import java.util.UUID

data class MentionGrant(
    val id: String = UUID.randomUUID().toString(),
    val name: String,
    val token: String,
    val grantedAt: Long,
)

class MentionGrantStore(
    private val record: WhelkRecord,
) {
    private val store get() = record.store

    suspend fun grants(): List<MentionGrant> =
        withContext(Dispatchers.IO) {
            store.mentionGrants().map {
                MentionGrant(
                    id = it.id,
                    name = it.name,
                    token = it.token,
                    grantedAt = it.grantedAt,
                )
            }
        }

    suspend fun add(grant: MentionGrant) =
        withContext(Dispatchers.IO) {
            store.addMentionGrant(MentionGrantRow(grant.id, grant.name, grant.token, grant.grantedAt))
        }

    suspend fun remove(id: String) = withContext(Dispatchers.IO) { store.removeMentionGrant(id) }
}
