import SwiftUI
import WhelkKit

func permissionShortcut(for kind: PermissionOption.Kind) -> KeyboardShortcut? {
  switch kind {
  case .allow: KeyboardShortcut("y", modifiers: [.command, .shift])
  case .allowAlways: KeyboardShortcut("y", modifiers: [.command, .option, .shift])
  case .deny: KeyboardShortcut("d", modifiers: [.command, .shift])
  case .unknown: nil
  }
}

func permissionShortcuts(for options: [PermissionOption]) -> [PermissionOptionID: KeyboardShortcut]
{
  var taken: Set<PermissionOption.Kind> = []
  var shortcuts: [PermissionOptionID: KeyboardShortcut] = [:]
  for option in options {
    guard let shortcut = permissionShortcut(for: option.kind), taken.insert(option.kind).inserted
    else { continue }
    shortcuts[option.id] = shortcut
  }
  return shortcuts
}
