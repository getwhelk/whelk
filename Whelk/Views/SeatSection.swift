import SwiftUI
import WhelkKit

struct SeatSection: View {
  @Environment(AppEnvironment.self) private var appEnvironment
  @State private var status: RosterStatus?
  @State private var storageError: String?
  @State private var showJoin = false
  @State private var showInvite = false
  @State private var stage: SeatStage?

  private let store = SeatStore()
  private let clock = SeatClock()

  var body: some View {
    Section {
      if !seatRootKeyIsConfigured() {
        Text(
          "This build of Whelk can't check a seat. That is a problem with the app rather than with your seat."
        )
        .foregroundStyle(WhelkColor.foreground)
      } else {
        content
      }

      Button("Join a server") { showJoin = true }
        .accessibilityIdentifier("join-team-button")

      if appEnvironment.whelkServer() != nil {
        Button("Invite someone to your server") { showInvite = true }
          .accessibilityIdentifier("invite-someone-button")
      }

      if let storageError {
        Text(storageError).foregroundStyle(WhelkColor.danger)
      }
    } header: {
      ledgerSectionHeader(
        "Server seat",
        help:
          "A seat on a shared server is free. A Whelk Server you have paired with leases it. This device checks it, and it keeps working offline until the lease runs out."
      )
    }
    .onAppear(perform: reload)
    .ledgerSheet(isPresented: $showJoin) {
      AddServerFlowView().environment(appEnvironment)
    }
    .onChange(of: showJoin) {
      if !showJoin { reload() }
    }
    .ledgerSheet(isPresented: $showInvite) {
      InviteSomeoneView().environment(appEnvironment)
    }
  }

  @ViewBuilder private var content: some View {
    switch status {
    case .valid(let seat):
      validRows(seat)
    case .invalid(let problem):
      Text(seatProblemMessage(problem))
        .foregroundStyle(WhelkColor.foreground)
    case nil:
      Text(
        "You have no seat on a server. Whelk works fully without one. If someone sent you an invite, pair with their Whelk Server first, then join."
      )
      .foregroundStyle(WhelkColor.foreground)
    }
  }

  @ViewBuilder private func validRows(_ seat: RosterSeat) -> some View {
    switch stage {
    case .grace?:
      graceBanner(seat)
    case .preLapse(let days)?:
      renewalBanner(Int(days))
    default:
      EmptyView()
    }
    LabeledContent("Holder", value: seat.lease.sub)
    LabeledContent("Renews", value: date(seat.lease.exp))
  }

  private func graceBanner(_ seat: RosterSeat) -> some View {
    Label {
      Text(
        "This seat expired. It keeps working until \(date(graceEnds(seat))). Ask your operator for a new invite before then."
      )
    } icon: {
      Image(systemName: "exclamationmark.triangle.fill")
    }
    .font(WhelkFont.text(.footnote))
    .foregroundStyle(WhelkColor.danger)
    .accessibilityIdentifier("seat-grace-banner")
  }

  private func renewalBanner(_ days: Int) -> some View {
    Label {
      Text(
        "This seat renews in ^[\(days) day](inflect: true). If it does not, this device gives up the seat, and Whelk keeps working."
      )
    } icon: {
      Image(systemName: "exclamationmark.triangle.fill")
    }
    .font(WhelkFont.text(.footnote))
    .foregroundStyle(WhelkColor.danger)
    .accessibilityIdentifier("seat-renewal-banner")
  }

  private func seatProblemMessage(_ problem: SeatProblem) -> String {
    switch problem {
    case .clockWentBackwards:
      return String(
        localized:
          "Your device clock moved backward, so this seat cannot be verified. Set the correct date and time, then reopen Whelk.",
        comment: "Seat invalid because the device clock rolled back.")
    case .licenseExpired:
      return String(
        localized:
          "The license on your server has expired, so this seat is paused. Whelk keeps working without it.",
        comment: "Seat invalid because the org license expired.")
    case .unknownRootKey, .licenseSignatureRejected, .leaseSignatureRejected, .malformed:
      return String(
        localized:
          "This seat could not be verified against your server's license. Ask whoever runs the server for a new invite.",
        comment: "Seat invalid because a signature or key did not verify.")
    default:
      return String(
        localized:
          "This seat has lapsed. Ask whoever runs the server to remove the seat and send a fresh invite, then join again.",
        comment: "Seat lapsed, the default reason.")
    }
  }

  private func graceEnds(_ seat: RosterSeat) -> Int64 {
    seat.lease.exp + seatLeaseGraceSeconds()
  }

  private func date(_ epoch: Int64) -> String {
    Date(timeIntervalSince1970: TimeInterval(epoch))
      .formatted(date: .abbreviated, time: .omitted)
  }

  private func reload() {
    storageError = nil
    do {
      guard let deviceKey = try store.deviceKey(), let lease = try store.lease() else {
        status = nil
        stage = nil
        return
      }
      let now = Int64(Date().timeIntervalSince1970)
      let highWater = clock.highWater()
      clock.store(seatHighWaterAfter(now: now, highestSeen: highWater))
      let checked = checkRosterSeat(
        leaseToken: lease, serverDevicePublicKeyHex: deviceKey, now: now, highestSeen: highWater)
      status = checked
      if case .valid(let seat) = checked {
        stage = seatStage(withinGrace: seat.withinGrace, exp: seat.lease.exp, now: now)
      } else {
        stage = nil
      }
    } catch {
      status = nil
      stage = nil
      storageError = String(
        localized:
          "Your seat couldn't be read from this device's keychain. Join with an invite again to carry on.",
        comment: "Shown when the keychain refuses to return a stored seat."
      )
    }
  }
}
