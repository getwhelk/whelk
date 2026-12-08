import SwiftUI
import UniformTypeIdentifiers
import WhelkKit

struct RecordArchiveSection: View {
  @Environment(AppEnvironment.self) private var appEnvironment

  @State private var exporting = false
  @State private var importing = false
  @State private var passphrase = ""
  @State private var confirmation = ""
  @State private var pendingImport: URL?
  @State private var document: RecordArchiveDocument?
  @State private var notice: String?
  @State private var busy = false

  var body: some View {
    Section {
      Button {
        passphrase = ""
        confirmation = ""
        exporting = true
      } label: {
        Label("Export your record", systemImage: "arrow.down.document")
      }
      .accessibilityIdentifier("export-archive-button")
      .disabled(busy)

      Button {
        importing = true
      } label: {
        Label("Import a record", systemImage: "arrow.up.document")
      }
      .accessibilityIdentifier("import-archive-button")
      .disabled(busy)
    } header: {
      ledgerSectionHeader(
        "Your record",
        help:
          "An archive holds every conversation, project and server, with the log behind each turn. It is encrypted with a passphrase you choose. API keys stay in the keychain and never go in the file."
      )
    }
    .alert("Choose a passphrase", isPresented: $exporting) {
      SecureField("Passphrase", text: $passphrase)
      SecureField("Passphrase again", text: $confirmation)
      Button("Cancel", role: .cancel) {}
      Button("Export") { Task { await export() } }
    } message: {
      Text("Nothing can open the archive without this passphrase, and nothing can recover it.")
    }
    .alert("Passphrase", isPresented: passphrasePrompt) {
      SecureField("Passphrase", text: $passphrase)
      Button("Cancel", role: .cancel) { pendingImport = nil }
      Button("Import") { Task { await restore() } }
    } message: {
      Text("The passphrase this archive was written with.")
    }
    .fileImporter(isPresented: $importing, allowedContentTypes: [.data]) { result in
      guard case .success(let url) = result else { return }
      passphrase = ""
      pendingImport = url
    }
    .fileExporter(
      isPresented: Binding(get: { document != nil }, set: { if !$0 { document = nil } }),
      document: document,
      contentType: .data,
      defaultFilename: "whelk-record"
    ) { _ in
      document = nil
    }
    .alert(
      "Your record", isPresented: Binding(get: { notice != nil }, set: { if !$0 { notice = nil } })
    ) {
      Button("OK", role: .cancel) {}
    } message: {
      Text(notice ?? "")
    }
  }

  private var passphrasePrompt: Binding<Bool> {
    Binding(get: { pendingImport != nil }, set: { if !$0 { pendingImport = nil } })
  }

  private func export() async {
    guard !passphrase.isEmpty else {
      notice = String(
        localized: "An archive needs a passphrase. Nothing else protects the file.",
        comment: "Shown when somebody tries to export a record archive with no passphrase.")
      return
    }
    guard passphrase == confirmation else {
      notice = String(
        localized: "The two passphrases are different. Nothing was written.",
        comment: "Shown when the two passphrase fields do not match on export.")
      return
    }
    busy = true
    defer { busy = false }
    do {
      let bytes = try await RecordArchiveCoder.export(
        conversations: appEnvironment.conversations, passphrase: passphrase)
      document = RecordArchiveDocument(bytes: bytes)
    } catch {
      notice = String(
        localized: "Your record could not be read, so nothing was written.",
        comment: "Shown when reading the record for an archive failed.")
    }
    passphrase = ""
    confirmation = ""
  }

  private func restore() async {
    guard let url = pendingImport else { return }
    pendingImport = nil
    let scoped = url.startAccessingSecurityScopedResource()
    defer { if scoped { url.stopAccessingSecurityScopedResource() } }

    busy = true
    defer { busy = false }
    do {
      let bytes = try await Task.detached { try Data(contentsOf: url) }.value
      let summary = try await RecordArchiveCoder.restore(
        bytes, passphrase: passphrase, conversations: appEnvironment.conversations)
      notice = Self.sentence(for: summary)
    } catch RecordArchiveError.NotAnArchive {
      notice = String(
        localized: "That file is not a Whelk archive.",
        comment: "Shown when an imported file does not carry the archive magic.")
    } catch RecordArchiveError.WrongPassphraseOrDamaged {
      notice = String(
        localized: "That passphrase does not open this archive, or the file is damaged.",
        comment: "Shown when a record archive fails to authenticate.")
    } catch RecordArchiveError.UnsupportedVersion {
      notice = String(
        localized:
          "This archive was written by a newer version of Whelk. Update the app to read it.",
        comment: "Shown when an archive's version is newer than this build reads.")
    } catch {
      notice = String(
        localized:
          "That archive could not be read, so nothing was imported.",
        comment: "Shown when a record archive is malformed or fails partway through an import.")
    }
    passphrase = ""
  }

  static func sentence(for summary: RecordArchiveImport) -> String {
    if summary == RecordArchiveImport() {
      return String(
        localized: "That archive holds no conversations, so nothing was added.",
        comment: "Shown after importing an empty record archive.")
    }
    let conversations = String(
      localized: "^[\(summary.conversations) conversation](inflect: true)",
      comment: "A count of conversations added by a record archive import.")
    let projects = String(
      localized: "^[\(summary.projects) project](inflect: true)",
      comment: "A count of projects added by a record archive import.")
    let servers = String(
      localized: "^[\(summary.servers) server](inflect: true)",
      comment: "A count of servers added by a record archive import.")
    var parts = [
      String(
        localized: "\(conversations), \(projects) and \(servers) were added.",
        comment: "Joins the three counts a record archive import added.")
    ]
    if summary.serversNeedingKeys > 0 {
      parts.append(
        summary.serversNeedingKeys == 1
          ? String(
            localized:
              "\(summary.serversNeedingKeys) of those servers needs its API key again, because keys never travel in an archive.",
            comment: "Shown when exactly one imported server needs its key re-entered.")
          : String(
            localized:
              "\(summary.serversNeedingKeys) of those servers need their API key again, because keys never travel in an archive.",
            comment: "Names how many imported servers need their key re-entered."))
    }
    if summary.eventsDropped > 0 {
      parts.append(
        summary.eventsDropped == 1
          ? String(
            localized:
              "\(summary.eventsDropped) event could not be read by this build, so that turn is missing.",
            comment: "Shown when exactly one archived event could not be decoded.")
          : String(
            localized:
              "\(summary.eventsDropped) events could not be read by this build, so those turns are missing.",
            comment: "Names how many archived events this build could not decode."))
    }
    return parts.joined(separator: " ")
  }
}

struct RecordArchiveDocument: FileDocument {
  static let readableContentTypes: [UTType] = [.data]

  var bytes: Data

  init(bytes: Data) { self.bytes = bytes }

  init(configuration: ReadConfiguration) throws {
    bytes = configuration.file.regularFileContents ?? Data()
  }

  func fileWrapper(configuration: WriteConfiguration) throws -> FileWrapper {
    FileWrapper(regularFileWithContents: bytes)
  }
}
