package app.whelk.core.sync

import app.whelk.core.adapter.SyncClient
import app.whelk.core.event.Channel
import app.whelk.core.event.MessageDelta
import app.whelk.core.event.MessageStart
import app.whelk.core.event.Role
import app.whelk.core.event.SessionEvent
import app.whelk.core.storage.Conversation
import app.whelk.core.storage.ConversationStore
import app.whelk.core.storage.Preset
import app.whelk.core.storage.PresetStore
import app.whelk.core.storage.SecretStore
import app.whelk.core.storage.ServerConfig
import app.whelk.core.storage.TestStrings
import app.whelk.core.storage.WhelkRecord
import com.sun.net.httpserver.HttpServer
import kotlinx.coroutines.test.runTest
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import uniffi.whelk_core.SealState
import uniffi.whelk_core.devicePublicKey

class SyncFoldTest {
    private val seedA = ByteArray(32) { 7 }
    private lateinit var deviceA: WhelkRecord
    private lateinit var deviceB: WhelkRecord
    private lateinit var storeA: ConversationStore
    private lateinit var storeB: ConversationStore
    private lateinit var server: HttpServer
    private lateinit var base: ServerConfig

    private val secrets =
        object : SecretStore {
            override fun apiKey(serverId: String): String = "tok"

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

    @Before
    fun setUp() {
        deviceA = WhelkRecord.inMemory(seedA)
        deviceB = WhelkRecord.inMemory(ByteArray(32) { 9 })
        storeA = ConversationStore(deviceA, TestStrings)
        storeB = ConversationStore(deviceB, TestStrings)
        server = segmentServer()
        base = ServerConfig(name = "t", baseUrl = "http://127.0.0.1:${server.address.port}")
    }

    @After
    fun tearDown() {
        server.stop(0)
        deviceA.close()
        deviceB.close()
    }

    @Test
    fun a_conversation_written_on_one_device_folds_onto_another() =
        runTest {
            val author = devicePublicKey(seedA)!!
            val key = ByteArray(32) { 3 }

            storeA.create(Conversation(id = "c1", title = "Kept"))
            storeA.append(
                "c1",
                listOf(
                    SessionEvent.Start(MessageStart(messageId = "m1", role = Role.ASSISTANT)),
                    SessionEvent.Delta(MessageDelta("m1", Channel.TEXT, "hello")),
                ),
            )

            val fold = SyncFold(storeA, SyncEngine(SyncClient(secrets)), fields(deviceA, MapSettings()))
            fold.syncAll(base, key, author, MapMarkers())

            val markersB = MapMarkers()
            val foldB = SyncFold(storeB, SyncEngine(SyncClient(secrets)), fields(deviceB, MapSettings(), markersB))
            foldB.syncAll(base, key, "device-b", markersB)

            val rows = storeB.rawEvents("c1")
            assertEquals(2, rows.size)
            assertTrue(rows.all { it.device == author })
            assertTrue(rows.any { it.payload.contains("hello") })
            assertEquals(SealState.Intact, storeB.sealReport("c1").state)

            foldB.syncAll(base, key, "device-b", markersB)
            assertEquals(2, storeB.rawEvents("c1").size)
        }

    @Test
    fun settings_and_presets_written_on_one_device_fold_onto_another() =
        runTest {
            val key = ByteArray(32) { 4 }
            val settingsA = MapSettings()
            settingsA.values["appearance"] = "dark"
            PresetStore(deviceA).save(Preset(id = "p1", name = "Reviewer", systemPrompt = "Be brief.", serverId = "s1"))
            SyncFold(storeA, SyncEngine(SyncClient(secrets)), fields(deviceA, settingsA))
                .syncAll(base, key, "device-a", MapMarkers())

            val settingsB = MapSettings()
            SyncFold(storeB, SyncEngine(SyncClient(secrets)), fields(deviceB, settingsB))
                .syncAll(base, key, "device-b", MapMarkers())

            assertEquals("dark", settingsB.values["appearance"])
            val arrived = PresetStore(deviceB).preset("p1")
            assertEquals("Reviewer", arrived?.name)
            assertEquals(null, arrived?.serverId)
        }

    private fun fields(
        database: WhelkRecord,
        settings: SyncedSettings,
        markers: SyncMarkers = MapMarkers(),
    ) = FieldSync(PresetStore(database), settings, markers, NoTitles)

    private object NoTitles : SyncedTitles {
        override suspend fun titles(): List<uniffi.whelk_core.SyncedTitle> = emptyList()

        override suspend fun applyTitle(
            conversationId: String,
            title: String,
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
}
