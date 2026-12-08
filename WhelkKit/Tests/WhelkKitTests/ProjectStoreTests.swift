import Foundation
import Testing

@testable import WhelkKit

@Suite("Project store")
struct ProjectStoreTests {

  private func fixtures() throws -> (ProjectStore, ConversationStore) {
    let db = try WhelkRecord.inMemory()
    return (ProjectStore(record: db), ConversationStore(record: db))
  }

  @Test("a project round-trips and updates in place")
  func roundTrip() throws {
    let (store, _) = try fixtures()
    var project = ProjectRecord(name: "Whelk", systemPrompt: "Be terse.")
    try store.save(project)

    #expect(try store.project(id: project.id)?.name == "Whelk")
    project.name = "Whelk 2"
    try store.save(project)
    #expect(try store.projects().count == 1)
    #expect(try store.project(id: project.id)?.name == "Whelk 2")
  }

  @Test("a project's workspace round-trips, and absent is nil")
  func workspace() throws {
    let (store, _) = try fixtures()
    let bare = ProjectRecord(name: "Notes")
    try store.save(bare)
    #expect(try store.project(id: bare.id)?.workspace == nil)

    var project = ProjectRecord(name: "Whelk", workspace: "/home/dg/src/whelk")
    try store.save(project)
    #expect(try store.project(id: project.id)?.workspace == "/home/dg/src/whelk")
    project.workspace = nil
    try store.save(project)
    #expect(try store.project(id: project.id)?.workspace == nil)
  }

  @Test("pinned files add, list in order, and remove")
  func files() throws {
    let (store, _) = try fixtures()
    let project = ProjectRecord(name: "P")
    try store.save(project)
    let a = ProjectFileRecord(projectId: project.id, filename: "a.md", content: "alpha")
    let b = ProjectFileRecord(projectId: project.id, filename: "b.md", content: "beta")
    try store.addFile(a)
    try store.addFile(b)

    #expect(try store.files(for: project.id).map(\.filename) == ["a.md", "b.md"])
    try store.removeFile(id: a.id)
    #expect(try store.files(for: project.id).map(\.filename) == ["b.md"])
  }

  @Test("deleting a project cascades its files and unlinks its conversations")
  func deleteCascadesAndUnlinks() throws {
    let (store, conversations) = try fixtures()
    let project = ProjectRecord(name: "P")
    try store.save(project)
    try store.addFile(ProjectFileRecord(projectId: project.id, filename: "f.md", content: "x"))
    let convo = try conversations.createConversation(title: "in project", projectID: project.id)
    #expect(try conversations.conversation(id: convo.id)?.projectId == project.id)

    try store.delete(id: project.id)

    #expect(try store.files(for: project.id).isEmpty)
    let after = try conversations.conversation(id: convo.id)
    #expect(after != nil)
    #expect(after?.projectId == nil)
  }
}
