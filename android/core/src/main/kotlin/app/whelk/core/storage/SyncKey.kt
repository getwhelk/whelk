package app.whelk.core.storage

import android.content.Context
import android.util.Base64
import javax.crypto.Cipher
import javax.crypto.spec.GCMParameterSpec

object SyncKey {
    private const val PREFS = "whelk.sync.key"
    private const val KEY_CIPHERTEXT = "sync.ciphertext"
    private const val KEY_IV = "sync.iv"
    private const val GCM_TAG_BITS = 128
    private const val KEY_BYTES = 32

    @Synchronized
    fun load(context: Context): ByteArray? =
        runCatching {
            val prefs = context.applicationContext.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
            val stored = prefs.getString(KEY_CIPHERTEXT, null) ?: return@runCatching null
            val storedIv = prefs.getString(KEY_IV, null) ?: return@runCatching null
            unwrap(
                Base64.decode(stored, Base64.NO_WRAP),
                Base64.decode(storedIv, Base64.NO_WRAP),
            )
        }.getOrNull()

    @Synchronized
    fun mint(context: Context): ByteArray {
        val key = ByteArray(KEY_BYTES).also { java.security.SecureRandom().nextBytes(it) }
        save(context, key)
        return key
    }

    @Synchronized
    fun save(
        context: Context,
        key: ByteArray,
    ) {
        val prefs = context.applicationContext.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.ENCRYPT_MODE, DatabaseKey.wrappingKey())
        val ciphertext = cipher.doFinal(key)
        prefs
            .edit()
            .putString(KEY_CIPHERTEXT, Base64.encodeToString(ciphertext, Base64.NO_WRAP))
            .putString(KEY_IV, Base64.encodeToString(cipher.iv, Base64.NO_WRAP))
            .commit()
    }

    @Synchronized
    fun forget(context: Context) {
        context.applicationContext
            .getSharedPreferences(PREFS, Context.MODE_PRIVATE)
            .edit()
            .remove(KEY_CIPHERTEXT)
            .remove(KEY_IV)
            .commit()
    }

    private fun unwrap(
        ciphertext: ByteArray,
        iv: ByteArray,
    ): ByteArray {
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.DECRYPT_MODE, DatabaseKey.wrappingKey(), GCMParameterSpec(GCM_TAG_BITS, iv))
        return cipher.doFinal(ciphertext)
    }
}
