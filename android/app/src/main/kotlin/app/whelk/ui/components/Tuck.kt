package app.whelk.ui.components

import android.content.res.Configuration
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.sizeIn
import androidx.compose.foundation.layout.width
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.vectorResource
import androidx.compose.ui.unit.Dp
import app.whelk.R
import app.whelk.ui.theme.LocalWhelkDark

@Composable
fun Tuck(
    width: Dp,
    modifier: Modifier = Modifier,
    flexible: Boolean = false,
) {
    val dark = LocalWhelkDark.current
    val context = LocalContext.current
    val current = LocalConfiguration.current
    val figure =
        remember(context, current, dark) {
            val configuration = Configuration(current)
            val night = if (dark) Configuration.UI_MODE_NIGHT_YES else Configuration.UI_MODE_NIGHT_NO
            configuration.uiMode = (configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK.inv()) or night
            val resources = context.createConfigurationContext(configuration).resources
            ImageVector.vectorResource(null, resources, R.drawable.tuck)
        }
    val sizing =
        if (flexible) {
            modifier.sizeIn(maxWidth = width, maxHeight = width)
        } else {
            modifier.width(width).aspectRatio(figure.defaultWidth / figure.defaultHeight)
        }
    Image(
        imageVector = figure,
        contentDescription = null,
        contentScale = ContentScale.Fit,
        modifier = sizing,
    )
}
