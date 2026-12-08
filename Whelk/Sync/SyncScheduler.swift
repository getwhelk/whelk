import Foundation
import OSLog
import Observation
import WhelkKit

@Observable
@MainActor
final class SyncScheduler {
  private(set) var status = syncStatus(facts: syncBegin())

  @ObservationIgnored private var facts = syncBegin()
  @ObservationIgnored private let conversations: () -> ConversationStore
  @ObservationIgnored private let presets: () -> PresetStore
  @ObservationIgnored private let server: () -> (url: URL, token: String?)?
  @ObservationIgnored private var pullTask: Task<Void, Never>?
  @ObservationIgnored private var pushTask: Task<Void, Never>?
  @ObservationIgnored private var running: Credentials?
  @ObservationIgnored private let log = Logger(subsystem: "app.whelk.Whelk", category: "sync")

  init(
    conversations: @escaping () -> ConversationStore,
    presets: @escaping () -> PresetStore,
    server: @escaping () -> (url: URL, token: String?)?
  ) {
    self.conversations = conversations
    self.presets = presets
    self.server = server
  }

  func refresh() {
    guard enabled, let credentials = credentials() else {
      stop()
      return
    }
    if facts.started {
      guard running != credentials else { return }
      stop()
    }
    running = credentials
    advance(.started)
    startPull(credentials)
    startPush(credentials)
  }

  func poke() {
    guard enabled, let credentials = credentials() else { return }
    Task { await self.pushOnce(credentials) }
  }

  private var enabled: Bool { UserDefaults.standard.bool(forKey: SettingsKeys.syncEnabled) }

  private struct Credentials: Equatable {
    let baseURL: URL
    let token: String?
    let syncKey: Data
    let device: String
  }

  private func credentials() -> Credentials? {
    guard let server = server() else { return nil }
    let secrets = KeychainSecretStore()
    guard let hex = (try? SyncKey.load(in: secrets)) ?? nil, let keyBytes = SyncKey.bytes(hex),
      let deviceHex = try? DeviceKey.loadOrCreate(in: secrets),
      let deviceBytes = DeviceKey.bytes(deviceHex),
      let device = devicePublicKey(secretKey: Data(deviceBytes))
    else { return nil }
    return Credentials(
      baseURL: server.url, token: server.token, syncKey: Data(keyBytes), device: device)
  }

  private func stop() {
    guard facts.started else { return }
    pullTask?.cancel()
    pushTask?.cancel()
    pullTask = nil
    pushTask = nil
    running = nil
    advance(.stopped)
  }

  private func startPull(_ credentials: Credentials) {
    pullTask = Task { [weak self] in
      while !Task.isCancelled {
        guard let self else { return }
        self.advance(.flightBegan)
        do {
          _ = try await SyncFold.pullWait(
            store: self.conversations(), presets: self.presets(), baseURL: credentials.baseURL,
            token: credentials.token, syncKey: credentials.syncKey,
            wait: syncLongPollDefaultMs())
          self.advance(.caughtUp(atSecs: nowSecs(), pendingToSend: self.facts.pendingToSend))
        } catch {
          if Task.isCancelled { return }
          self.note(
            error: error, host: credentials.baseURL.host ?? credentials.baseURL.absoluteString)
          try? await Task.sleep(
            for: .milliseconds(Int(syncReconnectBackoffMs(attempt: self.facts.attempt))))
        }
      }
    }
  }

  private func startPush(_ credentials: Credentials) {
    pushTask = Task { [weak self] in
      while !Task.isCancelled {
        guard let self else { return }
        await self.pushOnce(credentials)
        try? await Task.sleep(for: .seconds(2))
      }
    }
  }

  private func pushOnce(_ credentials: Credentials) async {
    advance(.flightBegan)
    do {
      let pending = try await SyncFold.pushAll(
        store: conversations(), presets: presets(), baseURL: credentials.baseURL,
        token: credentials.token, syncKey: credentials.syncKey, device: credentials.device)
      advance(.caughtUp(atSecs: nowSecs(), pendingToSend: pending))
    } catch {
      if Task.isCancelled { return }
      note(error: error, host: credentials.baseURL.host ?? credentials.baseURL.absoluteString)
    }
  }

  private func note(error: Error, host: String) {
    // lint-copy: not-user-facing
    log.error("sync failed: \(String(describing: error), privacy: .public)")
    if CrossDeviceSyncSection.isTransportFailure(error) {
      advance(.unreachable)
    } else {
      advance(.failed(sentence: CrossDeviceSyncSection.syncFailureMessage(error, host: host)))
    }
  }

  private func advance(_ event: SyncEvent) {
    facts = syncAdvance(facts: facts, event: event)
    status = syncStatus(facts: facts)
  }
}

private func nowSecs() -> Int64 { Int64(Date().timeIntervalSince1970) }
