package app.whelk.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import app.whelk.R
import app.whelk.ui.components.HairlineDivider
import app.whelk.ui.components.LedgerLabel
import app.whelk.ui.components.TextLink
import app.whelk.ui.theme.WhelkSpacing
import app.whelk.ui.theme.WhelkTheme
import uniffi.whelk_core.licensingAppLicense
import uniffi.whelk_core.licensingCopyright
import uniffi.whelk_core.licensingPlatformLicense
import uniffi.whelk_core.thirdPartyNotices

@Composable
fun LicensesScreen(onBack: () -> Unit) {
    val notices = remember { thirdPartyNotices().split("\n\n") }
    Column(
        Modifier
            .fillMaxSize()
            .background(WhelkTheme.colors.background)
            .windowInsetsPadding(WindowInsets.safeDrawing)
            .testTag("licenses-screen"),
    ) {
        Row(
            Modifier.padding(WhelkSpacing.large),
            horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.medium),
        ) {
            TextLink(text = stringResource(R.string.back), onClick = onBack)
            Text(
                text = stringResource(R.string.licenses_title),
                style = WhelkTheme.type.ui(20),
                color = WhelkTheme.colors.foreground,
            )
        }
        HairlineDivider()
        LazyColumn(
            contentPadding = PaddingValues(WhelkSpacing.large),
            verticalArrangement = Arrangement.spacedBy(WhelkSpacing.medium),
        ) {
            item {
                Text(licensingAppLicense(), style = WhelkTheme.type.ui(15), color = WhelkTheme.colors.foreground)
            }
            item {
                Text(licensingPlatformLicense(), style = WhelkTheme.type.ui(15), color = WhelkTheme.colors.foreground)
            }
            item {
                Text(licensingCopyright(), style = WhelkTheme.type.ui(13), color = WhelkTheme.colors.secondary)
            }
            item { LedgerLabel(stringResource(R.string.licenses_third_party)) }
            items(notices) { paragraph ->
                Text(paragraph, style = WhelkTheme.type.ui(13), color = WhelkTheme.colors.foreground)
            }
        }
    }
}
