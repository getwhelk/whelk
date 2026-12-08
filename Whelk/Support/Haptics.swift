import Foundation

#if os(iOS)
  import UIKit
#endif

@MainActor
enum Haptics {
  static func lightTap() {
    #if os(iOS)
      guard isEnabled else { return }
      UIImpactFeedbackGenerator(style: .light).impactOccurred()
    #endif
  }

  static func success() {
    #if os(iOS)
      guard isEnabled else { return }
      UINotificationFeedbackGenerator().notificationOccurred(.success)
    #endif
  }

  #if os(iOS)
    private static var isEnabled: Bool {
      UserDefaults.standard.object(forKey: SettingsKeys.hapticsEnabled) as? Bool ?? true
    }
  #endif
}
