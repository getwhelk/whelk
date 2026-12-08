package app.whelk.core.image

import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class ImageGenerationTest {
    private fun client(dialect: ImageDialect) =
        ImageGenerationClient(baseUrl = "http://mac.local:7860", dialect = dialect)

    private fun ImageGenerationClient.requestBody(request: ImageGenerationRequest): Pair<String, JSONObject> {
        val wire = request(request)
        return wire.url.removePrefix("http://mac.local:7860/") to JSONObject(wire.body!!)
    }

    @Test
    fun theOpenAiDialectPostsToTheImagesEndpointAndAsksForBytes() {
        val (path, body) =
            client(ImageDialect.OPENAI_COMPATIBLE)
                .requestBody(
                    ImageGenerationRequest(prompt = "a whelk", model = "sd", width = 512, height = 256),
                )

        assertEquals("v1/images/generations", path)
        assertEquals("a whelk", body.getString("prompt"))
        assertEquals(1, body.getInt("n"))
        assertEquals("512x256", body.getString("size"))
        assertEquals("sd", body.getString("model"))
        assertEquals("b64_json", body.getString("response_format"))
    }

    @Test
    fun noModelMeansNoModelField() {
        val (_, body) =
            client(ImageDialect.OPENAI_COMPATIBLE).requestBody(ImageGenerationRequest(prompt = "x"))
        assertTrue(!body.has("model"))
    }

    @Test
    fun theAutomatic1111DialectPostsToTxt2imgWithItsOwnFieldNames() {
        val (path, body) =
            client(ImageDialect.AUTOMATIC1111)
                .requestBody(ImageGenerationRequest(prompt = "a whelk", width = 512, height = 256))

        assertEquals("sdapi/v1/txt2img", path)
        assertEquals("a whelk", body.getString("prompt"))
        assertEquals(512, body.getInt("width"))
        assertEquals(256, body.getInt("height"))
        assertEquals(1, body.getInt("batch_size"))
    }

    @Test
    fun theDialectWireValuesMatchApple() {
        assertEquals("openai_compatible", ImageDialect.OPENAI_COMPATIBLE.wire)
        assertEquals("automatic1111", ImageDialect.AUTOMATIC1111.wire)
        assertEquals(ImageDialect.OPENAI_COMPATIBLE, ImageDialect.fromWire("nonsense"))
        assertEquals(ImageDialect.OPENAI_COMPATIBLE, ImageDialect.fromWire(null))
    }

    @Test
    fun aResponseCarryingNoImageIsRefused() {
        for (body in listOf("", "{}", "not json", """{"data":[]}""", """{"images":[]}""")) {
            val refused =
                runCatching { client(ImageDialect.OPENAI_COMPATIBLE).decodeImage(body) }
                    .exceptionOrNull()
            assertTrue(
                "`$body` was not refused",
                refused is ImageGenerationException &&
                    refused.problem == ImageGenerationProblem.NoImage,
            )
        }
    }

    @Test
    fun theImageTypeIsSniffedFromTheBytesNotAssumed() {
        fun bytes(vararg values: Int) = values.map { it.toByte() }.toByteArray()

        assertEquals("image/png", ImageGenerationClient.mimeType(bytes(0x89, 0x50, 0x4E, 0x47, 0, 0)))
        assertEquals("image/jpeg", ImageGenerationClient.mimeType(bytes(0xFF, 0xD8, 0xFF, 0, 0)))
        assertEquals("image/gif", ImageGenerationClient.mimeType(bytes(0x47, 0x49, 0x46, 0, 0)))

        val webp = bytes(0x52, 0x49, 0x46, 0x46, 0, 0, 0, 0, 0x57, 0x45, 0x42, 0x50, 0)
        assertEquals("image/webp", ImageGenerationClient.mimeType(webp))

        val riff = bytes(0x52, 0x49, 0x46, 0x46, 0, 0, 0, 0, 0x41, 0x56, 0x49, 0x20, 0)
        assertEquals("image/png", ImageGenerationClient.mimeType(riff))

        assertEquals("image/png", ImageGenerationClient.mimeType(bytes(0x52, 0x49, 0x46, 0x46)))
        assertEquals("image/png", ImageGenerationClient.mimeType(ByteArray(0)))
    }
}
