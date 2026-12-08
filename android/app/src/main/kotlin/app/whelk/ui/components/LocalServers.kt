package app.whelk.ui.components

import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.material3.minimumInteractiveComponentSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import app.whelk.R
import app.whelk.core.discovery.LocalServerDiscovery
import app.whelk.ui.theme.WhelkSpacing
import app.whelk.ui.theme.WhelkTheme
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

@Composable
fun LocalServers(
    typed: String,
    onPick: (String, String) -> Unit,
) {
    var looking by remember { mutableStateOf(false) }
    var found by remember { mutableStateOf<List<LocalServerDiscovery.Candidate>?>(null) }
    val scope = rememberCoroutineScope()

    val host = hostOf(typed)
    LedgerLabel(stringResource(R.string.local_servers_title))
    TextLink(
        text =
            when {
                looking -> "Looking"
                host == null -> "Look for servers on your network"
                else -> "Look for servers on your network and $host"
            },
        color = WhelkTheme.colors.accent,
        modifier = Modifier.testTag("setup-find-servers"),
        enabled = !looking,
        onClick = {
            looking = true
            found = null
            scope.launch {
                val typedHits =
                    if (host != null) {
                        withContext(Dispatchers.IO) {
                            LocalServerDiscovery.sweep(
                                host,
                                LocalServerDiscovery.httpProbe,
                                LocalServerDiscovery.httpIdentity,
                            )
                        }
                    } else {
                        emptyList()
                    }
                val lanHits = LocalServerDiscovery.sweepLan(LocalServerDiscovery.lanIdentity)
                found = (typedHits + lanHits).distinctBy { it.baseUrl }
                looking = false
            }
        },
    )

    found?.let { candidates ->
        if (candidates.isEmpty()) {
            Text(
                stringResource(R.string.local_servers_none),
                style = WhelkTheme.type.ui(13),
                color = WhelkTheme.colors.foreground,
            )
        }
        for (candidate in candidates) {
            Text(
                text = candidate.name,
                style = WhelkTheme.type.ui(15),
                color = WhelkTheme.colors.foreground,
                modifier =
                    Modifier
                        .fillMaxWidth()
                        .border(WhelkSpacing.hairline, WhelkTheme.colors.hairline, RectangleShape)
                        .clickable(role = Role.Button) { onPick(candidate.baseUrl, candidate.kind) }
                        .minimumInteractiveComponentSize()
                        .padding(WhelkSpacing.medium),
            )
        }
    }
}

internal fun hostOf(typed: String): String? {
    val trimmed = typed.trim().substringAfter("://").substringBefore("/")
    val host = trimmed.substringBefore(":")
    return host.ifBlank { null }
}
