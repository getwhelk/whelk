import SwiftUI
import WhelkKit

struct SyncStatusIndicator: View {
  @Environment(AppEnvironment.self) private var appEnvironment
  @AppStorage(SettingsKeys.syncEnabled) private var syncEnabled = false

  var body: some View {
    if syncEnabled {
      let state = appEnvironment.syncScheduler.status
      HStack(spacing: 4) {
        Image(systemName: CrossDeviceSyncSection.phaseGlyph(state.phase))
          .symbolEffect(.pulse, isActive: state.phase == .syncing)
          .foregroundStyle(state.phase == .error ? WhelkColor.danger : WhelkColor.secondary)
        if state.pendingToSend > 0 {
          Text(String(state.pendingToSend))
            .font(WhelkFont.mono(.caption2))
            .foregroundStyle(WhelkColor.secondary)
        }
      }
      .accessibilityElement(children: .ignore)
      .accessibilityLabel(CrossDeviceSyncSection.phaseLabel(state.phase))
      .accessibilityIdentifier("sync-indicator")
    }
  }
}
