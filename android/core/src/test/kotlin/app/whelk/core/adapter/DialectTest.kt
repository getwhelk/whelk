package app.whelk.core.adapter

import kotlinx.serialization.json.Json
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class DialectTest {
    @Test
    fun wire_values_are_what_a_stored_row_holds() {
        val expected =
            mapOf(
                Dialect.LM_STUDIO to "lm_studio",
                Dialect.OLLAMA to "ollama",
                Dialect.MLX_LM to "mlx_lm",
                Dialect.VLLM to "vllm",
                Dialect.OPEN_WEBUI to "open_webui",
                Dialect.UNSLOTH to "unsloth",
                Dialect.LLAMA_CPP to "llama_cpp",
                Dialect.GENERIC to "generic",
            )

        assertEquals(
            "every dialect is pinned, so a new case has to be added here too",
            Dialect.entries.toSet(),
            expected.keys,
        )
        expected.forEach { (dialect, wire) ->
            assertEquals(wire, dialect.wire)
            assertEquals("\"$wire\"", Json.encodeToString(Dialect.serializer(), dialect))
        }
    }

    @Test
    fun preset_ports_match_the_apple_side() {
        val expected =
            mapOf(
                Dialect.LM_STUDIO to 1234,
                Dialect.OLLAMA to 11434,
                Dialect.MLX_LM to 8081,
                Dialect.LLAMA_CPP to 8080,
                Dialect.VLLM to 8000,
                Dialect.OPEN_WEBUI to 3000,
                Dialect.UNSLOTH to null,
                Dialect.GENERIC to null,
            )

        assertEquals(Dialect.entries.toSet(), expected.keys)
        expected.forEach { (dialect, port) -> assertEquals("$dialect", port, dialect.defaultPort) }
    }

    @Test
    fun only_the_shared_port_needs_an_identity_route() {
        assertEquals("props", Dialect.LLAMA_CPP.identityPath)
        Dialect.entries.filter { it != Dialect.LLAMA_CPP }.forEach {
            assertNull("$it", it.identityPath)
        }

        assertEquals(8080, Dialect.LLAMA_CPP.defaultPort)
        assertEquals(8081, Dialect.MLX_LM.defaultPort)
    }

    @Test
    fun display_names_are_what_a_person_reads() {
        assertEquals("llama.cpp", Dialect.LLAMA_CPP.displayName)
        assertEquals("mlx-lm", Dialect.MLX_LM.displayName)
        assertEquals("OpenAI-compatible", Dialect.GENERIC.displayName)
    }
}
