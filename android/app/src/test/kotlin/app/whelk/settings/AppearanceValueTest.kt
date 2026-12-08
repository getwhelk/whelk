package app.whelk.settings

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import uniffi.whelk_core.AppearanceChoice
import uniffi.whelk_core.appearanceFromWire
import uniffi.whelk_core.appearanceWire

class AppearanceValueTest {
    @Test
    fun aStoredChoiceFromTheOldSpellingSurvives() {
        assertEquals("dark", WhelkSettings.appearanceValueFor("DARK", upgrading = false))
        assertEquals("paper", WhelkSettings.appearanceValueFor("PAPER", upgrading = false))
        assertEquals("system", WhelkSettings.appearanceValueFor("SYSTEM", upgrading = false))
    }

    @Test
    fun theCoreSpellingIsLeftAlone() {
        for (choice in AppearanceChoice.entries) {
            val wire = appearanceWire(choice)
            assertEquals(wire, WhelkSettings.appearanceValueFor(wire, upgrading = false))
            assertEquals(choice, appearanceFromWire(WhelkSettings.appearanceValueFor(wire, upgrading = false)))
        }
    }

    @Test
    fun aFreshInstallStoresNothingAndFollowsTheDesktop() {
        assertNull(WhelkSettings.appearanceValueFor(null, upgrading = false))
        assertEquals(
            AppearanceChoice.SYSTEM,
            appearanceFromWire(WhelkSettings.appearanceValueFor(null, upgrading = false)),
        )
    }

    @Test
    fun anUpgradingInstallKeepsTheDarkItAlreadyHad() {
        assertEquals("dark", WhelkSettings.appearanceValueFor(null, upgrading = true))
    }

    @Test
    fun anUpgradingInstallThatChoseSystemKeepsSystem() {
        assertEquals("system", WhelkSettings.appearanceValueFor("SYSTEM", upgrading = true))
        assertEquals("system", WhelkSettings.appearanceValueFor("system", upgrading = true))
    }

    @Test
    fun aValueNeitherSpellingKnowsIsPassedOnAndReadsAsSystem() {
        assertEquals("chartreuse", WhelkSettings.appearanceValueFor("chartreuse", upgrading = false))
        assertEquals(AppearanceChoice.SYSTEM, appearanceFromWire("chartreuse"))
    }
}
