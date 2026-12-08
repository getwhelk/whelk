package app.whelk.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import app.whelk.R
import app.whelk.ui.components.HairlineDivider
import app.whelk.ui.components.SealPill
import app.whelk.ui.components.TextLink
import app.whelk.ui.theme.WhelkSpacing
import app.whelk.ui.theme.WhelkTheme
import kotlinx.coroutines.launch
import uniffi.whelk_core.BoardCard
import uniffi.whelk_core.boardCellItem
import uniffi.whelk_core.boardItemValue

@Composable
fun BoardScreen(
    projectId: String,
    load: suspend (String) -> List<BoardCard>,
    edit: suspend (BoardCard, Int, String) -> Unit,
    onBack: () -> Unit,
) {
    var cards by remember { mutableStateOf<List<BoardCard>>(emptyList()) }
    val scope = rememberCoroutineScope()
    LaunchedEffect(projectId) { cards = load(projectId) }
    val onEdit: (BoardCard, Int, String) -> Unit = { card, item, value ->
        scope.launch {
            edit(card, item, value)
            cards = load(projectId)
        }
    }
    Column(
        Modifier.fillMaxSize().background(WhelkTheme.colors.background).windowInsetsPadding(WindowInsets.safeDrawing),
    ) {
        Row(
            Modifier.fillMaxWidth().padding(WhelkSpacing.large),
            horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.medium),
        ) {
            TextLink(text = stringResource(R.string.back), onClick = onBack)
            Text(
                stringResource(R.string.board_title),
                style = WhelkTheme.type.ui(17),
                color = WhelkTheme.colors.foreground,
            )
        }
        HairlineDivider()
        if (cards.isEmpty()) {
            Text(
                stringResource(R.string.board_empty),
                style = WhelkTheme.type.ui(15),
                color = WhelkTheme.colors.foreground,
                modifier = Modifier.padding(WhelkSpacing.large),
            )
        }
        BoxWithConstraints {
            val columns = if (maxWidth < 600.dp) 1 else (maxWidth / 300.dp).toInt()
            LazyVerticalGrid(
                GridCells.Fixed(columns),
                Modifier.fillMaxSize().padding(WhelkSpacing.medium),
                horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.medium),
                verticalArrangement = Arrangement.spacedBy(WhelkSpacing.medium),
            ) {
                items(cards, key = { "${it.conversationId}/${it.cardId}" }) { card -> BoardCardView(card, onEdit) }
            }
        }
    }
}

@Composable
private fun BoardCardView(
    card: BoardCard,
    onEdit: (BoardCard, Int, String) -> Unit,
) {
    Column(
        Modifier
            .fillMaxWidth()
            .background(WhelkTheme.colors.surface)
            .border(WhelkSpacing.hairline, WhelkTheme.colors.hairlineEmphasis, RectangleShape)
            .padding(WhelkSpacing.medium),
        verticalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
    ) {
        Text(card.title, style = WhelkTheme.type.ui(17), color = WhelkTheme.colors.foreground)
        when (card.kind) {
            "checklist" ->
                card.items.forEachIndexed { index, item ->
                    Row(
                        Modifier.fillMaxWidth().clickable(role = Role.Checkbox) {
                            onEdit(card, index, boardItemValue(!item.done))
                        },
                        horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
                    ) {
                        Text(
                            if (item.done) "☑" else "☐",
                            style = WhelkTheme.type.ui(15),
                            color = if (item.done) WhelkTheme.colors.accent else WhelkTheme.colors.secondary,
                        )
                        Text(item.text, style = WhelkTheme.type.ui(15), color = WhelkTheme.colors.foreground)
                    }
                }
            "table" -> {
                Row(horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.medium)) {
                    card.columns.forEach {
                        Text(
                            it.uppercase(),
                            style = WhelkTheme.type.data(11),
                            color = WhelkTheme.colors.secondary,
                            modifier = Modifier.weight(1f),
                        )
                    }
                }
                card.rows.forEachIndexed { row, cells ->
                    Row(horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.medium)) {
                        cells.forEachIndexed { column, cell ->
                            BoardCell(cell, Modifier.weight(1f)) {
                                onEdit(
                                    card,
                                    boardCellItem(card.columns.size.toUInt(), row.toUInt(), column.toUInt()).toInt(),
                                    it,
                                )
                            }
                        }
                    }
                }
            }
            else -> {
                if (card.state.isNotEmpty()) SealPill(card.state)
                if (card.line.isNotEmpty()) {
                    Text(card.line, style = WhelkTheme.type.ui(15), color = WhelkTheme.colors.foreground)
                }
            }
        }
    }
}

@Composable
private fun BoardCell(
    text: String,
    modifier: Modifier,
    onCommit: (String) -> Unit,
) {
    var draft by remember(text) { mutableStateOf(text) }
    BasicTextField(
        value = draft,
        onValueChange = { draft = it },
        textStyle = WhelkTheme.type.ui(15).copy(color = WhelkTheme.colors.foreground),
        singleLine = true,
        keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
        keyboardActions = KeyboardActions(onDone = { if (draft != text) onCommit(draft) }),
        modifier = modifier,
    )
}
