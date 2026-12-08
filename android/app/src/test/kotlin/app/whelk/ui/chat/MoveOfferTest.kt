package app.whelk.ui.chat

import app.whelk.core.storage.ServerConfig
import app.whelk.core.storage.ServerKind
import org.junit.After
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test

class MoveOfferTest {
    private val cloudKey =
        ServerConfig(
            name = "Anthropic",
            baseUrl = "https://api.anthropic.com",
            kind = ServerKind.ANTHROPIC,
        )
    private val runtime = ServerConfig(name = "Studio", baseUrl = "http://192.168.1.5:1234")

    @Before
    fun fresh() = MoveOffer.reset()

    @After
    fun clean() = MoveOffer.reset()

    @Test
    fun aCloudAnswerWithOnlyACloudKeyShowsTheOffer() {
        assertTrue(MoveOffer.shows(true, listOf(cloudKey), MoveOffer.dismissed.value))
        assertTrue(MoveOffer.shows(true, emptyList(), MoveOffer.dismissed.value))
    }

    @Test
    fun dismissingHidesTheOfferForTheSession() {
        MoveOffer.dismiss()
        assertFalse(MoveOffer.shows(true, listOf(cloudKey), MoveOffer.dismissed.value))
    }

    @Test
    fun aConfiguredLocalOrLanServerHidesTheOffer() {
        assertFalse(MoveOffer.shows(true, listOf(cloudKey, runtime), MoveOffer.dismissed.value))
    }

    @Test
    fun aLocalAnswerShowsNoOffer() {
        assertFalse(MoveOffer.shows(false, listOf(cloudKey), MoveOffer.dismissed.value))
    }
}
