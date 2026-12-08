package app.whelk.ui

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.scale
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.res.vectorResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.unit.dp
import app.whelk.R
import app.whelk.quick.NewChatWidget
import app.whelk.settings.AppIcon
import app.whelk.settings.AppIconSwitch
import app.whelk.ui.components.HairlineDivider
import app.whelk.ui.components.LedgerLabel
import app.whelk.ui.components.LedgerRow
import app.whelk.ui.components.WhelkMark
import app.whelk.ui.theme.WhelkSpacing
import app.whelk.ui.theme.WhelkTheme

@Composable
fun AppIconSection() {
    val context = LocalContext.current
    var current by remember { mutableStateOf(AppIconSwitch.installed(context)) }

    LedgerLabel(stringResource(R.string.app_icon_section), Modifier.padding(WhelkSpacing.large))
    HairlineDivider()
    AppIcon.entries.forEach { icon ->
        LedgerRow(
            selected = icon == current,
            onClick = {
                if (icon != current) {
                    AppIconSwitch.apply(context, icon)
                    current = AppIconSwitch.installed(context)
                    NewChatWidget.refresh(context)
                }
            },
        ) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.medium),
            ) {
                AppIconThumbnail(icon)
                Text(
                    text = stringResource(icon.label),
                    style = WhelkTheme.type.ui(17),
                    color = WhelkTheme.colors.foreground,
                )
            }
        }
        HairlineDivider()
    }
    Text(
        text = stringResource(R.string.app_icon_footnote),
        style = WhelkTheme.type.ui(15),
        color = WhelkTheme.colors.foreground,
        modifier = Modifier.padding(WhelkSpacing.large),
    )
}

@Composable
private fun AppIconThumbnail(icon: AppIcon) {
    val shape = RoundedCornerShape(10.dp)
    Box(
        Modifier
            .size(44.dp)
            .clip(shape)
            .background(WhelkTheme.colors.background, shape)
            .border(WhelkSpacing.hairline, WhelkTheme.colors.hairline, shape)
            .clearAndSetSemantics { },
        contentAlignment = Alignment.Center,
    ) {
        when (icon) {
            AppIcon.MARK -> WhelkMark(size = 28.dp)
            AppIcon.TUCK ->
                Image(
                    imageVector = ImageVector.vectorResource(R.drawable.ic_tuck_foreground),
                    contentDescription = null,
                    contentScale = ContentScale.Fit,
                    modifier = Modifier.fillMaxSize().scale(ADAPTIVE_ZOOM),
                )
        }
    }
}

private const val ADAPTIVE_ZOOM = 108f / 66f

private val AppIcon.label: Int
    get() =
        when (this) {
            AppIcon.MARK -> R.string.app_icon_mark
            AppIcon.TUCK -> R.string.app_icon_tuck
        }
