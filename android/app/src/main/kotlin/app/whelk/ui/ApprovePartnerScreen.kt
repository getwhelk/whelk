package app.whelk.ui

import android.content.Context
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import app.whelk.R
import app.whelk.core.adapter.AdapterError
import app.whelk.core.adapter.AdapterException
import app.whelk.core.adapter.RenewableGrant
import app.whelk.core.adapter.ServedModel
import app.whelk.ui.components.AccentButton
import app.whelk.ui.components.LedgerLabel
import app.whelk.ui.components.LedgerRow
import app.whelk.ui.components.LedgerTextField
import app.whelk.ui.components.OutlineButton
import app.whelk.ui.components.SealPill
import app.whelk.ui.theme.WhelkSpacing
import app.whelk.ui.theme.WhelkTheme
import kotlinx.coroutines.launch
import uniffi.whelk_core.qrModules

@Composable
fun ApprovePartnerScreen(
    serverName: String,
    loadModels: suspend () -> Result<List<ServedModel>>,
    mint: suspend (
        partner: String,
        models: List<String>,
        ratePerMin: Int,
        expiresSeconds: Int,
        renewable: Boolean,
    ) -> Result<String>,
    loadGrants: suspend () -> Result<List<RenewableGrant>>,
    revoke: suspend (id: String) -> Result<Unit>,
    onBack: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val scope = rememberCoroutineScope()
    val context = LocalContext.current
    var partner by remember { mutableStateOf("") }
    var rate by remember { mutableStateOf("0") }
    var expires by remember { mutableStateOf("24") }
    var renewable by remember { mutableStateOf(false) }
    var models by remember { mutableStateOf<List<ServedModel>>(emptyList()) }
    var picked by remember { mutableStateOf<Set<String>>(emptySet()) }
    var loading by remember { mutableStateOf(true) }
    var busy by remember { mutableStateOf(false) }
    var grant by remember { mutableStateOf<String?>(null) }
    var problem by remember { mutableStateOf<String?>(null) }
    var grants by remember { mutableStateOf<List<RenewableGrant>>(emptyList()) }
    var grantsProblem by remember { mutableStateOf<String?>(null) }
    var revoking by remember { mutableStateOf<RenewableGrant?>(null) }
    val grantsFailed = stringResource(R.string.approve_partner_grants_failed)

    suspend fun reloadGrants() {
        loadGrants()
            .onSuccess {
                grants = it
                grantsProblem = null
            }.onFailure { grantsProblem = grantsFailed }
    }

    LaunchedEffect(Unit) { reloadGrants() }

    revoking?.let { grant ->
        AlertDialog(
            onDismissRequest = { revoking = null },
            confirmButton = {
                TextButton(onClick = {
                    revoking = null
                    scope.launch {
                        revoke(grant.id)
                            .onSuccess { reloadGrants() }
                            .onFailure { grantsProblem = partnerFailureSentence(it, context) }
                    }
                }) { Text(stringResource(R.string.approve_partner_revoke)) }
            },
            dismissButton = {
                TextButton(onClick = { revoking = null }) { Text(stringResource(R.string.cancel)) }
            },
            title = { Text(stringResource(R.string.approve_partner_revoke_title, grant.partner)) },
            text = { Text(stringResource(R.string.approve_partner_revoke_body)) },
        )
    }

    LaunchedEffect(Unit) {
        loadModels()
            .onSuccess { models = it }
            .onFailure { problem = "The model list could not be read." }
        loading = false
    }

    Column(
        modifier
            .fillMaxSize()
            .background(WhelkTheme.colors.background)
            .windowInsetsPadding(WindowInsets.safeDrawing)
            .verticalScroll(rememberScrollState())
            .padding(WhelkSpacing.large),
    ) {
        Text(
            stringResource(R.string.approve_partner_title),
            style = WhelkTheme.type.title(20),
            color = WhelkTheme.colors.foreground,
        )

        val shown = grant
        if (shown != null) {
            Text(
                stringResource(R.string.approve_partner_scan, serverName),
                style = WhelkTheme.type.ui(15),
                color = WhelkTheme.colors.foreground,
                modifier = Modifier.padding(top = WhelkSpacing.medium),
            )
            PartnerQr(shown, Modifier.padding(top = WhelkSpacing.medium))
            Text(
                shown,
                style = WhelkTheme.type.data(13),
                color = WhelkTheme.colors.secondary,
                modifier = Modifier.padding(top = WhelkSpacing.medium),
            )
            Text(
                stringResource(
                    if (renewable) R.string.approve_partner_renewable_result else R.string.approve_partner_irrevocable,
                ),
                style = WhelkTheme.type.ui(13),
                color = WhelkTheme.colors.foreground,
                modifier = Modifier.padding(top = WhelkSpacing.medium),
            )
            RenewableGrantList(grants, grantsProblem) { revoking = it }
            AccentButton(
                label = stringResource(R.string.done),
                onClick = onBack,
                modifier = Modifier.fillMaxWidth().padding(top = WhelkSpacing.large),
            )
            return@Column
        }

        Text(
            stringResource(R.string.approve_partner_intro, serverName),
            style = WhelkTheme.type.ui(15),
            color = WhelkTheme.colors.foreground,
            modifier = Modifier.padding(top = WhelkSpacing.medium),
        )

        LedgerLabel(stringResource(R.string.approve_partner_field), Modifier.padding(top = WhelkSpacing.medium))
        LedgerTextField(
            value = partner,
            onValueChange = { partner = it },
            placeholder = stringResource(R.string.approve_partner_name),
        )

        LedgerLabel(stringResource(R.string.approve_partner_rate), Modifier.padding(top = WhelkSpacing.medium))
        LedgerTextField(
            value = rate,
            onValueChange = { rate = it },
            placeholder = "0",
            keyboardType = KeyboardType.Number,
        )

        LedgerLabel(stringResource(R.string.approve_partner_expires), Modifier.padding(top = WhelkSpacing.medium))
        LedgerTextField(
            value = expires,
            onValueChange = { expires = it },
            placeholder = "24",
            keyboardType = KeyboardType.Number,
        )

        LedgerRow(
            selected = renewable,
            onClick = { renewable = !renewable },
            role = Role.Checkbox,
            checked = renewable,
            modifier = Modifier.padding(top = WhelkSpacing.medium),
        ) {
            Text(
                (if (renewable) "✓  " else "    ") + stringResource(R.string.approve_partner_renewable),
                style = WhelkTheme.type.ui(15),
                color = WhelkTheme.colors.foreground,
            )
        }
        Text(
            stringResource(R.string.approve_partner_renewable_detail),
            style = WhelkTheme.type.ui(13),
            color = WhelkTheme.colors.foreground,
        )

        LedgerLabel(stringResource(R.string.approve_partner_models), Modifier.padding(top = WhelkSpacing.medium))
        when {
            loading ->
                Text(
                    stringResource(R.string.approve_partner_reading),
                    style = WhelkTheme.type.ui(15),
                    color = WhelkTheme.colors.foreground,
                )
            models.isEmpty() ->
                Text(
                    stringResource(R.string.approve_partner_no_models),
                    style = WhelkTheme.type.ui(15),
                    color = WhelkTheme.colors.foreground,
                )
            else ->
                models.forEach { model ->
                    val on = picked.contains(model.id)
                    LedgerRow(
                        selected = on,
                        onClick = { picked = if (on) picked - model.id else picked + model.id },
                        role = Role.Checkbox,
                        checked = on,
                    ) {
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            Text(
                                (if (on) "✓  " else "    ") + model.id,
                                style = WhelkTheme.type.ui(15),
                                color = WhelkTheme.colors.foreground,
                            )
                            if (model.cloud) {
                                Spacer(Modifier.width(WhelkSpacing.small))
                                SealPill(text = stringResource(R.string.cloud_badge))
                            }
                        }
                    }
                }
        }

        problem?.let {
            Text(
                it,
                style = WhelkTheme.type.ui(15),
                color = WhelkTheme.colors.failure,
                modifier = Modifier.padding(top = WhelkSpacing.medium),
            )
        }

        AccentButton(
            label = if (busy) "Minting…" else "Mint the grant",
            onClick = {
                val ratePerMin = rate.trim().toIntOrNull()
                val hours = expires.trim().toIntOrNull()
                when {
                    partner.trim().isEmpty() -> problem = "Name the partner app this grant is for."
                    picked.isEmpty() -> problem = "Pick at least one model the partner may call."
                    ratePerMin == null || ratePerMin < 0 ->
                        problem =
                            "The rate is a whole number of calls a minute, or 0."
                    hours == null || hours < 1 -> problem = "The expiry is a whole number of hours, at least 1."
                    hours > 720 -> problem = "A grant lasts 720 hours (30 days) at most."
                    else -> {
                        problem = null
                        busy = true
                        scope.launch {
                            mint(
                                partner.trim(),
                                models.filter { picked.contains(it.id) }.map { it.id },
                                ratePerMin,
                                hours * 3600,
                                renewable,
                            ).onSuccess {
                                grant = it
                                if (renewable) reloadGrants()
                            }.onFailure { problem = partnerFailureSentence(it, context) }
                            busy = false
                        }
                    }
                }
            },
            enabled = !busy,
            modifier = Modifier.fillMaxWidth().padding(top = WhelkSpacing.large),
        )

        RenewableGrantList(grants, grantsProblem) { revoking = it }
    }
}

