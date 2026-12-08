package app.whelk.ui.chat

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Checkbox
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import app.whelk.R
import app.whelk.ui.components.TextLink
import app.whelk.ui.theme.WhelkSpacing
import app.whelk.ui.theme.WhelkTheme
import kotlinx.coroutines.launch
import uniffi.whelk_core.CouncilSeatOption
import uniffi.whelk_core.HubCouncilSeat
import uniffi.whelk_core.councilCost

/**
 * The start-a-council picker (WHK-608): pick the endpoints, turn peer review on
 * or off, name the chairman, and see the N times spend and N times egress
 * before the council runs.
 */
@Composable
fun CouncilPicker(
    prompt: String,
    loadSeats: suspend () -> List<CouncilSeatOption>,
    onStart: suspend (List<HubCouncilSeat>, Boolean, String?) -> Boolean,
    onCancel: () -> Unit,
) {
    val scope = rememberCoroutineScope()
    var seats by remember { mutableStateOf<List<CouncilSeatOption>>(emptyList()) }
    var loaded by remember { mutableStateOf(false) }
    var selected by remember { mutableStateOf(setOf<String>()) }
    var review by remember { mutableStateOf(false) }
    var chairman by remember { mutableStateOf<String?>(null) }
    var starting by remember { mutableStateOf(false) }

    androidx.compose.runtime.LaunchedEffect(Unit) {
        seats = loadSeats()
        loaded = true
    }

    val cloudCount = seats.count { it.server in selected && it.exposure.lowercase() == "cloud" }
    val cost = councilCost(selected.size.toUInt(), cloudCount.toUInt(), review, chairman != null)

    Column(
        modifier = Modifier.fillMaxWidth().padding(WhelkSpacing.large),
        verticalArrangement = Arrangement.spacedBy(WhelkSpacing.medium),
    ) {
        Text(
            stringResource(R.string.start_council),
            style = WhelkTheme.type.ui(17),
            color = WhelkTheme.colors.foreground,
        )
        if (prompt.isEmpty()) {
            Text(
                stringResource(R.string.council_needs_prompt),
                style = WhelkTheme.type.ui(13),
                color = WhelkTheme.colors.secondary,
            )
        }
        if (loaded && seats.isEmpty()) {
            Text(
                stringResource(R.string.council_no_endpoints),
                style = WhelkTheme.type.ui(13),
                color = WhelkTheme.colors.secondary,
            )
        }
        seats.forEach { seat ->
            Row(
                modifier =
                    Modifier
                        .fillMaxWidth()
                        .clickable(enabled = seat.models.isNotEmpty()) {
                            selected =
                                if (seat.server in selected) {
                                    if (chairman == seat.server) chairman = (selected - seat.server).firstOrNull()
                                    selected - seat.server
                                } else {
                                    if (chairman == null) chairman = seat.server
                                    selected + seat.server
                                }
                        },
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
            ) {
                Checkbox(checked = seat.server in selected, onCheckedChange = null)
                Column(Modifier.weight(1f)) {
                    Text(seat.server, style = WhelkTheme.type.data(14), color = WhelkTheme.colors.foreground)
                    seat.models.firstOrNull()?.let {
                        Text(it, style = WhelkTheme.type.data(11), color = WhelkTheme.colors.secondary)
                    }
                }
                val isCloud = seat.exposure.lowercase() == "cloud"
                Text(
                    seat.exposure.uppercase(),
                    style = WhelkTheme.type.label(10),
                    color = if (isCloud) WhelkTheme.colors.work else WhelkTheme.colors.secondary,
                )
            }
        }
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                stringResource(R.string.council_peer_review),
                style = WhelkTheme.type.ui(15),
                color = WhelkTheme.colors.foreground,
                modifier = Modifier.weight(1f),
            )
            Switch(checked = review, onCheckedChange = { review = it })
        }
        if (selected.isNotEmpty()) {
            Text(
                stringResource(R.string.council_chairman),
                style = WhelkTheme.type.label(11),
                color = WhelkTheme.colors.secondary,
            )
            Row(horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.small)) {
                seats.filter { it.server in selected }.forEach { seat ->
                    Text(
                        seat.server,
                        style = WhelkTheme.type.data(13),
                        color = if (chairman == seat.server) WhelkTheme.colors.accent else WhelkTheme.colors.secondary,
                        modifier = Modifier.clickable { chairman = seat.server },
                    )
                }
            }
        }
        Text(
            stringResource(
                R.string.council_cost_summary,
                cost.callMultiplier.toInt(),
                cost.cloudSeats.toInt(),
            ),
            style = WhelkTheme.type.ui(13),
            color = WhelkTheme.colors.secondary,
        )
        Row(horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.medium)) {
            TextLink(text = stringResource(R.string.cancel), onClick = onCancel)
            Spacer(Modifier.weight(1f))
            TextLink(
                text = stringResource(R.string.council_start),
                onClick = {
                    if (starting || selected.isEmpty() || prompt.isEmpty()) return@TextLink
                    val picks =
                        seats
                            .filter { it.server in selected }
                            .mapNotNull { seat ->
                                seat.models.firstOrNull()?.let { HubCouncilSeat(seat.server, it) }
                            }
                    if (picks.isEmpty()) return@TextLink
                    starting = true
                    scope.launch {
                        if (!onStart(picks, review, chairman)) starting = false
                    }
                },
            )
        }
    }
    Spacer(Modifier.padding(4.dp))
}
