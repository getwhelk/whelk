package app.whelk.core.adapter

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.net.ConnectException
import java.net.UnknownHostException

class QueuedSendTest {
    @Test
    fun a_send_with_no_network_waits_whatever_the_exception_says() {
        assertTrue(
            OpenAICompatAdapter.waitsForNetwork(
                ConnectException("Failed to connect to /10.0.2.2:41234"),
                decodedChunks = 0,
                online = false,
            ),
        )
        assertTrue(
            OpenAICompatAdapter.waitsForNetwork(UnknownHostException("whelk.lan"), decodedChunks = 0, online = false),
        )
    }

    @Test
    fun a_send_with_a_network_does_not_wait() {
        assertFalse(
            OpenAICompatAdapter.waitsForNetwork(
                ConnectException("Failed to connect to /10.0.2.2:41234"),
                decodedChunks = 0,
                online = true,
            ),
        )
    }

    @Test
    fun an_answer_already_under_way_does_not_wait() {
        assertFalse(
            OpenAICompatAdapter.waitsForNetwork(ConnectException("reset"), decodedChunks = 3, online = false),
        )
    }

    @Test
    fun a_server_refusal_does_not_wait() {
        assertFalse(
            OpenAICompatAdapter.waitsForNetwork(
                AdapterException(AdapterError.NotSpeakingSse),
                decodedChunks = 0,
                online = false,
            ),
        )
    }
}
