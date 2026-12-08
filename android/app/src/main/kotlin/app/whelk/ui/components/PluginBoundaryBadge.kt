package app.whelk.ui.components

import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import app.whelk.ui.theme.WhelkSpacing
import app.whelk.ui.theme.WhelkTheme

private const val CLOUD_MARK = "cloud"

@Composable
fun PluginBoundaryBadge(
    boundary: String?,
    modifier: Modifier = Modifier,
) {
    when (boundary) {
        "local", "your_network" -> PrivateByWhelkBadge(modifier)
        "cloud" -> CloudBoundaryBadge(modifier)
    }
}

@Composable
private fun CloudBoundaryBadge(modifier: Modifier = Modifier) {
    Row(
        modifier
            .testTag("cloud-boundary-badge")
            .border(WhelkSpacing.hairline, WhelkTheme.colors.hairline)
            .padding(horizontal = 10.dp, vertical = 6.dp)
            .clearAndSetSemantics { contentDescription = CLOUD_MARK },
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            text = CLOUD_MARK,
            style = WhelkTheme.type.ui(13).copy(fontWeight = FontWeight.Medium),
            color = WhelkTheme.colors.foreground,
        )
    }
}
