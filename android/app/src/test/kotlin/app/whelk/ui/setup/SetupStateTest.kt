package app.whelk.ui.setup

import app.whelk.R
import app.whelk.core.storage.ServerKind
import app.whelk.ui.setup.SetupState.SetupText
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.whelk_core.SetupApprovals
import uniffi.whelk_core.SetupHub
import uniffi.whelk_core.SetupStep
import uniffi.whelk_core.setupHubFallbacks
import uniffi.whelk_core.setupHubFixedAddress

class SetupStateTest {
    @Test
    fun `the flow opens with no answer chosen, and the defaults set`() {
        val state = SetupState()
        assertNull("no answer arrives pre-made", state.hub)
        assertEquals(
            "the policy marked Recommended is set, so no step asks for it",
            SetupState.Approvals.CHANGES_AND_COMMANDS,
            state.approvals,
        )
        assertTrue(state.approvals!!.recommended)
        assertEquals(SetupState.Routing.CLASSIFY_ON_DEVICE, state.routing)
        assertEquals(SetupState.WELCOME_STEP, state.step)
    }

    @Test
    fun `with a device model, the flow pre-arms it and the answer step needs no tap`() {
        val fresh = SetupState()
        assertNull("without pre-arming, no answer arrives pre-made", fresh.preArmed(onDeviceAvailable = false).hub)

        val armed = fresh.preArmed(onDeviceAvailable = true)
        assertEquals("the device model is the default, so no answer is a dead end", SetupHub.ON_DEVICE, armed.hub)
        assertTrue("the pre-armed default writes its row on finish", armed.writesServerRow)
        assertFalse("the device model is never a server", armed.savesHubRow)
        assertTrue(
            "the answer step opens already answered, so the first chat needs zero taps",
            armed.copy(step = SetupState.ANSWER_STEP).canAdvance,
        )

        val chosen = SetupState(hub = SetupHub.CLOUD_KEY)
        assertEquals(
            "pre-arming never overrides an answer already made",
            SetupHub.CLOUD_KEY,
            chosen.preArmed(onDeviceAvailable = true).hub,
        )
    }

    @Test
    fun `the device model finishes from the answer step, so the first chat is two taps`() {
        val onDevice = SetupState(hub = SetupHub.ON_DEVICE, step = SetupState.ANSWER_STEP)
        assertTrue(
            "the device model has nothing to review, so the answer step finishes into the chat",
            onDevice.finishesFromAnswerStep,
        )
        val server =
            SetupState(
                hub = SetupHub.MANUAL,
                hubAddress = "mac-studio.local:41235",
                step = SetupState.ANSWER_STEP,
            )
        assertFalse(
            "a server answer has an address and a token to review, so the review stays",
            server.finishesFromAnswerStep,
        )
    }

    @Test
    fun `the flow is three steps, and stepping is clamped at both ends`() {
        assertEquals(3, SetupState.STEP_COUNT)
        assertEquals(SetupStep.WELCOME, SetupState.WELCOME_STEP)
        assertEquals(SetupStep.ANSWER, SetupState.ANSWER_STEP)
        assertEquals(SetupStep.REVIEW, SetupState.REVIEW_STEP)

        assertEquals("a back tap on the first step stays put", SetupState.WELCOME_STEP, SetupState().retreat().step)
        var state = SetupState()
        repeat(20) { state = state.advance() }
        assertEquals(SetupState.REVIEW_STEP, state.step)
        assertTrue(state.isLastStep)
    }

    @Test
    fun `the welcome always advances, and the answer step waits for a choice`() {
        val fresh = SetupState()
        assertTrue("the welcome asks nothing", fresh.canAdvance)

        val answer = fresh.copy(step = SetupState.ANSWER_STEP)
        assertFalse("the answer step waits for a choice", answer.canAdvance)
        assertTrue(answer.copy(hub = SetupHub.PROVIDER_DIRECT).canAdvance)

        val cloud = answer.copy(hub = SetupHub.CLOUD_KEY)
        assertFalse("a cloud row with no key answers nothing", cloud.canAdvance)
        assertTrue(cloud.copy(hubToken = "sk-ant-test").canAdvance)

        val last = fresh.copy(step = SetupState.REVIEW_STEP)
        assertTrue("a person with no answer yet must still leave first run", last.canAdvance)
    }

    @Test
    fun `a whitespace-only cloud key cannot leave the answer step`() {
        val answer = SetupState().copy(step = SetupState.ANSWER_STEP, hub = SetupHub.CLOUD_KEY)
        listOf("   ", "\t", "\n ", " \t\n").forEach { blank ->
            val state = answer.copy(hubToken = blank)
            assertFalse("a blank cloud key must not write a cloud row", state.canAdvance)
            assertNull("a blank cloud key is not a credential", state.credential)
        }
        assertTrue(answer.copy(hubToken = "sk-ant-test").canAdvance)
    }

