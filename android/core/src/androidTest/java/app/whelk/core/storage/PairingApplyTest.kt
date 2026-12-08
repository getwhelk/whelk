package app.whelk.core.storage

import androidx.test.platform.app.InstrumentationRegistry
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.test.runTest
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import uniffi.whelk_core.PresetOrigin
import uniffi.whelk_core.RosterEntry
import uniffi.whelk_core.SharedPreset
import uniffi.whelk_core.decodePairingCode
import uniffi.whelk_core.encodePairingCode
import uniffi.whelk_core.stampPreset

class PairingApplyTest {
    private lateinit var record: WhelkRecord
    private lateinit var store: ServerStore
    private lateinit var secrets: InMemorySecretStore

    @Before
    fun setUp() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        record = WhelkRecord.inMemory()
        secrets = InMemorySecretStore()
        store = ServerStore(context, record, secrets)
    }

    @After
    fun tearDown() = record.close()

    private fun code(
        vararg entries: RosterEntry,
        presets: List<SharedPreset> = emptyList(),
    ) = decodePairingCode(
        encodePairingCode(entries.toList(), null, null, presets, null).url
            ?: error("the core refused to encode"),
    ).code ?: error("the core refused its own code")

    private val allReachable = AgentRouteProber { true }

    private fun reachable(vararg urls: String) = AgentRouteProber { it in urls }

    @Test
    fun aWhelkServersWorkspaceTravelsInTheCodeSoThePairedRowCanArm() =
        runTest {
            store.applyPairingCode(
                code(RosterEntry("Hub", listOf("http://hub.local:41235"), "tok", "whelk_daemon", " /srv/whelk ", null)),
                allReachable,
            )

            val row = store.servers().first().single()
            assertEquals("/srv/whelk", row.workspace)
        }

    @Test
    fun aRescanKeepsTheWorkspaceTypedHereOverTheCodes() =
        runTest {
            store.applyPairingCode(
                code(RosterEntry("Hub", listOf("http://hub.local:41235"), null, "whelk_daemon", null, null)),
                allReachable,
            )
            val mine = store.servers().first().single()
            store.save(mine.copy(workspace = "/home/me/work"))

            store.applyPairingCode(
                code(RosterEntry("Hub", listOf("http://hub.local:41235"), null, "whelk_daemon", "/srv/whelk", null)),
                allReachable,
            )

            assertEquals(
                "/home/me/work",
                store
                    .servers()
                    .first()
                    .single()
                    .workspace,
            )
        }

    @Test
    fun everyServerInACodeBecomesARow() =
        runTest {
            val result =
                store.applyPairingCode(
                    code(
                        RosterEntry("Studio", listOf("http://mac.local:1234"), null, "openai_compat", null, null),
                        RosterEntry("Hub", listOf("http://hub.local:41235"), "tok", "whelk_daemon", null, null),
                    ),
                    allReachable,
                )

            assertEquals(2, result.added)
            assertFalse(result.hasGaps)
            val rows = store.servers().first()
            assertEquals(2, rows.size)
            assertTrue(rows.any { it.name == "Studio" && it.baseUrl == "http://mac.local:1234" })
            assertTrue(rows.any { it.kind == ServerKind.WHELK_DAEMON })
        }

    @Test
    fun aTokenIsStoredAsTheRowsApiKey() =
        runTest {
            store.applyPairingCode(
                code(RosterEntry("Studio", listOf("http://mac.local:1234"), "tok", "openai_compat", null, null)),
                allReachable,
            )

            val row = store.servers().first().single()
            assertTrue("the row does not report a key", row.hasApiKey)
            assertEquals("tok", secrets.apiKey(row.id))
        }

    @Test
    fun anExistingServerKeepsItsName() =
        runTest {
            store.save(
                ServerConfig(name = "My Mac", baseUrl = "http://mac.local:1234"),
            )

            store.applyPairingCode(
                code(RosterEntry("Team Studio", listOf("http://mac.local:1234"), null, "openai_compat", null, null)),
                allReachable,
            )

            val rows = store.servers().first()
            assertEquals("a duplicate row was added", 1, rows.size)
            assertEquals("My Mac", rows.single().name)
        }

    @Test
    fun aSharedServerRecordsWhoSharedIt() =
        runTest {
            val url =
                encodePairingCode(
                    listOf(RosterEntry("Studio", listOf("http://mac.local:1234"), null, "openai_compat", null, null)),
                    "Acme",
                    null,
                    emptyList(),
                    null,
                ).url ?: error("the core refused to encode")
            val labeled = decodePairingCode(url).code ?: error("the core refused its own code")

            store.applyPairingCode(labeled, allReachable)

            assertEquals(
                "Acme",
                store
                    .servers()
                    .first()
                    .single()
                    .sharedFrom,
            )
        }

    @Test
    fun anExistingServerIsNotRelabeled() =
        runTest {
            store.save(ServerConfig(name = "My Mac", baseUrl = "http://mac.local:1234"))
            val url =
                encodePairingCode(
                    listOf(RosterEntry("Team Mac", listOf("http://mac.local:1234"), null, "openai_compat", null, null)),
                    "Acme",
                    null,
                    emptyList(),
                    null,
                ).url ?: error("the core refused to encode")

            store.applyPairingCode(
                decodePairingCode(url).code ?: error("refused"),
                allReachable,
            )

            assertNull(
                store
                    .servers()
                    .first()
                    .single()
                    .sharedFrom,
            )
        }

    @Test
    fun anUnnamedServerIsNamedFromItsKind() =
        runTest {
            store.applyPairingCode(
                code(RosterEntry(null, listOf("http://mac.local:1234"), null, "openai_compat", null, null)),
                allReachable,
            )

            assertTrue(
                store
                    .servers()
                    .first()
                    .single()
                    .name
                    .isNotBlank(),
            )
        }

    @Test
    fun theFirstReachableAddressWinsRatherThanTheFirstListed() =
        runTest {
            val result =
                store.applyPairingCode(
                    code(
                        RosterEntry(
                            "Hub",
                            listOf("http://lan.local:41235", "http://tailnet.local:41235"),
                            null,
                            "whelk_daemon",
                            null,
                            null,
                        ),
                    ),
                    reachable("http://tailnet.local:41235"),
                )

            assertEquals(1, result.added)
            assertEquals(
                "http://tailnet.local:41235",
                store
                    .servers()
                    .first()
                    .single()
                    .baseUrl,
            )
        }

    @Test
    fun theEarlierAddressWinsWhenBothAnswer() =
        runTest {
            store.applyPairingCode(
                code(
                    RosterEntry(
                        "Hub",
                        listOf("http://lan.local:41235", "http://tailnet.local:41235"),
                        null,
                        "whelk_daemon",
                        null,
                        null,
                    ),
                ),
                allReachable,
            )

            assertEquals(
                "http://lan.local:41235",
                store
                    .servers()
                    .first()
                    .single()
                    .baseUrl,
            )
        }

    @Test
    fun anEntryThatAnswersNowhereIsNamed() =
        runTest {
            val result =
                store.applyPairingCode(
                    code(
                        RosterEntry("Studio", listOf("http://mac.local:1234"), null, "openai_compat", null, null),
                        RosterEntry("Hub", listOf("http://hub.local:41235"), null, "whelk_daemon", null, null),
                    ),
                    reachable("http://mac.local:1234"),
                )

            assertEquals(1, result.added)
            assertEquals(listOf("Hub"), result.unreachable)
            assertTrue(result.unsupported.isEmpty())
            assertEquals(1, store.servers().first().size)
        }

    @Test
    fun aKindThisBuildCannotRunIsNamed() =
        runTest {
            val result =
                store.applyPairingCode(
                    code(
                        RosterEntry("Studio", listOf("http://mac.local:1234"), null, "openai_compat", null, null),
                        RosterEntry("Pi", listOf("http://pi.local:22"), null, "pi", null, null),
                    ),
                    allReachable,
                )

            assertEquals(1, result.added)
            assertEquals(listOf("Pi"), result.unsupported)
            assertTrue(result.unreachable.isEmpty())
        }

    private fun sharedPreset(
        name: String,
        claiming: PresetOrigin,
    ) = stampPreset(
        SharedPreset(
            `version` = 1u,
            `name` = name,
            `systemPrompt` = "Review code. Be terse.",
            `modelId` = null,
            `connectorIds` = emptyList(),
            `author` = "Acme",
            `exportedAt` = 1_700_000_000L,
            `origin` = null,
            `fingerprint` = null,
            `signedBy` = null,
            `signature` = null,
        ),
        claiming,
    )

    @Test
    fun presetsArriveStampedByTheDeviceNotTheCode() =
        runTest {
            val presets = PresetStore(record)
            val carried = sharedPreset("Reviewer", claiming = PresetOrigin.HAND_MADE)

            val result =
                store.applyPairingCode(
                    code(
                        RosterEntry("Hub", listOf("http://hub.local:41235"), "tok", "whelk_daemon", null, null),
                        presets = listOf(carried),
                    ),
                    allReachable,
                    presetStore = presets,
                )

            assertEquals(1, result.presetsInstalled)
            val stored = presets.presets().single()
            assertEquals(
                "the importer kept the origin the file claimed instead of stamping how it arrived",
                PresetArrival.TEAM,
                stored.origin,
            )
            assertEquals(carried.fingerprint, stored.fingerprint)
        }

    @Test
    fun everyPresetInACodeIsInstalledAndCounted() =
        runTest {
            val presets = PresetStore(record)

            val result =
                store.applyPairingCode(
                    code(
                        RosterEntry("Hub", listOf("http://hub.local:41235"), "tok", "whelk_daemon", null, null),
                        presets =
                            listOf(
                                sharedPreset("Reviewer", claiming = PresetOrigin.TEAM),
                                sharedPreset("Explainer", claiming = PresetOrigin.URL),
                            ),
                    ),
                    allReachable,
                    presetStore = presets,
                )

            assertEquals(1, result.added)
            assertEquals(2, result.presetsInstalled)
            assertEquals(setOf("Reviewer", "Explainer"), presets.presets().map { it.name }.toSet())
            assertTrue(presets.presets().all { it.origin == PresetArrival.TEAM })
        }

    @Test
    fun aCallerThatPassesNoPresetStoreInstallsNothing() =
        runTest {
            val result =
                store.applyPairingCode(
                    code(
                        RosterEntry("Hub", listOf("http://hub.local:41235"), "tok", "whelk_daemon", null, null),
                        presets = listOf(sharedPreset("Reviewer", claiming = PresetOrigin.TEAM)),
                    ),
                    allReachable,
                )

            assertEquals(1, result.added)
            assertEquals(0, result.presetsInstalled)
        }
}

