package app.whelk.core.adapter

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class HubTurnBodyTest {
    @Test
    fun a_turn_with_a_picture_carries_it_as_a_data_url() {
        val body =
            Json
                .parseToJsonElement(
                    messageBody("what is it", "q1", listOf("data:image/png;base64,AAAA")),
                ).jsonObject
        assertEquals("what is it", body["text"]?.jsonPrimitive?.content)
        assertEquals("q1", body["queue_id"]?.jsonPrimitive?.content)
        assertEquals(
            "data:image/png;base64,AAAA",
            body["images"]
                ?.jsonArray
                ?.single()
                ?.jsonPrimitive
                ?.content,
        )
    }

    @Test
    fun a_text_turn_sends_no_images_key() {
        val body = Json.parseToJsonElement(messageBody("hi", null, emptyList())).jsonObject
        assertNull(body["images"])
        assertNull(body["queue_id"])
    }

    @Test
    fun the_answer_says_when_the_model_took_text_only() {
        assertTrue(WhelkHubAdapter.parseImagesWithheld("""{"ok":true,"images_withheld":true}"""))
        assertFalse(WhelkHubAdapter.parseImagesWithheld("""{"ok":true,"images_withheld":false}"""))
        assertFalse(WhelkHubAdapter.parseImagesWithheld("""{"ok":true}"""))
        assertFalse(WhelkHubAdapter.parseImagesWithheld("not json"))
    }
}
