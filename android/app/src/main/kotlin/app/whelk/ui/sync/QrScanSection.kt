package app.whelk.ui.sync

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.provider.Settings
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.content.ContextCompat
import app.whelk.R
import app.whelk.ui.components.OutlineButton
import app.whelk.ui.theme.WhelkSpacing
import app.whelk.ui.theme.WhelkTheme

private enum class ScanState { Idle, Scanning, Denied, Unavailable }

@Composable
internal fun QrScanSection(onScan: (String) -> Unit) {
    val context = LocalContext.current
    var state by rememberSaveable { mutableStateOf(ScanState.Idle) }
    val launcher =
        rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
            state = if (granted) ScanState.Scanning else ScanState.Denied
        }
    val hasCamera = remember { context.packageManager.hasSystemFeature(PackageManager.FEATURE_CAMERA_ANY) }
    if (!hasCamera) {
        Hint(stringResource(R.string.sync_link_scan_unavailable))
        return
    }

    fun start() {
        val granted =
            ContextCompat.checkSelfPermission(context, Manifest.permission.CAMERA) ==
                PackageManager.PERMISSION_GRANTED
        if (granted) state = ScanState.Scanning else launcher.launch(Manifest.permission.CAMERA)
    }
    when (state) {
        ScanState.Idle ->
            OutlineButton(label = stringResource(R.string.sync_link_scan), onClick = ::start)
        ScanState.Scanning -> {
            val latest = rememberUpdatedState(onScan)
            Hint(stringResource(R.string.sync_link_scan_hint))
            AndroidView(
                factory = { viewContext ->
                    QrCameraView(viewContext).also { view ->
                        view.onScan = { latest.value(it) }
                        view.onUnavailable = { state = ScanState.Unavailable }
                    }
                },
                modifier = Modifier.fillMaxWidth().height(320.dp),
            )
            OutlineButton(
                label = stringResource(R.string.sync_link_scan_stop),
                onClick = { state = ScanState.Idle },
            )
        }
        ScanState.Denied ->
            Column(verticalArrangement = Arrangement.spacedBy(WhelkSpacing.medium)) {
                Hint(stringResource(R.string.sync_link_scan_denied))
                OutlineButton(
                    label = stringResource(R.string.sync_link_scan_settings),
                    onClick = {
                        context.startActivity(
                            Intent(
                                Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
                                Uri.fromParts("package", context.packageName, null),
                            ),
                        )
                    },
                )
            }
        ScanState.Unavailable -> Hint(stringResource(R.string.sync_link_scan_unavailable))
    }
}

@Composable
private fun Hint(text: String) {
    Text(text = text, style = WhelkTheme.type.ui(15), color = WhelkTheme.colors.foreground)
}
