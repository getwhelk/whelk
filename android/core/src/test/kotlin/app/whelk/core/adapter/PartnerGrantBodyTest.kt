package app.whelk.core.adapter

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.whelk_core.rosterInviteCode

class PartnerGrantBodyTest {
    private fun renewable(body: String) =
        Json
            .parseToJsonElement(body)
            .jsonObject["renewable"]!!
            .jsonPrimitive.boolean

    @Test
    fun `the request carries the renewable choice the person made`() {
        assertTrue(renewable(partnerGrantBody("Klik", listOf("local/qwen"), 0, 3600, true)))
        assertFalse(renewable(partnerGrantBody("Klik", listOf("local/qwen"), 0, 3600, false)))
    }

    @Test
    fun `the renewable grant list reads each grant the server lists`() {
        val listed = """{"id":"c1","partner":"Klik","allowed_models":["local/qwen"],"expires_at":9}"""
        val body = """{"grants":[$listed,{"partner":"no id"}]}"""
        assertEquals(listOf(RenewableGrant("c1", "Klik", listOf("local/qwen"), 9)), parseRenewableGrants(body))
        assertEquals(emptyList<RenewableGrant>(), parseRenewableGrants("not json"))
    }

    @Test
    fun `the invite code is read from the answer`() {
        assertEquals("abc-123", rosterInviteCode("""{"code":"abc-123","sub":null}"""))
        assertEquals(null, rosterInviteCode("""{"code":""}"""))
        assertEquals(null, rosterInviteCode("""{"sub":null}"""))
        assertEquals(null, rosterInviteCode("not json"))
    }
}