@Composable
private fun RenewableGrantList(
    grants: List<RenewableGrant>,
    problem: String?,
    onRevoke: (RenewableGrant) -> Unit,
) {
    LedgerLabel(stringResource(R.string.approve_partner_grants), Modifier.padding(top = WhelkSpacing.large))
    if (grants.isEmpty()) {
        Text(
            stringResource(R.string.approve_partner_no_grants),
            style = WhelkTheme.type.ui(15),
            color = WhelkTheme.colors.foreground,
        )
    }
    grants.forEach { grant ->
        Row(
            verticalAlignment = Alignment.CenterVertically,
            modifier = Modifier.fillMaxWidth().padding(top = WhelkSpacing.small),
        ) {
            Column(Modifier.weight(1f)) {
                Text(grant.partner, style = WhelkTheme.type.ui(15), color = WhelkTheme.colors.foreground)
                Text(
                    grant.allowedModels.joinToString(", "),
                    style = WhelkTheme.type.data(11),
                    color = WhelkTheme.colors.secondary,
                )
            }
            OutlineButton(label = stringResource(R.string.approve_partner_revoke), onClick = { onRevoke(grant) })
        }
    }
    problem?.let {
        Text(it, style = WhelkTheme.type.ui(15), color = WhelkTheme.colors.failure)
    }
}

private fun partnerFailureSentence(
    cause: Throwable,
    context: Context,
): String {
    val error = (cause as? AdapterException)?.error
    (error as? AdapterError.Http)?.serverMessage?.takeIf { it.isNotEmpty() }?.let { return it }
    return error?.userMessage(context) ?: "The mint did not finish. Try again."
}

@Composable
internal fun PartnerQr(
    text: String,
    modifier: Modifier = Modifier,
) {
    val code = remember(text) { qrModules(text) } ?: return
    Canvas(modifier.size(240.dp)) {
        val modules = code.width.toInt()
        val quiet = 4
        val side = (modules + quiet * 2).toFloat()
        val scale = size.minDimension / side
        drawRect(Color.White)
        for (y in 0 until modules) {
            for (x in 0 until modules) {
                if (code.dark[y * modules + x]) {
                    drawRect(
                        Color.Black,
                        topLeft = Offset((x + quiet) * scale, (y + quiet) * scale),
                        size = Size(scale, scale),
                    )
                }
            }
        }
    }
}
