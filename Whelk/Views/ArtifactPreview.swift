import SwiftUI
import WebKit
import WhelkCore

#if os(iOS)
  private typealias PlatformViewRepresentable = UIViewRepresentable
#else
  private typealias PlatformViewRepresentable = NSViewRepresentable
#endif

struct ArtifactWebView: PlatformViewRepresentable {
  let html: String

  private static let blockEverything = artifactBlockRules()

  func makeCoordinator() -> Coordinator { Coordinator() }

  #if os(iOS)
    func makeUIView(context: Context) -> WKWebView { makeWebView(context: context) }
    func updateUIView(_ webView: WKWebView, context: Context) { reload(webView, context: context) }
  #else
    func makeNSView(context: Context) -> WKWebView { makeWebView(context: context) }
    func updateNSView(_ webView: WKWebView, context: Context) { reload(webView, context: context) }
  #endif

  private func makeWebView(context: Context) -> WKWebView {
    let configuration = WKWebViewConfiguration()
    configuration.websiteDataStore = .nonPersistent()
    configuration.defaultWebpagePreferences.allowsContentJavaScript = true

    let webView = WKWebView(frame: .zero, configuration: configuration)
    webView.navigationDelegate = context.coordinator
    #if os(iOS)
      webView.isOpaque = false
      webView.scrollView.backgroundColor = .clear
    #endif

    let coordinator = context.coordinator
    guard let store = WKContentRuleListStore.default() else {
      coordinator.isolationFailed = true
      webView.loadHTMLString(Self.isolationFailureDocument, baseURL: nil)
      return webView
    }
    store.compileContentRuleList(
      forIdentifier: "whelk-artifact-isolation",
      encodedContentRuleList: Self.blockEverything
    ) { [weak webView] list, error in
      guard let webView else { return }
      guard let list, error == nil else {
        coordinator.isolationFailed = true
        webView.loadHTMLString(Self.isolationFailureDocument, baseURL: nil)
        return
      }
      webView.configuration.userContentController.add(list)
      coordinator.isolationReady = true
      coordinator.loaded = coordinator.pending
      if let html = coordinator.pending {
        webView.loadHTMLString(html, baseURL: nil)
      }
    }
    context.coordinator.pending = html
    return webView
  }

  private func reload(_ webView: WKWebView, context: Context) {
    let coordinator = context.coordinator
    coordinator.pending = html
    guard coordinator.isolationReady, !coordinator.isolationFailed else { return }
    guard coordinator.loaded != html else { return }
    coordinator.loaded = html
    webView.loadHTMLString(html, baseURL: nil)
  }

  private static var isolationFailureDocument: String {
    let message = String(
      localized:
        "This artifact was not rendered. Whelk could not install the rules that keep an artifact from reaching the network, and rendering it without them could let it contact a third party.",
      comment: "Shown in place of an artifact when its network isolation couldn't be installed."
    )
    // lint-copy: not-user-facing
    return """
      <meta name="viewport" content="width=device-width,initial-scale=1">
      <style>
        :root { color-scheme: light dark; }
        body { font: 15px -apple-system, sans-serif; padding: 24px; color: #B3261E; }
        /* Every token is a light/dark pair, including one inside an HTML
           string where the color grep can't see it. */
        @media (prefers-color-scheme: dark) { body { color: #F08A7E; } }
      </style>
      <body>\(message)</body>
      """
  }

  final class Coordinator: NSObject, WKNavigationDelegate {
    var loaded: String?
    var pending: String?
    var isolationReady = false
    var isolationFailed = false

    func webView(
      _ webView: WKWebView,
      decidePolicyFor navigationAction: WKNavigationAction,
      decisionHandler: @escaping (WKNavigationActionPolicy) -> Void
    ) {
      let url = navigationAction.request.url
      if url == nil || url?.scheme == "about" {
        decisionHandler(.allow)
      } else {
        decisionHandler(.cancel)
      }
    }
  }
}

struct ArtifactPreviewSheet: View {
  let html: String
  var onDismiss: () -> Void

  var body: some View {
    NavigationStack {
      VStack(spacing: 0) {
        ArtifactWebView(html: html)
        Divider()
        HStack(spacing: 6) {
          Image(systemName: "lock")
            .font(WhelkFont.ui(10))
            .foregroundStyle(WhelkColor.secondary)
            .accessibilityHidden(true)
          Text("This preview cannot reach the network.")
            .font(WhelkFont.ui(11))
            .foregroundStyle(WhelkColor.foreground)
          Spacer()
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 8)
        .background(WhelkColor.surface)
      }
      .navigationTitle("Preview")
      #if os(iOS)
        .navigationBarTitleDisplayMode(.inline)
      #endif
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("Done", action: onDismiss)
        }
      }
    }
  }
}
