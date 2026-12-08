package app.whelk.ui

import android.annotation.SuppressLint
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.viewinterop.AndroidView
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import app.whelk.R
import app.whelk.ui.components.HairlineDivider
import app.whelk.ui.components.TextLink
import app.whelk.ui.theme.WhelkSpacing
import app.whelk.ui.theme.WhelkTheme
import uniffi.whelk_core.ArtifactEntry
import java.io.ByteArrayInputStream

@Composable
fun ArtifactPreview(
    html: String,
    modifier: Modifier = Modifier,
) {
    Column(modifier.fillMaxSize()) {
        Text(
            text = stringResource(R.string.artifact_isolated),
            style = WhelkTheme.type.ui(13),
            color = WhelkTheme.colors.foreground,
            modifier =
                Modifier.padding(
                    horizontal = WhelkSpacing.large,
                    vertical = WhelkSpacing.medium,
                ),
        )
        HairlineDivider()
        AndroidView(
            factory = { context -> isolatedWebView(context) },
            update = { view ->
                view.loadDataWithBaseURL(null, withArtifactPolicy(html), "text/html", "utf-8", null)
            },
            modifier = Modifier.fillMaxWidth().weight(1f),
        )
    }
}

@Composable
fun ArtifactPreviewDialog(
    artifact: ArtifactEntry,
    onClose: () -> Unit,
) {
    Dialog(onDismissRequest = onClose, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        Column(
            Modifier
                .fillMaxSize()
                .background(WhelkTheme.colors.background)
                .statusBarsPadding(),
        ) {
            Row(
                Modifier
                    .fillMaxWidth()
                    .padding(horizontal = WhelkSpacing.large, vertical = WhelkSpacing.medium),
                horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.medium),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                TextLink(text = stringResource(R.string.back), onClick = onClose)
                Text(
                    text = artifact.title,
                    style = WhelkTheme.type.ui(17),
                    color = WhelkTheme.colors.foreground,
                )
            }
            HairlineDivider()
            ArtifactPreview(html = artifact.html)
        }
    }
}

private const val ARTIFACT_POLICY =
    "<meta http-equiv=\"Content-Security-Policy\" content=\"" +
        "default-src 'none'; " +
        "script-src 'unsafe-inline'; " +
        "style-src 'unsafe-inline'; " +
        "img-src data:; " +
        "font-src data:; " +
        "media-src data:; " +
        "connect-src 'none'; " +
        "frame-src 'none'; " +
        "form-action 'none'; " +
        "base-uri 'none'\">"

internal fun withArtifactPolicy(html: String): String {
    val start = html.indexOfFirst { !it.isWhitespace() }
    if (start < 0 || !html.startsWith("<!doctype", startIndex = start, ignoreCase = true)) {
        return ARTIFACT_POLICY + html
    }
    val close = html.indexOf('>', startIndex = start)
    if (close < 0) return ARTIFACT_POLICY + html
    return html.substring(0, close + 1) + ARTIFACT_POLICY + html.substring(close + 1)
}

@SuppressLint("SetJavaScriptEnabled")
private fun isolatedWebView(context: android.content.Context): WebView =
    WebView(context).apply {
        settings.javaScriptEnabled = true
        settings.blockNetworkLoads = true
        settings.allowFileAccess = false
        settings.allowContentAccess = false
        settings.domStorageEnabled = false
        settings.cacheMode = android.webkit.WebSettings.LOAD_NO_CACHE

        webViewClient =
            object : WebViewClient() {
                override fun shouldInterceptRequest(
                    view: WebView,
                    request: WebResourceRequest,
                ): WebResourceResponse =
                    WebResourceResponse(
                        "text/plain",
                        "utf-8",
                        403,
                        "Blocked",
                        emptyMap(),
                        ByteArrayInputStream(ByteArray(0)),
                    )

                override fun shouldOverrideUrlLoading(
                    view: WebView,
                    request: WebResourceRequest,
                ): Boolean = true
            }
    }
