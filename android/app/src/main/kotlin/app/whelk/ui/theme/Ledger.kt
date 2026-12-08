package app.whelk.ui.theme

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.LocalTextStyle
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.ProvidableCompositionLocal
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.whelk.R
import uniffi.whelk_core.DiffPalette

@Immutable
data class WhelkColors(
    val background: Color,
    val surface: Color,
    val foreground: Color,
    val secondary: Color,
    val accent: Color,
    val seal: Color,
    val sealText: Color,
    val accentText: Color,
    val work: Color,
    val hairline: Color,
    val hairlineEmphasis: Color,
    val success: Color,
    val failure: Color,
    val diffAdded: Color,
    val diffRemoved: Color,
    val diffAddedColorblind: Color,
    val diffRemovedColorblind: Color,
    val diffAddedHighContrast: Color,
    val diffRemovedHighContrast: Color,
) {
    val inFlight: Color get() = secondary

    fun diffAdded(palette: DiffPalette): Color =
        when (palette) {
            DiffPalette.DEFAULT -> diffAdded
            DiffPalette.COLORBLIND -> diffAddedColorblind
            DiffPalette.HIGH_CONTRAST -> diffAddedHighContrast
        }

    fun diffRemoved(palette: DiffPalette): Color =
        when (palette) {
            DiffPalette.DEFAULT -> diffRemoved
            DiffPalette.COLORBLIND -> diffRemovedColorblind
            DiffPalette.HIGH_CONTRAST -> diffRemovedHighContrast
        }
}

internal fun whelkColorsForTest(dark: Boolean): WhelkColors = if (dark) DarkColors else LightColors

private val LightColors =
    WhelkColors(
        background = Color(0xFFFBF7F0),
        surface = Color(0xFFF1EFEA),
        foreground = Color(0xFF1A1B1E),
        secondary = Color(0xFF5F5D59),
        accent = Color(0xFF17726B),
        seal = Color(0xFF1A1B1E),
        sealText = Color(0xFFFBF7F0),
        accentText = Color(0xFFFBF7F0),
        work = Color(0xFFA94F28),
        hairline = Color(0xFFE0DDD6),
        hairlineEmphasis = Color(0xFF8A8782),
        success = Color(0xFF17726B),
        failure = Color(0xFFB3261E),
        diffAdded = Color(0xFF17726B),
        diffRemoved = Color(0xFFB3261E),
        diffAddedColorblind = Color(0xFF1D5FA8),
        diffRemovedColorblind = Color(0xFFA44A00),
        diffAddedHighContrast = Color(0xFF0A5233),
        diffRemovedHighContrast = Color(0xFF8A1A12),
    )

private val DarkColors =
    WhelkColors(
        background = Color(0xFF1A1B1E),
        surface = Color(0xFF232428),
        foreground = Color(0xFFFBF7F0),
        secondary = Color(0xFFA5A39E),
        accent = Color(0xFF4FB3A8),
        seal = Color(0xFFFBF7F0),
        sealText = Color(0xFF1A1B1E),
        accentText = Color(0xFF1A1B1E),
        work = Color(0xFFDE7A47),
        hairline = Color(0xFF303136),
        hairlineEmphasis = Color(0xFF76746F),
        success = Color(0xFF4FB3A8),
        failure = Color(0xFFF08A7E),
        diffAdded = Color(0xFF4FB3A8),
        diffRemoved = Color(0xFFF08A7E),
        diffAddedColorblind = Color(0xFF7CB6F2),
        diffRemovedColorblind = Color(0xFFF2A15A),
        diffAddedHighContrast = Color(0xFF9BE8BC),
        diffRemovedHighContrast = Color(0xFFFFB4A9),
    )

private val Fraunces =
    FontFamily(
        Font(R.font.fraunces_light, FontWeight.Light),
        Font(R.font.fraunces_regular, FontWeight.Normal),
    )

private val Inter =
    FontFamily(
        Font(R.font.inter_regular, FontWeight.Normal),
        Font(R.font.inter_medium, FontWeight.Medium),
        Font(R.font.inter_semibold, FontWeight.SemiBold),
        Font(R.font.inter_bold, FontWeight.Bold),
    )

@Immutable
class WhelkTypography {
    fun display(size: Int) =
        TextStyle(
            fontFamily = Fraunces,
            fontWeight = FontWeight.Light,
            fontSize = size.sp,
        )

    fun title(size: Int) =
        TextStyle(
            fontFamily = Fraunces,
            fontWeight = FontWeight.Normal,
            fontSize = size.sp,
        )

    fun ui(size: Int) =
        TextStyle(
            fontFamily = Inter,
            fontSize = size.sp,
            lineHeight = (size * 1.5f).sp,
        )

    fun data(size: Int) =
        TextStyle(
            fontFamily = FontFamily.Monospace,
            fontSize = size.sp,
        )

    fun label(size: Int = 11) =
        TextStyle(
            fontFamily = FontFamily.Monospace,
            fontSize = size.sp,
            letterSpacing = (size * 0.14f).sp,
        )
}

object WhelkSpacing {
    val hairline: Dp = 1.dp

    val accentRule: Dp = 2.dp

    val radius: Dp = 4.dp
    val tight: Dp = 4.dp
    val small: Dp = 8.dp
    val medium: Dp = 12.dp
    val large: Dp = 16.dp
    val gutter: Dp = 20.dp
    val readingMeasure: Dp = 720.dp

    // List density, shared with the other clients (WHK-1652). Keep these values
    // the same on Apple (WhelkMetrics) and Linux (whelk.css) so a list shows the
    // same number of rows on every client.
    val listRowVertical: Dp = 8.dp
    val listHeaderTop: Dp = 12.dp
    val listHeaderBottom: Dp = 4.dp
}

val LocalWhelkColors: ProvidableCompositionLocal<WhelkColors> =
    staticCompositionLocalOf { DarkColors }
val LocalWhelkTypography: ProvidableCompositionLocal<WhelkTypography> =
    staticCompositionLocalOf { WhelkTypography() }
val LocalWhelkDark: ProvidableCompositionLocal<Boolean> =
    staticCompositionLocalOf { true }
val LocalDiffPalette: ProvidableCompositionLocal<DiffPalette> =
    staticCompositionLocalOf { DiffPalette.DEFAULT }

object WhelkTheme {
    val colors: WhelkColors
        @Composable @ReadOnlyComposable
        get() = LocalWhelkColors.current
    val type: WhelkTypography
        @Composable @ReadOnlyComposable
        get() = LocalWhelkTypography.current
}

@Composable
fun WhelkTheme(
    dark: Boolean = isSystemInDarkTheme(),
    diffPalette: DiffPalette = DiffPalette.DEFAULT,
    content: @Composable () -> Unit,
) {
    val colors = if (dark) DarkColors else LightColors
    CompositionLocalProvider(
        LocalWhelkColors provides colors,
        LocalWhelkDark provides dark,
        LocalDiffPalette provides diffPalette,
        LocalWhelkTypography provides WhelkTypography(),
        LocalContentColor provides colors.foreground,
        LocalTextStyle provides
            TextStyle(fontFamily = Inter, fontSize = 17.sp, lineHeight = 26.sp, color = colors.foreground),
        content = content,
    )
}
