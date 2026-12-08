#if os(iOS) || os(macOS)
  import Foundation
  import WhelkKit

  #if os(iOS)
    import UIKit
  #else
    import AppKit
  #endif

  @MainActor
  enum WakePush {
    static var isEnabled: Bool {
      get { UserDefaults.standard.bool(forKey: SettingsKeys.wakePushEnabled) }
      set { UserDefaults.standard.set(newValue, forKey: SettingsKeys.wakePushEnabled) }
    }

    static func register() {
      #if os(iOS)
        UIApplication.shared.registerForRemoteNotifications()
      #else
        NSApplication.shared.registerForRemoteNotifications()
      #endif
    }

    static func registration(
      token: Data, to hub: URL, enabled: Bool, bearer: String?, bundleID: String
    ) -> URLRequest? {
      let hex = token.map { String(format: "%02x", $0) }.joined()
      let path = enabled ? "push/register" : "push/unregister"
      guard let url = URL(string: hub.absoluteString.trimmingTrailingSlash + "/" + path) else {
        return nil
      }
      var request = URLRequest(url: url)
      request.httpMethod = "POST"
      request.setValue("application/json", forHTTPHeaderField: "Content-Type")
      if let bearer {
        request.setValue("Bearer \(bearer)", forHTTPHeaderField: "Authorization")
      }
      var body: [String: String] = ["token": hex]
      if enabled {
        body["bundle_id"] = bundleID
      }
      request.httpBody = try? JSONSerialization.data(withJSONObject: body, options: [.sortedKeys])
      return request
    }

    static func send(token: Data, to hub: URL, enabled: Bool, bearer: String?) async {
      guard
        let request = registration(
          token: token, to: hub, enabled: enabled, bearer: bearer,
          bundleID: Bundle.main.bundleIdentifier ?? "")
      else {
        return
      }
      _ = try? await WhelkURLSession(.shared).data(for: request)
    }

    static var lastToken: Data?
  }

  extension String {
    fileprivate var trimmingTrailingSlash: String {
      hasSuffix("/") ? String(dropLast()) : self
    }
  }
#endif
