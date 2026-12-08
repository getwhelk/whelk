package app.whelk.core.adapter

import kotlinx.serialization.json.Json
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class ModelExposureTest {
    private val json = Json { ignoreUnknownKeys = true }

    @Test
    fun `a hub's exposure decodes`() {
        val local = json.decodeFromString<ModelInfo>("""{"id":"m","whelk_exposure":"local"}""")
        val cloud = json.decodeFromString<ModelInfo>("""{"id":"m","whelk_exposure":"cloud"}""")
        assertEquals(ModelExposure.LOCAL, local.exposure)
        assertEquals(ModelExposure.CLOUD, cloud.exposure)
        assertEquals(ModelExposure.CLOUD, cloud.resolvedExposure)
    }

    @Test
    fun `a server that says nothing decodes and reads as local`() {
        val info = json.decodeFromString<ModelInfo>("""{"id":"qwen3","owned_by":"lmstudio"}""")
        assertNull(info.exposure)
        assertEquals(ModelExposure.LOCAL, info.resolvedExposure)
        assertEquals("lmstudio", info.ownedBy)
    }

    @Test
    fun `the wire spellings are local and cloud`() {
        assertEquals("\"local\"", json.encodeToString(ModelExposure.serializer(), ModelExposure.LOCAL))
        assertEquals("\"cloud\"", json.encodeToString(ModelExposure.serializer(), ModelExposure.CLOUD))
    }
}