class RosterCodeTest {
    private lateinit var record: WhelkRecord
    private lateinit var store: ServerStore
    private lateinit var secrets: InMemorySecretStore

    @Before
    fun setUp() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        record = WhelkRecord.inMemory()
        secrets = InMemorySecretStore()
        store = ServerStore(context, record, secrets)
    }

    @After
    fun tearDown() = record.close()

    @Test
    fun anEmptyRosterMakesNoCode() =
        runTest {
            assertEquals(null, store.rosterCode().url)
        }

    @Test
    fun aRosterBecomesACodeTheCoreReadsBack() =
        runTest {
            store.save(ServerConfig(name = "Studio", baseUrl = "http://mac.local:1234"))
            val url = store.rosterCode().url ?: error("no code")

            val back = decodePairingCode(url).code ?: error("the core refused its own code")
            assertEquals(1, back.servers.size)
            assertEquals("Studio", back.servers.single().name)
        }

    @Test
    fun aCloudKeyNeverTravelsInACode() =
        runTest {
            store.save(
                ServerConfig(
                    name = "Claude",
                    baseUrl = "https://api.anthropic.com",
                    kind = ServerKind.ANTHROPIC,
                ),
                apiKey = "sk-secret",
            )
            val url = store.rosterCode().url ?: error("no code")

            assertFalse("the key is in the code", url.contains("sk-secret"))
            val back = decodePairingCode(url).code ?: error("refused")
            assertEquals(null, back.servers.single().token)
            assertEquals(listOf("Claude"), store.serversWithheldFromACode().map { it.name })
        }

    @Test
    fun aLocalServersTokenTravels() =
        runTest {
            store.save(
                ServerConfig(name = "Hub", baseUrl = "http://hub.local:41235", kind = ServerKind.WHELK_DAEMON),
                apiKey = "hub-token",
            )
            val back = decodePairingCode(store.rosterCode().url!!).code ?: error("refused")
            assertEquals("hub-token", back.servers.single().token)
            assertTrue(store.serversWithheldFromACode().isEmpty())
        }
}
