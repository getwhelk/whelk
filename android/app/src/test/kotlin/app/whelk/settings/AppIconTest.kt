package app.whelk.settings

import android.content.pm.PackageManager
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File
import javax.xml.parsers.DocumentBuilderFactory

class AppIconTest {
    private val enabled = PackageManager.COMPONENT_ENABLED_STATE_ENABLED
    private val disabled = PackageManager.COMPONENT_ENABLED_STATE_DISABLED
    private val default = PackageManager.COMPONENT_ENABLED_STATE_DEFAULT

    @Test
    fun aFreshInstallShowsTheMark() {
        assertEquals(AppIcon.MARK, AppIcon.installed { default })
    }

    @Test
    fun anEnabledTuckAliasIsTheInstalledIcon() {
        val states = mapOf(AppIcon.MARK to disabled, AppIcon.TUCK to enabled)
        assertEquals(AppIcon.TUCK, AppIcon.installed { states.getValue(it) })
    }

    @Test
    fun switchingBackToTheMarkReadsAsTheMark() {
        val states = mapOf(AppIcon.MARK to enabled, AppIcon.TUCK to disabled)
        assertEquals(AppIcon.MARK, AppIcon.installed { states.getValue(it) })
    }

    @Test
    fun theChosenAliasIsEnabledBeforeTheOtherIsDisabled() {
        for (choice in AppIcon.entries) {
            val plan = AppIcon.switchTo(choice)
            assertEquals(choice to enabled, plan.first())
            assertEquals(AppIcon.entries.size, plan.size)
            assertTrue(plan.drop(1).all { (icon, state) -> icon != choice && state == disabled })
        }
    }

    @Test
    fun applyingASwitchLeavesExactlyTheChosenAliasInstalled() {
        for (choice in AppIcon.entries) {
            val states = AppIcon.entries.associateWith { default }.toMutableMap()
            AppIcon.switchTo(choice).forEach { (icon, state) -> states[icon] = state }
            assertEquals(choice, AppIcon.installed { states.getValue(it) })
        }
    }

    @Test
    fun everyIconIsALauncherAliasInTheManifestAndOnlyTheMarkStartsEnabled() {
        val manifest =
            DocumentBuilderFactory
                .newInstance()
                .apply { isNamespaceAware = true }
                .newDocumentBuilder()
                .parse(File("src/main/AndroidManifest.xml"))
        val android = "http://schemas.android.com/apk/res/android"
        val aliases = manifest.getElementsByTagName("activity-alias")
        val declared =
            (0 until aliases.length).associate { index ->
                val alias = aliases.item(index) as org.w3c.dom.Element
                val name = "app.whelk" + alias.getAttributeNS(android, "name")
                val launcher =
                    alias.getElementsByTagName("category").let { categories ->
                        (0 until categories.length).any {
                            (categories.item(it) as org.w3c.dom.Element).getAttributeNS(android, "name") ==
                                "android.intent.category.LAUNCHER"
                        }
                    }
                assertTrue("$name must be a launcher entry", launcher)
                name to alias.getAttributeNS(android, "enabled")
            }
        assertEquals(
            AppIcon.entries.associate { it.alias to if (it == AppIcon.MARK) "true" else "false" },
            declared,
        )
    }
}
