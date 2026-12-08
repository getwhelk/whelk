package app.whelk.net

import app.whelk.core.storage.SecretStore
import uniffi.whelk_core.OverlayInvite
import uniffi.whelk_core.overlayEncodeKey
import uniffi.whelk_core.overlayInviteDecode
import uniffi.whelk_core.overlayInviteEncode
import uniffi.whelk_core.overlayInviteStorageKey
import java.security.SecureRandom
import java.util.UUID

class OverlayKeys(
    private val secrets: SecretStore,
) {
    fun privateKey(): String {
        secrets.secret(KEY_ACCOUNT)?.takeIf { it.isNotBlank() }?.let { return it }
        val minted = mint()
        secrets.setSecret(KEY_ACCOUNT, minted)
        return minted
    }

    fun deviceId(): String {
        secrets.secret(DEVICE_ACCOUNT)?.takeIf { it.isNotBlank() }?.let { return it }
        val minted = UUID.randomUUID().toString()
        secrets.setSecret(DEVICE_ACCOUNT, minted)
        return minted
    }

    fun remember(address: String) = secrets.setSecret(ADDRESS_ACCOUNT, address)

    fun address(): String = secrets.secret(ADDRESS_ACCOUNT).orEmpty()

    fun keepInvite(invite: OverlayInvite) = secrets.setSecret(overlayInviteStorageKey(), overlayInviteEncode(invite))

    fun invite(): OverlayInvite? = secrets.secret(overlayInviteStorageKey())?.let { overlayInviteDecode(it) }

    fun forget() {
        secrets.setSecret(KEY_ACCOUNT, null)
        secrets.setSecret(ADDRESS_ACCOUNT, null)
        secrets.setSecret(overlayInviteStorageKey(), null)
    }

    private fun mint(): String {
        val bytes = ByteArray(32)
        SecureRandom().nextBytes(bytes)
        return overlayEncodeKey(bytes)
    }

    private companion object {
        const val KEY_ACCOUNT = "whelk.overlay.key"
        const val DEVICE_ACCOUNT = "whelk.overlay.device"
        const val ADDRESS_ACCOUNT = "whelk.overlay.address"
    }
}
