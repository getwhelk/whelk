import Foundation
import SwiftUI
import Testing
import WhelkKit

@testable import Whelk

@Suite struct WorkSessionRequestTests {

  private func text(_ body: String, name: String) -> MessageAttachment {
    MessageAttachment(kind: .text, mimeType: "text/plain", filename: name, data: Data(body.utf8))
  }

  private let image = MessageAttachment(
    kind: .image, mimeType: "image/png", filename: "shot.png", data: Data([0x89, 0x50]))

  @Test("a Work turn carries an attached file's text in the shape the other clients send")
  func attachedFileReachesTheAgent() {
    let turn = workTurnPrompt("read this", attaching: [text("ship on Monday", name: "notes.md")])
    #expect(turn.text == "read this\n\nAttached file \"notes.md\":\nship on Monday")
    #expect(turn.images.isEmpty)
  }

  @Test("a Work turn of only a file sends the file")
  func fileWithoutWords() {
    let turn = workTurnPrompt("", attaching: [text("body", name: "a.txt")])
    #expect(turn.text == "Attached file \"a.txt\":\nbody")
  }

  @Test("an image goes to the agent as a data URL, beside the file text")
  func imageReachesTheAgent() {
    let turn = workTurnPrompt("look", attaching: [image, text("x", name: "b.txt")])
    #expect(turn.text == "look\n\nAttached file \"b.txt\":\nx")
    #expect(turn.images == ["data:image/png;base64,iVA="])
  }

  @MainActor
  @Test("a conversation in a project arms with the project's instructions and pinned files")
  func projectInstructionsReachTheSession() async throws {
    let environment = AppEnvironment(inMemory: true)
    await environment.recordOpened()
    let project = ProjectRecord(name: "Whelk", systemPrompt: "Write Swift 6.")
    try environment.projects.save(project)
    try environment.projects.addFile(
      ProjectFileRecord(projectId: project.id, filename: "STYLE.md", content: "No comments."))
    let record = try environment.conversations.createConversation(
      systemPrompt: "Answer in STE.", projectID: project.id)

    #expect(
      environment.systemPrompt(for: record.id)
        == "Write Swift 6.\n\n<file name=\"STYLE.md\">\nNo comments.\n</file>\n\nAnswer in STE.")
  }

  @MainActor
  @Test("a conversation with no instructions arms with none")
  func noInstructions() async throws {
    let key = SettingsKeys.defaultSystemPrompt
    let before = UserDefaults.standard.string(forKey: key)
    UserDefaults.standard.removeObject(forKey: key)
    defer { UserDefaults.standard.set(before, forKey: key) }
    let environment = AppEnvironment(inMemory: true)
    await environment.recordOpened()
    let record = try environment.conversations.createConversation()
    #expect(environment.systemPrompt(for: record.id) == nil)
  }

  @Test("approve, approve always and deny each take a shortcut that needs Command and Shift")
  func approvalShortcuts() throws {
    let options = [
      PermissionOption(id: PermissionOptionID("once"), label: "Allow", kind: .allow),
      PermissionOption(
        id: PermissionOptionID("always"), label: "Allow for session", kind: .allowAlways),
      PermissionOption(id: PermissionOptionID("no"), label: "Deny", kind: .deny),
      PermissionOption(id: PermissionOptionID("odd"), label: "Maybe", kind: .unknown),
      PermissionOption(id: PermissionOptionID("again"), label: "Allow again", kind: .allow),
    ]
    let shortcuts = permissionShortcuts(for: options)
    #expect(shortcuts.count == 3)
    #expect(shortcuts[PermissionOptionID("odd")] == nil)
    #expect(shortcuts[PermissionOptionID("again")] == nil, "one key answers one option")
    #expect(Set(shortcuts.values).count == 3)
    for shortcut in shortcuts.values {
      #expect(shortcut.modifiers.contains(.command))
      #expect(shortcut.modifiers.contains(.shift))
      #expect(shortcut != .defaultAction)
      #expect(shortcut != .cancelAction)
    }
    let always = try #require(shortcuts[PermissionOptionID("always")])
    #expect(always.modifiers.contains(.option))
  }
}
