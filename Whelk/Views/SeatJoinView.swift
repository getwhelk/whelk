import SwiftUI
import WhelkKit

struct SeatJoinView: View {
  enum Target: Hashable {
    case invite(SeatInvite)
    case code(String)
  }

  var target: Target
  var onDone: () -> Void = {}

  @Environment(AppEnvironment.self) private var appEnvironment
  @Environment(\.dismiss) private var dismiss

  @State private var code = ""
  @State private var holder = ""
  @State private var phase: Phase = .input
  @State private var failure: String?

  private let store = SeatStore()
  private let clock = SeatClock()

  private enum Phase: Equatable {
    case input
    case joining
  }

  private var invite: SeatInvite? {
    if case .invite(let invite) = target { return invite }
    return nil
  }

  private var serverAddress: String? {
    if let invite { return URL(userEntered: invite.url)?.absoluteString ?? invite.url }
    return appEnvironment.whelkServer()?.url.absoluteString
  }

  private var canJoin: Bool {
    !code.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
      && !holder.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
      && phase != .joining
  }

  var body: some View {
    Form {
      if invite == nil, appEnvironment.whelkServer() == nil {
        Section {
          Text(
            "Pair with the Whelk Server that sent the invite first. Then come back here to join. A seat is free."
          )
          .foregroundStyle(WhelkColor.foreground)
        }
      } else {
        if let serverAddress {
          Section {
            Text("Joining gives you a free seat on this server:")
              .foregroundStyle(WhelkColor.foreground)
            Text(serverAddress)
              .font(WhelkFont.data(13))
              .foregroundStyle(WhelkColor.foreground)
              .textSelection(.enabled)
          } header: {
            Text("Confirm the server").ledgerSectionLabel()
          }
        }
        entrySection
        if let failure {
          Section {
            Label {
              Text(failure)
            } icon: {
              Image(systemName: "exclamationmark.triangle.fill")
            }
            .font(WhelkFont.text(.footnote))
            .foregroundStyle(WhelkColor.danger)
            .accessibilityIdentifier("join-team-error")
          }
        }
      }
    }
    #if os(macOS)
      .formStyle(.grouped)
      .frame(minWidth: 460, idealWidth: 500, minHeight: 320)
    #endif
    .scrollContentBackground(.hidden)
    .background(WhelkColor.background)
    .navigationTitle("Join a server")
    .inlineNavigationTitle()
    .onAppear(perform: prefill)
  }

  private var entrySection: some View {
    Section {
      TextField("Invite code", text: $code, axis: .vertical)
        .lineLimit(1...4)
        .noAutocapitalization()
        .autocorrectionDisabled()
        .font(WhelkFont.data(13))
        .accessibilityIdentifier("invite-code-field")
      TextField("Your name", text: $holder)
        .accessibilityIdentifier("holder-name-field")
      Button(action: join) {
        if phase == .joining {
          HStack {
            ProgressView()
            Text("Joining…")
          }
        } else {
          Text("Join")
        }
      }
      .ledgerProminentButton()
      .disabled(!canJoin)
      .accessibilityIdentifier("submit-join-button")
    } header: {
      Text("Join with your invite").ledgerSectionLabel()
    } footer: {
      Text(
        "Your server leases you a seat under the name you enter. The name rides with the lease so whoever runs the server can tell who holds it."
      )
    }
  }

  private func prefill() {
    guard code.isEmpty else { return }
    switch target {
    case .invite(let invite): code = invite.code
    case .code(let raw): code = raw
    }
  }

  private func join() {
    let target: (url: URL, token: String?)?
    if let invite, let url = URL(userEntered: invite.url) {
      target = (url, nil)
    } else {
      target = appEnvironment.whelkServer()
    }
    guard let server = target else { return }
    let trimmedCode = code.trimmingCharacters(in: .whitespacesAndNewlines)
    let trimmedHolder = holder.trimmingCharacters(in: .whitespacesAndNewlines)
    failure = nil
    phase = .joining
    Task {
      do {
        let lease = try await SeatClient.accept(
          baseURL: server.url, code: trimmedCode, sub: trimmedHolder, token: server.token)
        let deviceKey = await SeatClient.deviceKey(baseURL: server.url, token: lease)
        if invite != nil,
          !appEnvironment.saveAgentServer(
            kind: .whelkHub, url: server.url, token: server.token, matchingAddress: true)
        {
          phase = .input
          failure = String(
            localized:
              "Your seat was accepted, but this device could not save the server. Try again.",
            comment: "Shown when a seat invite is accepted but the server row cannot be written."
          )
          return
        }
        do {
          try store.setIssuer(server.url.absoluteString)
          try store.setServer(appEnvironment.hubServerID(forHost: server.url))
          try store.setLicense(nil)
          try store.setLease(lease)
          try store.setDeviceKey(deviceKey)
        } catch {
          // A failed join must not leave a tokenless, leaseless server behind.
          if invite != nil, let raw = appEnvironment.hubServerID(forHost: server.url) {
            try? appEnvironment.servers.delete(id: ServerID(raw))
          }
          throw error
        }
        let now = Int64(Date().timeIntervalSince1970)
        clock.store(seatHighWaterAfter(now: now, highestSeen: clock.highWater()))
        _ = appEnvironment.consumePendingSeatInvite()
        onDone()
      } catch AdapterError.http(let status, _) where (400..<500).contains(status) {
        phase = .input
        failure = String(
          localized:
            "That invite is refused or has expired. Ask whoever runs the server for a new invite.",
          comment: "Shown when the server refuses a seat invite code."
        )
      } catch let error as AdapterError {
        phase = .input
        failure = error.userMessage
      } catch {
        phase = .input
        failure = String(
          localized:
            "Whelk couldn't join with the invite. Check the invite code, then try again.",
          comment:
            "Last-resort failure copy when joining with a seat invite fails without a clear reason."
        )
      }
    }
  }
}
