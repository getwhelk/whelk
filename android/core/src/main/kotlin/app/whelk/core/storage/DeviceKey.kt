package app.whelk.core.storage

import android.content.Context
import android.util.Base64
import javax.crypto.Cipher
import javax.crypto.spec.GCMParameterSpec

/**
 * The device's sealing seed, wrapped by the keystore key `DatabaseKey`
 * holds. **Recovery (RD-854):** when the keystore no longer opens the
 * stored ciphertext (the wrapping key was invalidated by a lock-screen
 * change on some devices, a restore to another device, or a factory
 * reset), the stale ciphertext is dropped and a fresh seed is minted.
 * Before this the function returned null for the life of the install and
 * sealing silently stopped. A new seed starts a new chain; the seals made
 * with the old one were unverifiable the moment the keystore lost the key,
 * so re-seeding loses nothing that was not already lost, and the record's
 * own log repair is what reads across the break.
 */
object DeviceKey {
    private const val PREFS = "whelk.device"
    private const val KEY_CIPHERTEXT = "device.ciphertext"
    private const val KEY_IV = "device.iv"
    private const val GCM_TAG_BITS = 128
    private const val SEED_BYTES = 32

    @Synchronized
    fun loadOrCreate(context: Context): ByteArray? =
        runCatching {
            val prefs = context.applicationContext.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
            val stored = prefs.getString(KEY_CIPHERTEXT, null)
            val storedIv = prefs.getString(KEY_IV, null)
            if (stored != null && storedIv != null) {
                val unwrapped =
                    runCatching {
                        unwrap(
                            Base64.decode(stored, Base64.NO_WRAP),
                            Base64.decode(storedIv, Base64.NO_WRAP),
                        )
                    }.getOrNull()
                if (unwrapped != null) return@runCatching unwrapped
                android.util.Log.w(
                    "whelk",
                    "the device sealing key no longer unwraps; the keystore lost the key that sealed it. Re-seeding.",
                )
                prefs
                    .edit()
                    .remove(KEY_CIPHERTEXT)
                    .remove(KEY_IV)
                    .commit()
            }

            val seed = ByteArray(SEED_BYTES).also { java.security.SecureRandom().nextBytes(it) }
            val cipher = Cipher.getInstance("AES/GCM/NoPadding")
            cipher.init(Cipher.ENCRYPT_MODE, DatabaseKey.wrappingKey())
            val ciphertext = cipher.doFinal(seed)
            prefs
                .edit()
                .putString(KEY_CIPHERTEXT, Base64.encodeToString(ciphertext, Base64.NO_WRAP))
                .putString(KEY_IV, Base64.encodeToString(cipher.iv, Base64.NO_WRAP))
                .commit()
            seed
        }.getOrNull()

    private fun unwrap(
        ciphertext: ByteArray,
        iv: ByteArray,
    ): ByteArray {
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.DECRYPT_MODE, DatabaseKey.wrappingKey(), GCMParameterSpec(GCM_TAG_BITS, iv))
        return cipher.doFinal(ciphertext)
    }
}
