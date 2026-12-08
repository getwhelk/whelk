import SwiftUI
import WhelkKit

struct WritingStyleView: View {
  @Environment(AppEnvironment.self) private var appEnvironment

  @State private var loaded = false
  @State private var enabled = false
  @State private var profileText = ""
  @State private var builtAt: String?
  @State private var sampleSize = 0
  @State private var edited = false
  @State private var hasProfile = false
  @State private var busy = false
  @State private var deleting = false
  @State private var notice: String?
  @State private var failure: String?

  var body: some View {
    Form {
      if !loaded {
        Section { ProgressView() }
      } else {
        if !enabled {
          Section {
            Text(
              "The writing-style profile is off. Set WHELK_SERVER_STYLE_PROFILE on this server to turn it on."
            )
            .foregroundStyle(WhelkColor.foreground)
            .accessibilityIdentifier("style-off")
          }
        }
        Section {
          TextEditor(text: $profileText)
            .frame(minHeight: 180)
            .foregroundStyle(WhelkColor.foreground)
            .scrollContentBackground(.hidden)
            .accessibilityIdentifier("style-editor")
          if hasProfile, let meta = metaLine {
            Text(meta).ledgerData().foregroundStyle(WhelkColor.secondary)
          }
        } header: {
          Text("Writing style").ledgerSectionLabel()
        } footer: {
          Text(
            "An agent reads this when it drafts a message, so a draft matches your voice. Rebuild reads a fresh sample of your sent mail. A draft still needs your approval before it sends."
          )
        }
        Section {
          Button("Rebuild from sent mail") { Task { await rebuild() } }
            .disabled(!enabled || busy)
            .accessibilityIdentifier("style-rebuild")
          Button("Save") { Task { await save() } }
            .disabled(busy)
            .accessibilityIdentifier("style-save")
          Button("Delete", role: .destructive) { deleting = true }
            .disabled(busy || !hasProfile)
            .accessibilityIdentifier("style-delete")
        }
      }
      messages
    }
    .scrollContentBackground(.hidden)
    .background(WhelkColor.background)
    #if os(macOS)
      .formStyle(.grouped)
      .frame(minWidth: 480, idealWidth: 560, minHeight: 440)
    #endif
    .navigationTitle("Writing style")
    .inlineNavigationTitle()
    .task { await load() }
    .confirmationDialog(
      Text("Delete the writing-style profile?"), isPresented: $deleting
    ) {
      Button("Delete", role: .destructive) { Task { await remove() } }
      Button("Cancel", role: .cancel) {}
    } message: {
      Text(
        "This removes the profile from this server. An agent no longer uses it to draft. You can rebuild it from your sent mail."
      )
    }
  }

  @ViewBuilder private var messages: some View {
    if let failure {
      Section {
        Label {
          Text(failure)
        } icon: {
          Image(systemName: "exclamationmark.triangle.fill")
        }
        .font(WhelkFont.text(.footnote))
        .foregroundStyle(WhelkColor.danger)
        .accessibilityIdentifier("style-error")
      }
    }
    if let notice {
      Section {
        Text(notice)
          .foregroundStyle(WhelkColor.foreground)
          .accessibilityIdentifier("style-notice")
      }
    }
  }

  private var metaLine: String? {
    guard hasProfile else { return nil }
    if edited {
      return String(
        localized: "Edited style guidance.",
        comment: "Shown under a writing-style profile the person edited by hand.")
    }
    if let builtAt {
      return String(
        localized: "Built from \(sampleSize) sent messages on \(builtAt).",
        comment: "Shown under a writing-style profile built from sent mail, with the date.")
    }
    return String(
      localized: "Built from \(sampleSize) sent messages.",
      comment: "Shown under a writing-style profile built from sent mail.")
  }

  private func load() async {
    guard let server = appEnvironment.whelkServer() else {
      loaded = true
      return
    }
    failure = nil
    do {
      let view = try await ConnectorSetupClient.styleProfile(
        baseURL: server.url, token: server.token)
      apply(view)
    } catch let error as AdapterError {
      failure = error.userMessage
    } catch {
      failure = Self.unfinished
    }
    loaded = true
  }

  private func apply(_ view: StyleProfileView) {
    enabled = view.enabled
    profileText = view.profile ?? ""
    builtAt = view.builtAt
    sampleSize = view.sampleSize
    edited = view.edited
    hasProfile = view.profile != nil
  }

  private func rebuild() async {
    guard let server = appEnvironment.whelkServer() else { return }
    busy = true
    failure = nil
    notice = nil
    defer { busy = false }
    do {
      let count = try await ConnectorSetupClient.rebuildStyleProfile(
        baseURL: server.url, token: server.token)
      let view = try await ConnectorSetupClient.styleProfile(
        baseURL: server.url, token: server.token)
      apply(view)
      notice = String(
        localized: "Built the profile from \(count) sent messages.",
        comment: "Shown after the writing-style profile is rebuilt from sent mail.")
    } catch let error as AdapterError {
      failure = error.userMessage
    } catch {
      failure = Self.unfinished
    }
  }

  private func save() async {
    guard let server = appEnvironment.whelkServer() else { return }
    let text = profileText.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !text.isEmpty else {
      failure = String(
        localized: "Write the style guidance, or delete the profile instead.",
        comment: "Shown when the person tries to save an empty writing-style profile.")
      return
    }
    busy = true
    failure = nil
    notice = nil
    defer { busy = false }
    do {
      try await ConnectorSetupClient.writeStyleProfile(
        profile: text, baseURL: server.url, token: server.token)
      let view = try await ConnectorSetupClient.styleProfile(
        baseURL: server.url, token: server.token)
      apply(view)
      notice = String(
        localized: "Saved your writing-style profile.",
        comment: "Shown after the person saves an edited writing-style profile.")
    } catch let error as AdapterError {
      failure = error.userMessage
    } catch {
      failure = Self.unfinished
    }
  }

  private func remove() async {
    guard let server = appEnvironment.whelkServer() else { return }
    busy = true
    failure = nil
    notice = nil
    defer { busy = false }
    do {
      try await ConnectorSetupClient.deleteStyleProfile(
        baseURL: server.url, token: server.token)
      profileText = ""
      builtAt = nil
      sampleSize = 0
      edited = false
      hasProfile = false
      notice = String(
        localized: "Deleted the writing-style profile.",
        comment: "Shown after the writing-style profile is deleted.")
    } catch let error as AdapterError {
      failure = error.userMessage
    } catch {
      failure = Self.unfinished
    }
  }

  private static var unfinished: String {
    String(
      localized: "The change did not finish. Check your server, then try again.",
      comment: "Last-resort failure copy for a writing-style profile call.")
  }
}