    @Test
    fun `the no-server answers lead, with the cloud key last`() {
        assertEquals(
            listOf(SetupHub.PROVIDER_DIRECT, SetupHub.ON_DEVICE, SetupHub.CLOUD_KEY),
            setupHubFallbacks(onDeviceAvailable = true),
        )
        assertEquals(
            listOf(SetupHub.PROVIDER_DIRECT, SetupHub.CLOUD_KEY),
            setupHubFallbacks(onDeviceAvailable = false),
        )

        assertFalse(
            "the device answers when no server does, so it is never a server choice",
            SetupState.HUB_CHOICES.contains(SetupHub.ON_DEVICE),
        )
        assertFalse(
            "reaching a runtime directly is a no-server answer, not a server choice",
            SetupState.HUB_CHOICES.contains(SetupHub.PROVIDER_DIRECT),
        )
        assertFalse(
            "a cloud key is a no-server answer, not a server choice",
            SetupState.HUB_CHOICES.contains(SetupHub.CLOUD_KEY),
        )
    }

    @Test
    fun `the review is one row, the chosen answer`() {
        val state =
            SetupState().copy(hub = SetupHub.MANUAL, hubAddress = "mac-studio.local:41235")
        assertEquals("the review is the single answer, not a list of defaults", 1, state.summary.size)
        assertEquals(R.string.setup_answers, state.summary.first().term)
        assertEquals(SetupText.Typed("mac-studio.local:41235"), state.summary.first().detail)
        assertTrue(state.summary.first().applied)
    }

    @Test
    fun `an unset manual address says so rather than showing an empty line`() {
        val state = SetupState().copy(hub = SetupHub.MANUAL)
        assertEquals(SetupText.Resource(R.string.setup_not_set), state.summary.first().detail)
        assertFalse(state.summary.first().applied)
    }

    @Test
    fun `a fresh flow writes nothing and says nothing is chosen`() {
        val fresh = SetupState()
        assertFalse(fresh.writesServerRow)
        assertNull("nothing is written for a choice nobody made", fresh.writtenServer)
        assertEquals(SetupText.Resource(R.string.setup_not_chosen), fresh.summary.first().detail)
        assertFalse(fresh.summary.first().applied)
    }

    @Test
    fun `an address the write would refuse is not marked applied`() {
        listOf("my hub", "://nope", " ", "hub local:41235").forEach { typed ->
            val state = SetupState().copy(hub = SetupHub.MANUAL, hubAddress = typed)
            assertFalse("`$typed` is not an address the write accepts", state.savesHubRow)
            assertFalse(state.summary.first().applied)
        }
        val good = SetupState().copy(hub = SetupHub.MANUAL, hubAddress = "mac-studio.local:41235")
        assertTrue(good.savesHubRow)
    }

    @Test
    fun `choosing the on-device model applies without an address, and is not a server`() {
        val state = SetupState().copy(hub = SetupHub.ON_DEVICE)
        assertFalse(state.hub?.needsAddress == true)
        assertTrue(state.writesServerRow)
        assertFalse("an on-device row is never a server row", state.savesHubRow)
        assertTrue(state.summary.first().applied)
        assertEquals(SetupText.Resource(R.string.setup_on_device_summary), state.summary.first().detail)
        assertFalse(state.copy(hubAddress = "mac-studio.local:41235").savesHubRow)
    }

    @Test
    fun `an address is asked for where there is one to type, the direct runtime included`() {
        assertFalse(SetupHub.ON_DEVICE.needsAddress)
        assertFalse(SetupHub.CLOUD_KEY.needsAddress)
        assertTrue(SetupHub.DISCOVERED.needsAddress)
        assertTrue(SetupHub.MANUAL.needsAddress)
        assertTrue(
            "the direct runtime is reached at one address the person types in first run",
            SetupHub.PROVIDER_DIRECT.needsAddress,
        )
    }

    @Test
    fun `reaching a runtime directly writes one model server at the typed address`() {
        val empty = SetupState().copy(hub = SetupHub.PROVIDER_DIRECT)
        assertTrue("nothing is written until an address is typed", empty.writtenServers.isEmpty())
        assertFalse(empty.writesServerRow)
        assertEquals(SetupText.Resource(R.string.setup_direct_summary), empty.summary.first().detail)

        val configured = empty.copy(hubAddress = "http://desk.local:1234", hubToken = "  sk-abc  ")
        val servers = configured.writtenServers
        assertEquals(1, servers.size)
        assertEquals(ServerKind.OPENAI_COMPAT, servers.first().kind)
        assertEquals("http://desk.local:1234", servers.first().baseUrl)
        assertEquals("an optional key rides with the row, trimmed", "sk-abc", servers.first().apiKey)
        assertEquals(R.string.setup_direct_summary, servers.first().name)
        assertTrue(configured.writesServerRow)
        assertFalse("a model server is not a Whelk Server", configured.savesHubRow)
        assertEquals(SetupText.Typed("http://desk.local:1234"), configured.summary.first().detail)
    }

