package app.whelk.ui.theme

import androidx.compose.ui.graphics.Color
import org.junit.Assert.assertTrue
import org.junit.Test
import kotlin.math.abs
import kotlin.math.pow

class LedgerContrastTest {
    private fun luminance(color: Color): Double {
        fun channel(v: Float): Double {
            val c = v.toDouble()
            return if (c <= 0.04045) c / 12.92 else ((c + 0.055) / 1.055).pow(2.4)
        }
        return 0.2126 * channel(color.red) + 0.7152 * channel(color.green) + 0.0722 * channel(color.blue)
    }

    private fun ratio(
        a: Color,
        b: Color,
    ): Double {
        val la = luminance(a)
        val lb = luminance(b)
        return (maxOf(la, lb) + 0.05) / (minOf(la, lb) + 0.05)
    }

    private fun over(
        foreground: Color,
        background: Color,
    ): Color {
        val a = foreground.alpha
        return Color(
            red = foreground.red * a + background.red * (1 - a),
            green = foreground.green * a + background.green * (1 - a),
            blue = foreground.blue * a + background.blue * (1 - a),
        )
    }

    private val light = whelkColorsForTest(dark = false)
    private val dark = whelkColorsForTest(dark = true)

    private fun assertAtLeast(
        bar: Double,
        measured: Double,
        what: String,
    ) {
        assertTrue(
            "$what measures %.2f:1, below the %.1f:1 bar".format(measured, bar),
            measured >= bar || abs(measured - bar) < 0.005,
        )
    }

    @Test
    fun `an emphasis hairline is a visible boundary on both fills`() {
        for ((name, colors) in listOf("light" to light, "dark" to dark)) {
            for ((fillName, fill) in listOf("background" to colors.background, "surface" to colors.surface)) {
                assertAtLeast(
                    3.0,
                    ratio(over(colors.hairlineEmphasis, fill), fill),
                    "the $name emphasis hairline on $fillName",
                )
            }
        }
    }

    @Test
    fun `the user bubble stands out from the page in both appearances`() {
        assertAtLeast(3.0, ratio(light.seal, light.background), "the light user bubble on the page")
        assertAtLeast(3.0, ratio(dark.seal, dark.background), "the dark user bubble on the page")
    }

    @Test
    fun `an accent text link is readable on both fills`() {
        for ((name, colors) in listOf("light" to light, "dark" to dark)) {
            assertAtLeast(4.5, ratio(colors.accent, colors.background), "the $name accent on background")
            assertAtLeast(4.5, ratio(colors.accent, colors.surface), "the $name accent on surface")
        }
    }

    @Test
    fun `the label on the one accent-filled control is readable`() {
        for ((name, colors) in listOf("light" to light, "dark" to dark)) {
            assertAtLeast(4.5, ratio(colors.accentText, colors.accent), "the $name accent label")
        }
    }

    @Test
    fun `body text is readable on both fills`() {
        for ((name, colors) in listOf("light" to light, "dark" to dark)) {
            assertAtLeast(4.5, ratio(colors.foreground, colors.background), "$name body text on background")
            assertAtLeast(4.5, ratio(colors.foreground, colors.surface), "$name body text on surface")
            assertAtLeast(4.5, ratio(colors.sealText, colors.seal), "$name seal text")
        }
    }

    @Test
    fun `metadata is readable on both fills`() {
        for ((name, colors) in listOf("light" to light, "dark" to dark)) {
            assertAtLeast(4.5, ratio(colors.secondary, colors.background), "$name secondary on background")
            assertAtLeast(4.5, ratio(colors.secondary, colors.surface), "$name secondary on surface")
        }
    }

    @Test
    fun `the decorative hairline is still the quiet one`() {
        for ((name, colors) in listOf("light" to light, "dark" to dark)) {
            val measured = ratio(over(colors.hairline, colors.background), colors.background)
            assertTrue(
                "the $name decorative hairline measures %.2f:1, which is no longer decorative"
                    .format(measured),
                measured < 2.0,
            )
        }
    }
}
