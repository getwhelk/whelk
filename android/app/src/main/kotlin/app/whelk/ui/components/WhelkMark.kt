package app.whelk.ui.components

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import app.whelk.R
import app.whelk.ui.theme.WhelkTheme
import uniffi.whelk_core.MarkForm
import uniffi.whelk_core.markPath
import kotlin.math.min

@Composable
fun WhelkMark(
    modifier: Modifier = Modifier,
    size: Dp = 76.dp,
    form: MarkForm = MarkForm.FULL,
) {
    val points = remember(form) { markPath(form) }
    val ink = WhelkTheme.colors.foreground
    val label = stringResource(R.string.app_name)
    Canvas(
        modifier
            .size(size)
            .semantics { contentDescription = label },
    ) {
        if (points.size < 2) return@Canvas
        val side = min(this.size.width, this.size.height)
        val originX = (this.size.width - side) / 2f
        val originY = (this.size.height - side) / 2f
        val path = Path()
        points.forEachIndexed { index, point ->
            val at =
                Offset(
                    originX + point.x.toFloat() * side,
                    originY + point.y.toFloat() * side,
                )
            if (index == 0) path.moveTo(at.x, at.y) else path.lineTo(at.x, at.y)
        }
        drawPath(
            path = path,
            color = ink,
            style =
                Stroke(
                    width = (side / 48f).coerceAtLeast(1f),
                    cap = StrokeCap.Round,
                    join = StrokeJoin.Round,
                ),
        )
    }
}
