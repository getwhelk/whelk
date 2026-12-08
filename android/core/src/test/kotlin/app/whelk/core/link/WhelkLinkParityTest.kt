package app.whelk.core.link

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.whelk_core.LinkSettingsSection
import uniffi.whelk_core.WhelkLink
import uniffi.whelk_core.linkSettingsSectionName
import uniffi.whelk_core.parseWhelkLink
import java.io.File

class WhelkLinkParityTest {
    private val fixture =
        Json
            .parseToJsonElement(
                File("../../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/links.json").readText(),
            ).jsonObject

    private fun JsonObject.field(key: String) = get(key)?.jsonPrimitive?.contentOrNull

    private fun described(link: WhelkLink?): Map<String, String?>? =
        when (link) {
            null -> null
            is WhelkLink.NewChat -> mapOf("route" to "new", "text" to link.text)
            is WhelkLink.Conversation -> mapOf("route" to "conversation", "id" to link.id)
            is WhelkLink.Settings ->
                mapOf("route" to "settings", "section" to link.section?.let { linkSettingsSectionName(it) })
        }

    @Test
    fun everyCaseParsesToItsRoute() {
        val cases = fixture.getValue("cases").jsonArray.map { it.jsonObject }
        assertEquals(35, cases.size)
        for (case in cases) {
            val url = case.field("url")!!
            val got = described(parseWhelkLink(url))
            assertEquals(url, case.field("route"), got?.get("route"))
            for (key in listOf("text", "id", "section")) {
                assertEquals("$url $key", case.field(key), got?.get(key))
            }
        }
    }

    @Test
    fun theSectionsAreTheCoreTable() {
        val listed = fixture.getValue("sections").jsonArray.map { it.jsonPrimitive.content }
        assertEquals(listed, LinkSettingsSection.entries.map { linkSettingsSectionName(it) })
    }
}
