import Foundation
import WhelkKit

enum OverlayInviteStore {
  static func keep(_ invite: OverlayInvite) {
    UserDefaults.standard.set(
      overlayInviteEncode(invite: invite), forKey: overlayInviteStorageKey())
  }

  static func kept() -> OverlayInvite? {
    guard let raw = UserDefaults.standard.string(forKey: overlayInviteStorageKey()) else {
      return nil
    }
    return overlayInviteDecode(raw: raw)
  }

  static func forget() {
    UserDefaults.standard.removeObject(forKey: overlayInviteStorageKey())
  }
}
