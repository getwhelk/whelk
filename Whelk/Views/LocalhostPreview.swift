import SwiftUI
import WebKit
import WhelkKit

#if os(iOS)
  private typealias PlatformViewRepresentable = UIViewRepresentable
#else
  private typealias PlatformViewRepresentable = NSViewRepresentable
#endif

struct LocalhostPreview: View {
  let hub: URL
  @Binding var port: Int

  @Environment(\.dismiss) private var dismiss

  private static let commonPorts = [3000, 5173, 8000, 8080, 4321, 1313]

  private var target: URL? {
    guard var components = URLComponents(url: hub, resolvingAgainstBaseURL: false) else {
      return nil
    }
    components.port = port
    components.path = "/"
    components.query = nil
    return components.url
  }

  var body: some View {
    NavigationStack {
      VStack(spacing: 0) {
        previewHeader
        Divider()
        Group {
          if let target, let host = hub.host {
            PerimeterWebView(url: target, allowedHost: host)
          } else {
            ContentUnavailableView(
              "No address to preview",
              systemImage: "network.slash",
              description: Text(
                "This session has no server address, so there is nothing to preview.")
            )
          }
        }
      }
      .navigationTitle("Live preview")
      #if os(iOS)
        .navigationBarTitleDisplayMode(.inline)
      #endif
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("Done") { dismiss() }
        }
      }
    }
  }

  private var previewHeader: some View {
    VStack(alignment: .leading, spacing: 8) {
      Text(
        "This is a live view of the web app your agent runs on your server. Pick the port it listens on."
      )
      .font(.caption)
      .foregroundStyle(.secondary)
      HStack(spacing: 8) {
        Text("Port to preview")
          .font(.subheadline)
        Spacer()
        Picker("Port to preview", selection: $port) {
          ForEach(Self.commonPorts, id: \.self) { candidate in
            Text(String(candidate)).monospaced().tag(candidate)
          }
        }
        .labelsHidden()
        .pickerStyle(.menu)
        .accessibilityIdentifier("localhost-preview-port")
      }
    }
    .padding(.horizontal, 16)
    .padding(.vertical, 12)
    .frame(maxWidth: .infinity, alignment: .leading)
  }
}

private struct PerimeterWebView: PlatformViewRepresentable {
  let url: URL
  let allowedHost: String

  func makeCoordinator() -> Coordinator { Coordinator() }

  final class Coordinator: NSObject, WKNavigationDelegate {
    var isolationReady = false
    var isolationFailed = false
    var loaded: URL?

    func webView(
      _ webView: WKWebView,
      decidePolicyFor navigationAction: WKNavigationAction
    ) async -> WKNavigationActionPolicy {
      let url = navigationAction.request.url
      if url == nil || url?.scheme == "about" { return .allow }
      guard let host = url?.host else { return .cancel }
      return host == allowedHostForNavigation ? .allow : .cancel
    }

    var allowedHostForNavigation = ""
  }

  #if os(iOS)
    func makeUIView(context: Context) -> WKWebView { makeWebView(context) }
    func updateUIView(_ webView: WKWebView, context: Context) { refresh(webView, context) }
  #else
    func makeNSView(context: Context) -> WKWebView { makeWebView(context) }
    func updateNSView(_ webView: WKWebView, context: Context) { refresh(webView, context) }
  #endif

  private func makeWebView(_ context: Context) -> WKWebView {
    let configuration = WKWebViewConfiguration()
    configuration.websiteDataStore = .nonPersistent()

    let webView = WKWebView(frame: .zero, configuration: configuration)
    webView.navigationDelegate = context.coordinator
    context.coordinator.allowedHostForNavigation = allowedHost

    guard let store = WKContentRuleListStore.default() else {
      context.coordinator.isolationFailed = true
      webView.loadHTMLString(perimeterFailureDocument, baseURL: nil)
      return webView
    }
    let coordinator = context.coordinator
    store.compileContentRuleList(
      forIdentifier: "whelk-localhost-perimeter-\(allowedHost)",
      encodedContentRuleList: PreviewPerimeter.blockEverythingExcept(allowedHost)
    ) { [weak webView] list, error in
      guard let webView else { return }
      guard let list, error == nil else {
        coordinator.isolationFailed = true
        webView.loadHTMLString(perimeterFailureDocument, baseURL: nil)
        return
      }
      webView.configuration.userContentController.add(list)
      coordinator.isolationReady = true
      coordinator.loaded = url
      webView.load(URLRequest(url: url))
    }
    return webView
  }

  private func refresh(_ webView: WKWebView, _ context: Context) {
    let coordinator = context.coordinator
    guard coordinator.isolationReady, !coordinator.isolationFailed else { return }
    guard coordinator.loaded != url else { return }
    coordinator.loaded = url
    webView.load(URLRequest(url: url))
  }

  private var perimeterFailureDocument: String {
    let host = url.host ?? allowedHost
    let port = url.port ?? 0
    let message = String(
      localized:
        "Whelk did not open the preview for \(host) on port \(port). It could not set up the perimeter that keeps the preview from reaching anything except your server. Close this preview and open it again.",
      comment:
        "Shown in place of a localhost preview when its network perimeter could not be set up. The first argument is the host, the second is the port, for example localhost and 3000."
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
}
