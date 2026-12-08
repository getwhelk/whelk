package app.whelk.ui.components

import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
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
import uniffi.whelk_core.MarkForm

private const val TRUST_MARK = "Private by Whelk"

@Composable
fun PrivateByWhelkBadge(modifier: Modifier = Modifier) {
    Row(
        modifier
            .testTag("private-by-whelk-badge")
            .border(WhelkSpacing.hairline, WhelkTheme.colors.hairline)
            .padding(horizontal = 10.dp, vertical = 6.dp)
            .clearAndSetSemantics { contentDescription = TRUST_MARK },
        horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        WhelkMark(size = 16.dp, form = MarkForm.REDUCED)
        Text(
            text = TRUST_MARK,
            style = WhelkTheme.type.ui(13).copy(fontWeight = FontWeight.Medium),
            color = WhelkTheme.colors.foreground,
        )
    }
}
