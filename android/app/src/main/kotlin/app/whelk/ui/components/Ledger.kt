package app.whelk.ui.components

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.material3.Text
import androidx.compose.material3.minimumInteractiveComponentSize
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.unit.dp
import app.whelk.ui.theme.WhelkSpacing
import app.whelk.ui.theme.WhelkTheme

@Composable
fun HairlineDivider(modifier: Modifier = Modifier) {
    Box(
        modifier
            .fillMaxWidth()
            .height(WhelkSpacing.hairline)
            .background(WhelkTheme.colors.hairline),
    )
}

@Composable
fun LedgerCard(
    modifier: Modifier = Modifier,
    content: @Composable () -> Unit,
) {
    Box(
        modifier
            .background(WhelkTheme.colors.surface, RectangleShape)
            .border(WhelkSpacing.hairline, WhelkTheme.colors.hairlineEmphasis, RectangleShape),
    ) {
        content()
    }
}

@Composable
fun LedgerLabel(
    text: String,
    modifier: Modifier = Modifier,
) {
    Text(
        text = text.uppercase(),
        style = WhelkTheme.type.label(),
        color = WhelkTheme.colors.secondary,
        modifier = modifier,
    )
}

@Composable
fun LedgerRow(
    selected: Boolean = false,
    onClick: (() -> Unit)? = null,
    modifier: Modifier = Modifier,
    role: Role = Role.RadioButton,
    checked: Boolean = false,
    content: @Composable () -> Unit,
) {
    Row(
        modifier
            .fillMaxWidth()
            .background(
                if (selected) WhelkTheme.colors.background else Color.Transparent,
                RectangleShape,
            ).then(
                if (onClick != null) {
                    Modifier
                        .minimumInteractiveComponentSize()
                        .then(ledgerRowAction(role, selected, checked, onClick))
                } else {
                    Modifier.semantics { }
                },
            ),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(
            Modifier
                .width(WhelkSpacing.accentRule)
                .height(44.dp)
                .background(if (selected) WhelkTheme.colors.accent else Color.Transparent),
        )
        Box(Modifier.padding(horizontal = WhelkSpacing.large, vertical = WhelkSpacing.medium)) {
            content()
        }
    }
}

private fun ledgerRowAction(
    role: Role,
    selected: Boolean,
    checked: Boolean,
    onClick: () -> Unit,
): Modifier =
    when (role) {
        Role.RadioButton -> Modifier.selectable(selected = selected, onClick = onClick, role = role)
        Role.Switch, Role.Checkbox ->
            Modifier.toggleable(value = checked, onValueChange = { onClick() }, role = role)
        else -> Modifier.clickable(onClick = onClick, role = role)
    }

@Composable
fun isLargeText(): Boolean = LocalDensity.current.fontScale >= LARGE_TEXT_SCALE

private const val LARGE_TEXT_SCALE = 1.5f

@Composable
fun AccentButton(
    label: String,
    onClick: () -> Unit,
    enabled: Boolean = true,
    modifier: Modifier = Modifier,
    contentDescription: String? = null,
) {
    Box(
        modifier
            .minimumInteractiveComponentSize()
            .background(
                if (enabled) WhelkTheme.colors.accent else WhelkTheme.colors.hairline,
                RoundedCornerShape(WhelkSpacing.radius),
            ).clickable(enabled = enabled, onClick = onClick, role = Role.Button)
            .then(
                if (contentDescription != null) {
                    Modifier.semantics { this.contentDescription = contentDescription }
                } else {
                    Modifier
                },
            ).padding(horizontal = WhelkSpacing.gutter, vertical = WhelkSpacing.medium),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            text = label,
            style = WhelkTheme.type.ui(15),
            color =
                if (enabled) {
                    WhelkTheme.colors.accentText
                } else {
                    WhelkTheme.colors.secondary
                },
        )
    }
}

@Composable
fun OutlineButton(
    label: String,
    onClick: () -> Unit,
    enabled: Boolean = true,
    destructive: Boolean = false,
    preferred: Boolean = false,
    modifier: Modifier = Modifier,
) {
    val edge =
        when {
            destructive -> WhelkTheme.colors.failure
            preferred -> WhelkTheme.colors.accent
            else -> WhelkTheme.colors.hairlineEmphasis
        }
    val edgeWidth = if (preferred) 2.dp else WhelkSpacing.hairline
    Box(
        modifier
            .minimumInteractiveComponentSize()
            .border(edgeWidth, edge, RectangleShape)
            .clickable(enabled = enabled, onClick = onClick, role = Role.Button)
            .padding(horizontal = WhelkSpacing.large, vertical = WhelkSpacing.medium),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            text = label,
            style = WhelkTheme.type.ui(15),
            color =
                when {
                    !enabled -> WhelkTheme.colors.secondary
                    destructive -> WhelkTheme.colors.failure
                    else -> WhelkTheme.colors.foreground
                },
        )
    }
}

