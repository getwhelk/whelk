package app.whelk.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import app.whelk.R
import app.whelk.core.storage.SecretStore
import app.whelk.settings.WhelkSettings
import app.whelk.ui.components.HairlineDivider
import app.whelk.ui.components.LedgerLabel
import app.whelk.ui.components.OutlineButton
import app.whelk.ui.theme.WhelkSpacing
import app.whelk.ui.theme.WhelkTheme
import uniffi.whelk_core.RosterSeat
import uniffi.whelk_core.RosterStatus
import uniffi.whelk_core.SeatStage
import uniffi.whelk_core.checkRosterSeat
import uniffi.whelk_core.seatLeaseGraceSeconds
import uniffi.whelk_core.seatStage
import java.text.DateFormat
import java.util.Date

@Composable
fun SeatStatusSection(
    secrets: SecretStore,
    settings: WhelkSettings,
    onJoin: () -> Unit,
    modifier: Modifier = Modifier,
    onInvite: (() -> Unit)? = null,
) {
    val status by remember { mutableStateOf(readStatus(secrets, settings)) }

    Column(modifier) {
        LedgerLabel(stringResource(R.string.seat_section), Modifier.padding(WhelkSpacing.large))
        HairlineDivider()

        Column(
            Modifier.padding(WhelkSpacing.large),
            verticalArrangement = Arrangement.spacedBy(WhelkSpacing.medium),
        ) {
            when (val current = status) {
                is RosterStatus.Valid -> RosterSeatBody(current.seat)

                is RosterStatus.Invalid ->
                    Text(
                        text = stringResource(R.string.seat_invalid),
                        style = WhelkTheme.type.ui(15),
                        color = WhelkTheme.colors.foreground,
                    )

                null ->
                    Text(
                        text = stringResource(R.string.seat_absent),
                        style = WhelkTheme.type.ui(15),
                        color = WhelkTheme.colors.foreground,
                    )
            }

            OutlineButton(label = stringResource(R.string.seat_join), onClick = onJoin)
            onInvite?.let { OutlineButton(label = stringResource(R.string.seat_invite), onClick = it) }
        }
    }
}

@Composable
private fun RosterSeatBody(seat: RosterSeat) {
    Text(
        text = stringResource(R.string.seat_holder, seat.lease.sub),
        style = WhelkTheme.type.ui(15),
        color = WhelkTheme.colors.foreground,
    )
    Text(
        text = stringResource(R.string.seat_renews, localDate(seat.lease.exp)),
        style = WhelkTheme.type.ui(15),
        color = WhelkTheme.colors.foreground,
    )
    val now = remember { System.currentTimeMillis() / 1000 }
    when (val stage = seatStage(seat.withinGrace, seat.lease.exp, now)) {
        is SeatStage.Grace ->
            Text(
                text = stringResource(R.string.seat_grace_warning, localDate(seat.lease.exp + seatLeaseGraceSeconds())),
                style = WhelkTheme.type.ui(15),
                color = WhelkTheme.colors.failure,
            )
        is SeatStage.PreLapse ->
            Text(
                text =
                    pluralStringResource(
                        R.plurals.seat_pre_lapse,
                        stage.days.toInt(),
                        stage.days.toInt(),
                    ),
                style = WhelkTheme.type.ui(15),
                color = WhelkTheme.colors.failure,
            )
        else -> {}
    }
}

private fun readStatus(
    secrets: SecretStore,
    settings: WhelkSettings,
): RosterStatus? {
    val deviceKey = secrets.seatDeviceKey() ?: return null
    val lease = secrets.seatLeaseToken() ?: return null
    val now = System.currentTimeMillis() / 1000
    val highestSeen = settings.seatHighWater
    settings.bumpSeatHighWater(now)
    return checkRosterSeat(lease, deviceKey, now, highestSeen)
}

private fun localDate(epoch: Long): String = DateFormat.getDateInstance(DateFormat.MEDIUM).format(Date(epoch * 1000))
