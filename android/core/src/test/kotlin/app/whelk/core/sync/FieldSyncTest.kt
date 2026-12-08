package app.whelk.core.sync

import app.whelk.core.adapter.SyncClient
import app.whelk.core.storage.Preset
import app.whelk.core.storage.SecretStore
import app.whelk.core.storage.ServerConfig
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import uniffi.whelk_core.FieldWrite
import uniffi.whelk_core.decodeFieldWrite
import uniffi.whelk_core.syncSpaceId

class FieldSyncTest {
    private val secrets =
        object : SecretStore {
            override fun apiKey(serverId: String): String? = "tok"

            override fun seatLeaseToken(): String? = null

            override fun setSeatLeaseToken(token: String?): Boolean = false

            override fun orgLicenseToken(): String? = null

            override fun setOrgLicenseToken(token: String?): Boolean = false

            override fun setApiKey(
                serverId: String,
                key: String,
            ) = Unit

            override fun clearApiKey(serverId: String) = Unit

            override fun secret(account: String): String? = null

            override fun setSecret(
                account: String,
                value: String?,
            ) = Unit
        }

    private class MapSettings : SyncedSettings {
        val values = mutableMapOf<String, String>()

        override fun syncedValue(key: String): String? = values[key]

        override fun applySynced(
            key: String,
            value: String,
        ) {
            values[key] = value
        }
    }

    private class MapPresets : SyncedPresets {
        val rows = mutableMapOf<String, Preset>()

        override suspend fun presets(): List<Preset> = rows.values.toList()

        override suspend fun preset(id: String): Preset? = rows[id]

        override suspend fun save(preset: Preset) {
            rows[preset.id] = preset
        }

        override suspend fun delete(id: String) {
            rows.remove(id)
        }
    }

    private class MapMarkers : SyncMarkers {
        private val values = mutableMapOf<String, String>()

        override suspend fun get(key: String): String? = values[key]

        override suspend fun put(
            key: String,
            value: String,
        ) {
            values[key] = value
        }
    }

    private class MapTitles : SyncedTitles {
        val rows = mutableMapOf<String, String>()

        override suspend fun titles(): List<uniffi.whelk_core.SyncedTitle> =
            rows.map { uniffi.whelk_core.SyncedTitle(conversationId = it.key, title = it.value) }

        override suspend fun applyTitle(
            conversationId: String,
            title: String,
        ) {
            rows[conversationId] = title
        }
    }

    private class Device(
        val id: String,
    ) {
        val settings = MapSettings()
        val presets = MapPresets()
        val titles = MapTitles()
        val fields = FieldSync(presets, settings, MapMarkers(), titles)
        var cursor = 0L
    }

    private suspend fun sync(
        device: Device,
        engine: SyncEngine,
        server: ServerConfig,
        key: ByteArray,
    ) {
        device.fields.note(device.id)
        device.fields.push(engine, server, key, device.id, syncSpaceId(key)!!)
        val (segments, next) = engine.pull(server, key, device.cursor)
        val writes: List<FieldWrite> =
            segments
                .filter { FieldSync.isFieldSegment(it) }
                .mapNotNull { decodeFieldWrite(it.plaintext, it.device, it.seq.toULong()) }
        device.fields.merge(writes)
        device.cursor = next
    }

    @Test
    fun settings_and_presets_follow_the_newest_write_across_devices() {
        val server = segmentServer()
        try {
            val base = ServerConfig(name = "t", baseUrl = "http://127.0.0.1:${server.address.port}")
            val engine = SyncEngine(SyncClient(secrets))
            val key = ByteArray(32) { 3 }
            val a = Device("device-a")
            val b = Device("device-b")
            val reviewer =
                Preset(
                    id = "p1",
                    name = "Reviewer",
                    systemPrompt = "Be brief.",
                    serverId = "local-server",
                    modelId = "qwen",
                    connectorIds = listOf("github"),
                    createdAt = 1_700,
                )
            runBlocking {
                a.settings.values["appearance"] = "dark"
                a.settings.values["lastUsedServerID"] = "server-a"
                a.presets.save(reviewer)
                sync(a, engine, base, key)
                sync(b, engine, base, key)

                assertEquals("dark", b.settings.values["appearance"])
                assertNull(b.settings.values["lastUsedServerID"])
                assertEquals("Reviewer", b.presets.rows["p1"]?.name)
                assertNull("a server choice stays on its device", b.presets.rows["p1"]?.serverId)

                a.settings.values["appearance"] = "paper"
                a.fields.note(a.id, now = 100_000)
                b.settings.values["appearance"] = "system"
                b.presets.save(b.presets.rows["p1"]!!.copy(name = "Critic"))
                b.fields.note(b.id, now = 200_000)
                sync(a, engine, base, key)
                sync(b, engine, base, key)
                sync(a, engine, base, key)

                assertEquals("system", a.settings.values["appearance"])
                assertEquals("system", b.settings.values["appearance"])
                assertEquals("Critic", a.presets.rows["p1"]?.name)
                assertEquals("local-server", a.presets.rows["p1"]?.serverId)

                b.presets.delete("p1")
                sync(b, engine, base, key)
                sync(a, engine, base, key)
                assertNull("a removal reaches every device", a.presets.rows["p1"])
            }
        } finally {
            server.stop(0)
        }
    }

    @Test
    fun a_conversation_title_follows_the_sync_across_devices() {
        val server = segmentServer()
        try {
            val base = ServerConfig(name = "t", baseUrl = "http://127.0.0.1:${server.address.port}")
            val engine = SyncEngine(SyncClient(secrets))
            val key = ByteArray(32) { 5 }
            val a = Device("device-a")
            val b = Device("device-b")
            runBlocking {
                a.titles.rows["c1"] = "Tides"
                sync(a, engine, base, key)
                sync(b, engine, base, key)
                assertEquals("Tides", b.titles.rows["c1"])
            }
        } finally {
            server.stop(0)
        }
    }
}
