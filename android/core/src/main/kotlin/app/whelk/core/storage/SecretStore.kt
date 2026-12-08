package app.whelk.core.storage

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

interface SecretStore {
    fun apiKey(serverId: String): String?

    fun seatLeaseToken(): String?

    fun setSeatLeaseToken(token: String?): Boolean

    fun orgLicenseToken(): String?

    fun setOrgLicenseToken(token: String?): Boolean

    fun seatDeviceKey(): String? = null

    fun setSeatDeviceKey(key: String?): Boolean = false

    fun setApiKey(
        serverId: String,
        key: String,
    )

    fun clearApiKey(serverId: String)

    fun secret(account: String): String?

    fun setSecret(
        account: String,
        value: String?,
    )
}

class KeystoreSecretStore(
    context: Context,
) : SecretStore {
    private val prefs =
        context.applicationContext.getSharedPreferences(PREFS, Context.MODE_PRIVATE)

    init {
        if (prefs.contains(LEGACY_LICENSE_CIPHER) || prefs.contains(LEGACY_LICENSE_IV)) {
            prefs
                .edit()
                .remove(LEGACY_LICENSE_CIPHER)
                .remove(LEGACY_LICENSE_IV)
                .apply()
        }
        if (prefs.contains(LEGACY_ORG_LICENSE_CIPHER) || prefs.contains(LEGACY_ORG_LICENSE_IV)) {
            val editor = prefs.edit()
            if (!prefs.contains(ORG_LICENSE_CIPHER)) {
                prefs.getString(LEGACY_ORG_LICENSE_CIPHER, null)?.let {
                    editor.putString(ORG_LICENSE_CIPHER, it)
                }
                prefs.getString(LEGACY_ORG_LICENSE_IV, null)?.let {
                    editor.putString(ORG_LICENSE_IV, it)
                }
            }
            editor
                .remove(LEGACY_ORG_LICENSE_CIPHER)
                .remove(LEGACY_ORG_LICENSE_IV)
                .apply()
        }
    }

    override fun apiKey(serverId: String): String? {
        val ciphertext = prefs.getString(cipherKey(serverId), null) ?: return null
        val iv = prefs.getString(ivKey(serverId), null) ?: return null
        return runCatching {
            val cipher = Cipher.getInstance(TRANSFORMATION)
            cipher.init(
                Cipher.DECRYPT_MODE,
                wrappingKey(),
                GCMParameterSpec(GCM_TAG_BITS, Base64.decode(iv, Base64.NO_WRAP)),
            )
            cipher.doFinal(Base64.decode(ciphertext, Base64.NO_WRAP)).decodeToString()
        }.getOrNull()
    }

    override fun setApiKey(
        serverId: String,
        key: String,
    ) {
        if (key.isEmpty()) return clearApiKey(serverId)
        val cipher = Cipher.getInstance(TRANSFORMATION)
        cipher.init(Cipher.ENCRYPT_MODE, wrappingKey())
        val ciphertext = cipher.doFinal(key.encodeToByteArray())
        prefs
            .edit()
            .putString(cipherKey(serverId), Base64.encodeToString(ciphertext, Base64.NO_WRAP))
            .putString(ivKey(serverId), Base64.encodeToString(cipher.iv, Base64.NO_WRAP))
            .apply()
    }

    override fun secret(account: String): String? = apiKey(account)

    override fun setSecret(
        account: String,
        value: String?,
    ) {
        if (value == null) clearApiKey(account) else setApiKey(account, value)
    }

    override fun clearApiKey(serverId: String) {
        prefs
            .edit()
            .remove(cipherKey(serverId))
            .remove(ivKey(serverId))
            .apply()
    }

    override fun seatLeaseToken(): String? = secret(SEAT_LEASE_CIPHER, SEAT_LEASE_IV)

    override fun setSeatLeaseToken(token: String?): Boolean = storeSecret(SEAT_LEASE_CIPHER, SEAT_LEASE_IV, token)

    override fun orgLicenseToken(): String? = secret(ORG_LICENSE_CIPHER, ORG_LICENSE_IV)

    override fun setOrgLicenseToken(token: String?): Boolean = storeSecret(ORG_LICENSE_CIPHER, ORG_LICENSE_IV, token)

    override fun seatDeviceKey(): String? = secret(SEAT_DEVICE_CIPHER, SEAT_DEVICE_IV)

    override fun setSeatDeviceKey(key: String?): Boolean = storeSecret(SEAT_DEVICE_CIPHER, SEAT_DEVICE_IV, key)

    private fun storeSecret(
        cipherName: String,
        ivName: String,
        token: String?,
    ): Boolean {
        val trimmed = token?.trim()
        if (trimmed.isNullOrEmpty()) {
            prefs
                .edit()
                .remove(cipherName)
                .remove(ivName)
                .apply()
            return true
        }
        return runCatching { putSecret(cipherName, ivName, trimmed) }.isSuccess
    }

    private fun secret(
        cipherName: String,
        ivName: String,
    ): String? {
        val ciphertext = prefs.getString(cipherName, null) ?: return null
        val iv = prefs.getString(ivName, null) ?: return null
        return runCatching {
            val cipher = Cipher.getInstance(TRANSFORMATION)
            cipher.init(
                Cipher.DECRYPT_MODE,
                wrappingKey(),
                GCMParameterSpec(GCM_TAG_BITS, Base64.decode(iv, Base64.NO_WRAP)),
            )
            cipher.doFinal(Base64.decode(ciphertext, Base64.NO_WRAP)).decodeToString()
        }.getOrNull()
    }

    private fun putSecret(
        cipherName: String,
        ivName: String,
        value: String,
    ) {
        val cipher = Cipher.getInstance(TRANSFORMATION)
        cipher.init(Cipher.ENCRYPT_MODE, wrappingKey())
        val ciphertext = cipher.doFinal(value.encodeToByteArray())
        prefs
            .edit()
            .putString(cipherName, Base64.encodeToString(ciphertext, Base64.NO_WRAP))
            .putString(ivName, Base64.encodeToString(cipher.iv, Base64.NO_WRAP))
            .apply()
    }

    private fun wrappingKey(): SecretKey {
        val keystore = KeyStore.getInstance(KEYSTORE).apply { load(null) }
        (keystore.getEntry(ALIAS, null) as? KeyStore.SecretKeyEntry)?.let { return it.secretKey }
        val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, KEYSTORE)
        generator.init(
            KeyGenParameterSpec
                .Builder(
                    ALIAS,
                    KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT,
                ).setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256)
                .build(),
        )
        return generator.generateKey()
    }

    private fun cipherKey(serverId: String) = "server.$serverId.key"

    private fun ivKey(serverId: String) = "server.$serverId.iv"

    private companion object {
        const val KEYSTORE = "AndroidKeyStore"
        const val ALIAS = "whelk.secrets.wrapping-key"
        const val PREFS = "whelk.secrets"
        const val TRANSFORMATION = "AES/GCM/NoPadding"
        const val GCM_TAG_BITS = 128

        const val SEAT_LEASE_CIPHER = "seat.lease.token"
        const val SEAT_LEASE_IV = "seat.lease.iv"
        const val ORG_LICENSE_CIPHER = "seat.license.token"
        const val ORG_LICENSE_IV = "seat.license.iv"
        const val SEAT_DEVICE_CIPHER = "seat.deviceKey.token"
        const val SEAT_DEVICE_IV = "seat.deviceKey.iv"
        const val LEGACY_ORG_LICENSE_CIPHER = "seat.orgLicense.token"
        const val LEGACY_ORG_LICENSE_IV = "seat.orgLicense.iv"

        const val LEGACY_LICENSE_CIPHER = "license.token"
        const val LEGACY_LICENSE_IV = "license.iv"
    }
}

