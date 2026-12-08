package app.whelk.core

import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.whelk_core.licensingAppLicense
import uniffi.whelk_core.licensingCopyright
import uniffi.whelk_core.licensingPlatformLicense
import uniffi.whelk_core.thirdPartyNotices

class LicensesParityTest {
    @Test
    fun `the app reads the one licensing text whelk-core carries`() {
        assertTrue(licensingAppLicense().contains("Business Source License 1.1"))
        assertTrue(licensingPlatformLicense().contains("Apache License 2.0"))
        assertTrue(licensingCopyright().contains("Grazier Ventures"))
    }

    @Test
    fun `the notices carry the attributions and every license text`() {
        val notices = thirdPartyNotices()
        assertTrue(notices.startsWith("# Third-party software notices"))
        for (name in listOf("Apache-2.0", "MIT", "MPL-2.0", "OFL-1.1")) {
            assertTrue("$name is missing", notices.contains("## $name\n"))
        }
    }
}
