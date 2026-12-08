package app.whelk.ui.components

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import app.whelk.core.security.warning
import app.whelk.ui.theme.WhelkSpacing
import app.whelk.ui.theme.WhelkTheme
import uniffi.whelk_core.serverExposure

const val SERVER_EXPOSURE_WARNING_TAG = "server-exposure-warning"

@Composable
fun ServerExposureNotice(
    url: String,
    modifier: Modifier = Modifier,
) {
    if (url.isBlank()) return
    val exposure = serverExposure(url)
    val warning = exposure.warning(LocalContext.current) ?: return

    Row(
        modifier
            .testTag(SERVER_EXPOSURE_WARNING_TAG)
            .semantics(mergeDescendants = true) {},
        horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
    ) {
        StatusDot(
            color = WhelkTheme.colors.accent,
            modifier = Modifier.padding(top = 5.dp),
        )
        Text(
            text = warning,
            style = WhelkTheme.type.ui(13),
            color = WhelkTheme.colors.foreground,
        )
    }
}