    @Test
    fun `the cloud key writes one Anthropic row at Anthropic's address`() {
        val state = SetupState().copy(hub = SetupHub.CLOUD_KEY, hubToken = "  sk-ant  ")
        val servers = state.writtenServers
        assertEquals(1, servers.size)
        assertEquals(ServerKind.ANTHROPIC, servers.first().kind)
        assertEquals(setupHubFixedAddress(SetupHub.CLOUD_KEY), servers.first().baseUrl)
        assertEquals("sk-ant", servers.first().apiKey)
        assertEquals(R.string.setup_cloud_summary, servers.first().name)
        assertFalse("a cloud exit is not a Whelk Server", state.savesHubRow)
        assertEquals(SetupText.Resource(R.string.setup_cloud_summary), state.summary.first().detail)
    }

    @Test
    fun `a server, a cloud key and a direct runtime carry a credential, an untyped key does not`() {
        val hub =
            SetupState().copy(
                hub = SetupHub.MANUAL,
                hubAddress = "mac-studio.local:41235",
                hubToken = "  secret  ",
            )
        assertEquals("secret", hub.credential)
        assertTrue(hub.savesHubRow)

        assertEquals(
            "the cloud key reuses the same field",
            "secret",
            hub.copy(hub = SetupHub.CLOUD_KEY).credential,
        )
        assertEquals(
            "the direct runtime carries an optional key",
            "secret",
            hub.copy(hub = SetupHub.PROVIDER_DIRECT).credential,
        )
        assertNull("the on-device model has no credential", hub.copy(hub = SetupHub.ON_DEVICE).credential)
        assertNull(hub.copy(hubToken = "   ").credential)
    }

    @Test
    fun `text that is not an address writes nothing and says so`() {
        val state = SetupState().copy(hub = SetupHub.MANUAL, hubAddress = "my hub")
        assertNull(state.writtenServer)
        assertFalse(state.writesServerRow)
    }

    @Test
    fun `the hub row carries the workspace first run asked for`() {
        val state =
            SetupState(
                hub = SetupHub.MANUAL,
                hubAddress = "mac-studio.local:41235",
                hubWorkspace = "  /home/dg/project  ",
            )
        assertEquals("/home/dg/project", state.writtenServers.single().workspace)
        assertNull(
            "a blank workspace is no workspace",
            state
                .copy(hubWorkspace = " ")
                .writtenServers
                .single()
                .workspace,
        )
    }

    @Test
    fun `each setup choice carries the shared core value`() {
        assertEquals(SetupState.Approvals.entries.map { it.core }, SetupApprovals.entries)
        SetupState.Approvals.entries.forEach {
            assertEquals(it, SetupState.Approvals.of(it.core))
        }
        assertEquals(
            listOf(SetupState.Approvals.CHANGES_AND_COMMANDS),
            SetupState.Approvals.entries.filter { it.recommended },
        )
    }

    @Test
    fun `the default model is a Whelk Server route, and only on a Whelk Server`() {
        val hub = SetupState(hub = SetupHub.MANUAL, hubAddress = "mac-studio.local:41235")
        assertEquals("whelk/general", hub.defaultModelId)
        assertEquals("whelk/code", hub.copy(defaultModel = "code").defaultModelId)
        assertNull(SetupState(hub = SetupHub.PROVIDER_DIRECT).defaultModelId)
        assertNull(SetupState(hub = SetupHub.CLOUD_KEY).defaultModelId)
        assertNull(SetupState(hub = SetupHub.ON_DEVICE).defaultModelId)
    }

    @Test
    fun `classifying on device is what turns automatic routing on`() {
        assertTrue(SetupState(routing = SetupState.Routing.CLASSIFY_ON_DEVICE).automaticRouting)
        assertFalse(SetupState(routing = SetupState.Routing.ALWAYS_DEFAULT).automaticRouting)
    }

    @Test
    fun `a typed agent address writes one opencode row`() {
        val state = SetupState(agentAddress = "http://mac-studio.local:4096")
        val servers = state.writtenServers
        assertEquals(1, servers.size)
        assertEquals(ServerKind.OPENCODE, servers.first().kind)
        assertEquals("http://mac-studio.local:4096", servers.first().baseUrl)
        assertEquals(R.string.setup_agent_summary, servers.first().name)
        assertTrue(state.writesServerRow)
    }

    @Test
    fun `an agent backend rides alongside a chosen hub`() {
        val state =
            SetupState(
                hub = SetupHub.CLOUD_KEY,
                hubToken = "sk-ant-test",
                agentAddress = "mac-studio.local:4096",
            )
        val kinds = state.writtenServers.map { it.kind }
        assertTrue("the cloud row stays", kinds.contains(ServerKind.ANTHROPIC))
        assertTrue("the agent row is added, not instead of", kinds.contains(ServerKind.OPENCODE))
    }

    @Test
    fun `only a usable agent address is ready to add`() {
        assertFalse(SetupState.agentAddressReady(""))
        assertFalse(SetupState.agentAddressReady("   "))
        assertFalse(SetupState.agentAddressReady("my agent"))
        assertTrue(SetupState.agentAddressReady("mac-studio.local:4096"))
        assertTrue(SetupState.agentAddressReady("http://mac-studio.local:4096"))
    }
}