class InMemorySecretStore : SecretStore {
    private val keys = mutableMapOf<String, String>()

    override fun apiKey(serverId: String) = keys[serverId]

    override fun setApiKey(
        serverId: String,
        key: String,
    ) {
        keys[serverId] = key
    }

    override fun clearApiKey(serverId: String) {
        keys.remove(serverId)
    }

    override fun secret(account: String): String? = keys[account]

    override fun setSecret(
        account: String,
        value: String?,
    ) {
        if (value == null) keys.remove(account) else keys[account] = value
    }

    override fun seatLeaseToken(): String? = seatLease

    override fun setSeatLeaseToken(token: String?): Boolean {
        val trimmed = token?.trim()
        seatLease = if (trimmed.isNullOrEmpty()) null else trimmed
        return true
    }

    override fun orgLicenseToken(): String? = orgLicense

    override fun setOrgLicenseToken(token: String?): Boolean {
        val trimmed = token?.trim()
        orgLicense = if (trimmed.isNullOrEmpty()) null else trimmed
        return true
    }

    override fun seatDeviceKey(): String? = seatDevice

    override fun setSeatDeviceKey(key: String?): Boolean {
        val trimmed = key?.trim()
        seatDevice = if (trimmed.isNullOrEmpty()) null else trimmed
        return true
    }

    private var seatLease: String? = null
    private var orgLicense: String? = null
    private var seatDevice: String? = null
}
