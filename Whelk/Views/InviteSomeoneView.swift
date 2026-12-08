import SwiftUI
import WhelkKit

struct InviteSomeoneView: View {
  @Environment(AppEnvironment.self) private var appEnvironment
  @Environment(\.dismiss) private var dismiss

  @State private var code: String?
  @State private var link: String?
  @State private var problem: String?

  var body: some View {
    NavigationStack {
      ScrollView {
        VStack(alignment: .leading, spacing: 16) {
          if let code, let link {
            invite(code: code, link: link)
          } else if let problem {
            Text(problem)
              .foregroundStyle(WhelkColor.danger)
              .accessibilityIdentifier("invite-someone-error")
          } else {
            HStack {
              ProgressView()
              Text("Making the invite\u{2026}").foregroundStyle(WhelkColor.foreground)
            }
          }
        }
        .padding()
        .frame(maxWidth: .infinity, alignment: .leading)
      }
      .background(WhelkColor.background)
      .navigationTitle("Invite someone to your server")
      .inlineNavigationTitle()
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("Done") { dismiss() }
        }
      }
    }
    #if os(macOS)
      .frame(minWidth: 460, idealWidth: 500, minHeight: 480)
    #endif
    .task { await make() }
  }

  @ViewBuilder
  private func invite(code: String, link: String) -> some View {
    Text(
      "Send this code, link or QR to the person you invite. Anyone who holds it can join your server, so send it only to them."
    )
    .foregroundStyle(WhelkColor.foreground)
    PartnerQRCode(text: link)
      .frame(width: 240, height: 240)
      .frame(maxWidth: .infinity)
      .accessibilityLabel("Invite code")
    Text("Invite code").ledgerSectionLabel()
    Text(code)
      .font(WhelkFont.data(13))
      .foregroundStyle(WhelkColor.foreground)
      .textSelection(.enabled)
      .accessibilityIdentifier("invite-someone-code")
    ShareLink(item: link) {
      Label("Send the invite link", systemImage: "square.and.arrow.up")
    }
    .accessibilityIdentifier("invite-someone-link")
  }

  private func make() async {
    guard let server = appEnvironment.whelkServer() else { return }
    do {
      let made = try await SeatClient.invite(baseURL: server.url, token: server.token)
      code = made
      link = SeatClient.inviteLink(baseURL: server.url, code: made)
    } catch let error as AdapterError {
      problem = error.userMessage
    } catch {
      problem = String(
        localized:
          "Whelk couldn't make an invite. Check that your Whelk Server is reachable, then try again.",
        comment: "Shown when the server cannot make a seat invite and gives no clearer reason."
      )
    }
  }
}