@Composable
fun TextLink(
    text: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    color: Color = WhelkTheme.colors.accent,
    size: Int = 15,
) {
    Text(
        text = text,
        style = WhelkTheme.type.ui(size),
        color = color,
        modifier =
            modifier
                .clickable(enabled = enabled, onClick = onClick, role = Role.Button)
                .minimumInteractiveComponentSize(),
    )
}

@Composable
fun SealPill(
    text: String,
    modifier: Modifier = Modifier,
) {
    Box(
        modifier
            .background(WhelkTheme.colors.seal, RoundedCornerShape(WhelkSpacing.radius))
            .padding(horizontal = WhelkSpacing.small, vertical = WhelkSpacing.tight)
            .semantics { stateDescription = text },
    ) {
        Text(text = text, style = WhelkTheme.type.label(10), color = WhelkTheme.colors.sealText)
    }
}

@Composable
fun ManagedNotice(
    text: String,
    tag: String,
    modifier: Modifier = Modifier,
) {
    Text(
        text = text,
        style = WhelkTheme.type.ui(13),
        color = WhelkTheme.colors.foreground,
        modifier = modifier.padding(WhelkSpacing.large).testTag(tag),
    )
}

@Composable
fun StatusDot(
    color: Color,
    modifier: Modifier = Modifier,
    description: String? = null,
) {
    Box(
        modifier
            .size(8.dp)
            .background(color, RectangleShape)
            .semantics { description?.let { contentDescription = it } },
    )
}

@Composable
fun LedgerTextField(
    value: String,
    onValueChange: (String) -> Unit,
    placeholder: String,
    modifier: Modifier = Modifier,
    label: String? = null,
    singleLine: Boolean = true,
    mono: Boolean = false,
    keyboardType: KeyboardType = KeyboardType.Text,
    visualTransformation: VisualTransformation = VisualTransformation.None,
) {
    Box(
        modifier
            .fillMaxWidth()
            .background(WhelkTheme.colors.surface, RectangleShape)
            .border(WhelkSpacing.hairline, WhelkTheme.colors.hairlineEmphasis, RectangleShape)
            .padding(horizontal = WhelkSpacing.medium, vertical = WhelkSpacing.medium)
            .semantics { contentDescription = label ?: placeholder },
    ) {
        if (value.isEmpty()) {
            Text(
                text = placeholder,
                style = if (mono) WhelkTheme.type.data(14) else WhelkTheme.type.ui(16),
                color = WhelkTheme.colors.secondary,
            )
        }
        BasicTextField(
            value = value,
            onValueChange = onValueChange,
            singleLine = singleLine,
            textStyle =
                (if (mono) WhelkTheme.type.data(14) else WhelkTheme.type.ui(16))
                    .copy(color = WhelkTheme.colors.foreground),
            cursorBrush = SolidColor(WhelkTheme.colors.accent),
            visualTransformation = visualTransformation,
            keyboardOptions =
                androidx.compose.foundation.text.KeyboardOptions(
                    keyboardType = keyboardType,
                ),
            modifier = Modifier.fillMaxWidth(),
        )
    }
}

@Composable
fun LedgerSection(
    title: String,
    modifier: Modifier = Modifier,
    content: @Composable () -> Unit,
) {
    Column(modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(WhelkSpacing.small)) {
        LedgerLabel(title, Modifier.padding(horizontal = WhelkSpacing.large))
        HairlineDivider()
        content()
    }
}

@Composable
fun ModelSelector(
    models: List<String>,
    selected: String?,
    onSelect: (String) -> Unit,
    modifier: Modifier = Modifier,
) {
    if (models.isEmpty()) return
    Column(modifier.fillMaxWidth()) {
        models.forEach { id ->
            LedgerRow(
                selected = id == selected,
                onClick = { onSelect(id) },
            ) {
                Text(
                    text = id,
                    style = WhelkTheme.type.data(14),
                    color = WhelkTheme.colors.foreground,
                )
            }
        }
    }
}
