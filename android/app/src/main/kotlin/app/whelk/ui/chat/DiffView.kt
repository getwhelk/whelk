package app.whelk.ui.chat

import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp
import app.whelk.ui.theme.LocalDiffPalette
import app.whelk.ui.theme.WhelkSpacing
import app.whelk.ui.theme.WhelkTheme
import uniffi.whelk_core.PatchLineKind
import uniffi.whelk_core.classifyPatch

@Composable
internal fun PatchText(patch: String) {
    val lines = classifyPatch(patch)
    Column(
        modifier =
            Modifier
                .width(IntrinsicSize.Max)
                .horizontalScroll(rememberScrollState())
                .padding(vertical = WhelkSpacing.small),
    ) {
        lines.forEach { line ->
            Text(
                text = line.text,
                style = WhelkTheme.type.data(11),
                color = foregroundFor(line.kind),
                maxLines = 1,
                modifier =
                    Modifier
                        .fillMaxWidth()
                        .padding(horizontal = WhelkSpacing.medium),
            )
        }
    }
}

@Composable
private fun foregroundFor(kind: PatchLineKind): Color =
    when (kind) {
        PatchLineKind.HEADER, PatchLineKind.META -> WhelkTheme.colors.secondary
        PatchLineKind.ADDITION -> WhelkTheme.colors.diffAdded(LocalDiffPalette.current)
        PatchLineKind.DELETION -> WhelkTheme.colors.diffRemoved(LocalDiffPalette.current)
        PatchLineKind.CONTEXT -> WhelkTheme.colors.foreground
    }

@Composable
internal fun PatchPreview(patch: String) {
    Column(
        modifier =
            Modifier
                .fillMaxWidth()
                .heightIn(max = 220.dp)
                .verticalScroll(rememberScrollState()),
    ) {
        PatchText(patch)
    }
}
