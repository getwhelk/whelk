import AppKit
import Testing
import WhelkCore

@testable import Whelk

@MainActor
struct AppearanceTests {
  private func withRestoredOverride(_ body: () -> Void) {
    let original = NSApplication.shared.appearance
    body()
    NSApplication.shared.appearance = original
  }

  @Test("System means no override, so the app follows macOS again")
  func systemClearsTheOverride() {
    withRestoredOverride {
      AppearanceChoice.dark.applyToApp()
      #expect(NSApplication.shared.appearance?.name == .darkAqua)

      AppearanceChoice.system.applyToApp()
      #expect(NSApplication.shared.appearance == nil)
    }
  }

  @Test("Light also clears back to System, the direction that always worked")
  func systemClearsAfterLight() {
    withRestoredOverride {
      AppearanceChoice.paper.applyToApp()
      #expect(NSApplication.shared.appearance?.name == .aqua)

      AppearanceChoice.system.applyToApp()
      #expect(NSApplication.shared.appearance == nil)
    }
  }

  @Test("An explicit choice pins the matching AppKit appearance")
  func explicitChoicesPin() {
    withRestoredOverride {
      AppearanceChoice.paper.applyToApp()
      #expect(NSApplication.shared.appearance?.name == .aqua)

      AppearanceChoice.dark.applyToApp()
      #expect(NSApplication.shared.appearance?.name == .darkAqua)
    }
  }

  @Test("Repeating a choice is idempotent")
  func repeatingAChoiceIsIdempotent() {
    withRestoredOverride {
      AppearanceChoice.dark.applyToApp()
      AppearanceChoice.dark.applyToApp()
      #expect(NSApplication.shared.appearance?.name == .darkAqua)

      AppearanceChoice.system.applyToApp()
      AppearanceChoice.system.applyToApp()
      #expect(NSApplication.shared.appearance == nil)
    }
  }
}
