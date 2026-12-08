package app.whelk.core.seal

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.long
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Test
import uniffi.whelk_core.Seal
import uniffi.whelk_core.SealState
import uniffi.whelk_core.SealedRow
import uniffi.whelk_core.SignatureState
import uniffi.whelk_core.chainFor
import uniffi.whelk_core.sealHeadFor
import uniffi.whelk_core.sealRows
import uniffi.whelk_core.verifyChain
import uniffi.whelk_core.verifyHead
import uniffi.whelk_core.verifySeal
import java.io.File

class TwoDeviceSealFixtureTest {
    private val fixture =
        Json
            .parseToJsonElement(
                File("../../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/two-device-seal.json").readText(),
            ).jsonObject

    private fun string(
        value: JsonObject,
        key: String,
    ) = value.getValue(key).jsonPrimitive.content

    private fun unsigned(
        value: JsonObject,
        key: String,
    ) = value
        .getValue(key)
        .jsonPrimitive.long
        .toULong()

    private val rows =
        fixture.getValue("rows").jsonArray.map { element ->
            val row = element.jsonObject
            SealedRow(
                seq = unsigned(row, "seq"),
                timestamp = row.getValue("timestamp").jsonPrimitive.long,
                typeTag = string(row, "type"),
                payload = string(row, "event"),
                chain = string(row, "chain"),
                device = string(row, "device"),
            )
        }

    private class Device(
        val secret: ByteArray,
        val head: String,
        val seal: Seal,
    )

    private val devices =
        fixture.getValue("devices").jsonArray.map { element ->
            val device = element.jsonObject
            val seal = device.getValue("seal").jsonObject
            Device(
                secret = string(device, "secret_key").chunked(2).map { it.toInt(16).toByte() }.toByteArray(),
                head = string(device, "head"),
                seal =
                    Seal(
                        seq = unsigned(seal, "seq"),
                        chain = string(seal, "chain"),
                        device = string(device, "device"),
                        signature = string(seal, "signature"),
                    ),
            )
        }

    @Test
    fun the_fixture_holds_twelve_rows_from_two_devices() {
        assertEquals("the two-device seal fixture changed; update all three suites", 12, rows.size)
        assertEquals(2, devices.size)
        assertEquals(2, rows.map { it.device }.toSet().size)
    }

    @Test
    fun each_devices_chain_is_its_own_rows_alone() {
        assertEquals(SealState.Intact, verifyChain(rows))
        devices.forEach { device ->
            val own = rows.filter { it.device == device.seal.device }
            assertEquals(own.map { it.chain }, chainFor(own))
        }
    }

    @Test
    fun each_device_seals_the_head_of_its_own_rows() {
        devices.forEach { device ->
            assertEquals(device.head, sealHeadFor(rows, device.seal.device))
            assertEquals(device.head, device.seal.chain)
            assertEquals(device.seal, sealRows(rows, device.secret))
        }
    }

    @Test
    fun the_conversation_verifies_on_both_devices() {
        devices.forEach { device ->
            assertEquals(SignatureState.SIGNED, verifySeal(rows, device.seal))
        }
    }

    @Test
    fun the_head_of_the_whole_conversation_is_not_what_either_device_signs() {
        val whole = string(fixture, "whole_conversation_head")
        assertEquals(whole, chainFor(rows).last())
        devices.forEach { device ->
            assertNotEquals(whole, device.head)
            assertEquals(SignatureState.FORGED, verifyHead(device.seal.device, whole, device.seal.signature))
        }
    }
}
