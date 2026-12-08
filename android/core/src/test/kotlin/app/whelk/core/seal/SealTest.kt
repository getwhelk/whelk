package app.whelk.core.seal

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.whelk_core.SealBreak
import uniffi.whelk_core.SealState
import uniffi.whelk_core.SealedRow
import uniffi.whelk_core.SignatureState
import uniffi.whelk_core.chainFor
import uniffi.whelk_core.devicePublicKey
import uniffi.whelk_core.restingTailTypes
import uniffi.whelk_core.sealHeadFor
import uniffi.whelk_core.sealRecoveryCut
import uniffi.whelk_core.sealsAtRest
import uniffi.whelk_core.signHead
import uniffi.whelk_core.verifyChain
import uniffi.whelk_core.verifyHead

class SealTest {
    private val key = ByteArray(32) { 5 }

    private fun row(
        seq: Long,
        payload: String,
    ) = SealedRow(
        seq = seq.toULong(),
        timestamp = 1_700_000_000L + seq,
        typeTag = "message_delta",
        payload = payload,
        chain = "",
        device = "device-a",
    )

    private fun head(rows: List<SealedRow>) = sealHeadFor(rows, "device-a")

    private fun sealed(rows: List<SealedRow>): List<SealedRow> =
        rows.zip(chainFor(rows)).map { (row, step) -> row.copy(chain = step) }

    @Test
    fun aRecordNobodyTouchedIsIntact() {
        assertEquals(SealState.Intact, verifyChain(sealed(listOf(row(1, "a"), row(2, "b")))))
    }

    @Test
    fun aRecordWrittenBeforeTheSealExistedIsUnsealedRatherThanBroken() {
        assertEquals(SealState.Unsealed, verifyChain(listOf(row(1, "a"), row(2, "b"))))
    }

    @Test
    fun anEntryChangedAfterItWasWrittenBreaksTheSeal() {
        val rows = sealed(listOf(row(1, "a"), row(2, "b"))).toMutableList()
        rows[1] = rows[1].copy(payload = "edited")
        val state = verifyChain(rows)
        assertEquals(SealState.Broken(2uL, SealBreak.REWRITTEN), state)
    }

    @Test
    fun removingAMiddleEntryBreaksTheDevicesHashChain() {
        val rows = sealed(listOf(row(1, "a"), row(2, "b"), row(3, "c")))
        assertEquals(
            SealState.Broken(3uL, SealBreak.REWRITTEN),
            verifyChain(listOf(rows[0], rows[2])),
        )
    }

    @Test
    fun theChainAndroidComputesIsTheChainEveryClientComputes() {
        val rows = listOf(row(1, "a"), row(2, "b"))
        assertNotEquals(chainFor(rows), chainFor(listOf(row(1, "a"), row(2, "changed"))))
        assertEquals(chainFor(rows).last(), head(rows))
        assertNull(head(emptyList()))
    }

    @Test
    fun aHeadThisDeviceSignedVerifiesAndOneThatMovedDoesNot() {
        val head = head(listOf(row(1, "a")))!!
        val signature = signHead(key, head)!!
        val device = devicePublicKey(key)!!
        assertEquals(SignatureState.SIGNED, verifyHead(device, head, signature))

        val moved = head(listOf(row(1, "edited")))!!
        assertEquals(SignatureState.FORGED, verifyHead(device, moved, signature))
    }

    @Test
    fun aLogIsSealedWhereItComesToRestAndNowhereElse() {
        restingTailTypes().forEach { assertTrue(it, sealsAtRest(it)) }
        listOf("message_delta", "message_start", "tool_call").forEach {
            assertFalse(it, sealsAtRest(it))
        }
    }

    @Test
    fun aSignatureThisBuildCannotReadIsUnsignedRatherThanForged() {
        val head = head(listOf(row(1, "a")))!!
        val device = devicePublicKey(key)!!
        assertEquals(SignatureState.UNSIGNED, verifyHead(device, head, ""))
        assertEquals(SignatureState.UNSIGNED, verifyHead("", head, "abcd"))
    }

    @Test
    fun aRecoveryCopiesThroughTheLastMessageThatEnded() {
        val lines =
            listOf(
                """{"type":"message_start","message_id":"u1","role":"user"}""",
                """{"type":"message_end","message_id":"u1","stop_reason":"natural"}""",
                """{"type":"message_start","message_id":"a1","role":"assistant"}""",
                """{"type":"message_end","message_id":"a1","stop_reason":"error"}""",
                """{"type":"message_start","message_id":"u2","role":"user"}""",
            )
        assertEquals("a1", sealRecoveryCut(lines))
        assertNull(sealRecoveryCut(lines.take(1)))
        assertNull(sealRecoveryCut(lines + "not json"))
    }
}
