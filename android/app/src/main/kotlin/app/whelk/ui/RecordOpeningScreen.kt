package app.whelk.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import app.whelk.R
import app.whelk.settings.WhelkSettings
import app.whelk.ui.theme.WhelkSpacing
import app.whelk.ui.theme.WhelkTheme
import uniffi.whelk_core.AppearanceChoice

@Composable
fun RecordOpeningScreen(settings: WhelkSettings) {
    val appearance by settings.appearance.collectAsStateWithLifecycle()
    val systemDark = isSystemInDarkTheme()
    val dark =
        when (appearance) {
            AppearanceChoice.DARK -> true
            AppearanceChoice.PAPER -> false
            AppearanceChoice.SYSTEM -> systemDark
        }
    WhelkTheme(dark = dark) {
        Column(
            Modifier
                .fillMaxSize()
                .background(WhelkTheme.colors.background)
                .windowInsetsPadding(WindowInsets.safeDrawing)
                .padding(WhelkSpacing.large)
                .testTag("record-opening"),
            verticalArrangement = Arrangement.spacedBy(WhelkSpacing.medium, Alignment.CenterVertically),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Text(
                text = stringResource(R.string.app_name),
                style = WhelkTheme.type.display(28),
                color = WhelkTheme.colors.foreground,
            )
            Text(
                text = stringResource(R.string.record_opening),
                style = WhelkTheme.type.ui(15),
                color = WhelkTheme.colors.foreground,
            )
        }
    }
}
