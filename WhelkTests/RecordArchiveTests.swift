import Foundation
import Testing

@testable import Whelk
@testable import WhelkKit

@Suite("Record archive")
struct RecordArchiveTests {

  private let passphrase = "correct horse battery staple"

  private func store() throws -> (ConversationStore, ProjectStore, ServerStore) {
    let database = try WhelkRecord.inMemory()
    return (
      ConversationStore(record: database, projector: RustProjector()),
      ProjectStore(record: database),
      ServerStore(
        record: database, secrets: InMemorySecretStore(), chatWire: RustChatWire(),
        anthropicWire: RustAnthropicWire())
    )
  }

  private func seed(
    _ conversations: ConversationStore, _ projects: ProjectStore, _ servers: ServerStore
  ) throws -> ConversationRecord {
    let project = ProjectRecord(name: "Tide tables", systemPrompt: "Be terse.")
    try projects.save(project)
    try servers.save(
      ServerConfig(
        name: "Studio", baseURL: URL(string: "http://192.168.1.10:1234")!,
        defaultModel: "qwen3-30b"),
      apiKey: "sk-not-a-real-key")

    let conversation = try conversations.createConversation(
      title: "Whelks", modelID: "qwen3-30b", projectID: project.id,
      pinned: true, createdAt: Date(timeIntervalSince1970: 1_600_000_000))
    let id = MessageID("m1")
    try conversations.importEvents(
      [
        (
          Date(timeIntervalSince1970: 1_700_000_000),
          .messageStart(MessageStart(messageID: id, role: .user))
        ),
        (
          Date(timeIntervalSince1970: 1_700_000_001),
          .messageDelta(MessageDelta(messageID: id, text: "hello"))
        ),
        (
          Date(timeIntervalSince1970: 1_700_000_002),
          .messageEnd(MessageEnd(messageID: id, stopReason: .natural))
        ),
        (Date(timeIntervalSince1970: 1_700_000_003), .done(Done())),
      ], to: conversation.id)
    return conversation
  }

  @Test("a record survives export and import")
  func roundTrips() async throws {
    let (conversations, projects, servers) = try store()
    _ = try seed(conversations, projects, servers)
    let sealed = try await RecordArchiveCoder.export(
      conversations: conversations, passphrase: passphrase)

    let (freshConversations, freshProjects, freshServers) = try store()
    let summary = try await RecordArchiveCoder.restore(
      sealed, passphrase: passphrase, conversations: freshConversations)

    #expect(
      summary
        == RecordArchiveImport(
          conversations: 1, projects: 1, servers: 1, serversNeedingKeys: 1))

    let restored = try #require(try freshConversations.conversations().first)
    #expect(restored.title == "Whelks")
    #expect(restored.modelId == "qwen3-30b")
    #expect(restored.pinned)
    #expect(restored.createdAt == Date(timeIntervalSince1970: 1_600_000_000))
    #expect(try freshProjects.projects().first?.name == "Tide tables")
    #expect(try freshServers.servers().first?.name == "Studio")
  }

  @Test("the log keeps the times it carried")
  func timesSurvive() async throws {
    let (conversations, projects, servers) = try store()
    _ = try seed(conversations, projects, servers)
    let sealed = try await RecordArchiveCoder.export(
      conversations: conversations, passphrase: passphrase)

    let (fresh, freshProjects, freshServers) = try store()
    try await RecordArchiveCoder.restore(sealed, passphrase: passphrase, conversations: fresh)

    let restored = try #require(try fresh.conversations().first)
    let events = try fresh.events(for: restored.id)
    #expect(events.count == 4)
    #expect(events[0].timestamp == Date(timeIntervalSince1970: 1_700_000_000))
    #expect(events[2].timestamp == Date(timeIntervalSince1970: 1_700_000_002))
    #expect(events[3].timestamp == Date(timeIntervalSince1970: 1_700_000_003))
  }

  @Test("importing twice makes two records rather than overwriting one")
  func importingTwiceDoesNotClobber() async throws {
    let (conversations, projects, servers) = try store()
    _ = try seed(conversations, projects, servers)
    let sealed = try await RecordArchiveCoder.export(
      conversations: conversations, passphrase: passphrase)

    let (fresh, freshProjects, freshServers) = try store()
    for _ in 0..<2 {
      try await RecordArchiveCoder.restore(sealed, passphrase: passphrase, conversations: fresh)
    }
    #expect(try fresh.conversations().count == 2)
    #expect(try freshProjects.projects().count == 2)
    let ids = Set(try fresh.conversations().map(\.id))
    #expect(ids.count == 2, "the two imports must not share an id")
  }

  @Test("the API key does not travel, and the archive says one is needed")
  func noSecretTravels() async throws {
    let (conversations, projects, servers) = try store()
    _ = try seed(conversations, projects, servers)
    let sealed = try await RecordArchiveCoder.export(
      conversations: conversations, passphrase: passphrase)

    let (fresh, freshProjects, freshServers) = try store()
    let summary = try await RecordArchiveCoder.restore(
      sealed, passphrase: passphrase, conversations: fresh)
    #expect(summary.serversNeedingKeys == 1)
    #expect(try freshServers.servers().first?.hasAPIKey == false)
  }

  @Test("a conversation keeps its project, by position")
  func theProjectLinkSurvives() async throws {
    let (conversations, projects, servers) = try store()
    _ = try seed(conversations, projects, servers)
    let sealed = try await RecordArchiveCoder.export(
      conversations: conversations, passphrase: passphrase)

    let (fresh, freshProjects, freshServers) = try store()
    try await RecordArchiveCoder.restore(sealed, passphrase: passphrase, conversations: fresh)

    let restored = try #require(try fresh.conversations().first)
    let project = try #require(try freshProjects.projects().first)
    #expect(restored.projectId == project.id, "the link must be re-made against the fresh id")
  }

  @Test("an empty record exports and imports")
  func anEmptyRecordRoundTrips() async throws {
    let (conversations, projects, servers) = try store()
    let sealed = try await RecordArchiveCoder.export(
      conversations: conversations, passphrase: passphrase)

    let (fresh, freshProjects, freshServers) = try store()
    let summary = try await RecordArchiveCoder.restore(
      sealed, passphrase: passphrase, conversations: fresh)
    #expect(summary == RecordArchiveImport())
  }

  @Test("a wrong passphrase never reaches the record")
  func aWrongPassphraseStopsAtTheSeal() async throws {
    let (conversations, projects, servers) = try store()
    _ = try seed(conversations, projects, servers)
    let sealed = try await RecordArchiveCoder.export(
      conversations: conversations, passphrase: passphrase)

    let (fresh, freshProjects, freshServers) = try store()
    await #expect(throws: RecordArchiveError.WrongPassphraseOrDamaged) {
      try await RecordArchiveCoder.restore(sealed, passphrase: "wrong", conversations: fresh)
    }
    #expect(try fresh.conversations().isEmpty, "a refused import must write nothing")
  }

  private func sealedArchive(events: [(Int64, String)]) async throws -> Data {
    let (source, _, _) = try store()
    for (seq, (millis, json)) in events.enumerated() {
      let type = try #require(
        try JSONSerialization.jsonObject(with: Data(json.utf8)) as? [String: Any])["type"]
      try source.applyRemoteEvent(
        conversationID: ConversationID("archived"), device: "", seq: Int64(seq),
        timestampMillis: millis, typeTag: try #require(type as? String), payload: json, chain: "")
    }
    return try await RecordArchiveCoder.export(conversations: source, passphrase: passphrase)
  }

  private func archived(_ timestampMs: Int64, _ json: String) -> (Int64, String) {
    (timestampMs, json)
  }

  private func eventJSON(_ event: SessionEvent) throws -> String {
    String(decoding: try JSONEncoder().encode(event), as: UTF8.self)
  }

  @Test("an event this build cannot read is counted, not swallowed")
  func anUndecodableEventIsCounted() async throws {
    let id = MessageID("m1")
    let good = try eventJSON(.messageStart(MessageStart(messageID: id, role: .user)))
    let alsoGood = try eventJSON(.messageEnd(MessageEnd(messageID: id, stopReason: .natural)))
    let ends = try eventJSON(.done(Done()))
    let file = try await sealedArchive(events: [
      archived(1_700_000_000_000, good),
      archived(1_700_000_001_000, #"{"type":"message_delta"}"#),
      archived(1_700_000_002_000, alsoGood),
      archived(1_700_000_003_000, ends),
    ])

    let (fresh, freshProjects, freshServers) = try store()
    let summary = try await RecordArchiveCoder.restore(
      file, passphrase: passphrase, conversations: fresh)

    #expect(summary.eventsDropped == 1)
    #expect(summary.conversations == 1)
    let restored = try #require(try fresh.conversations().first)
    #expect(try fresh.events(for: restored.id).count == 3, "the readable events must survive")
  }

  @Test("an archive taken mid-turn does not restore as a conversation still streaming")
  func anUnterminatedLogIsRepairedOnImport() async throws {
    let id = MessageID("m1")
    let start = try eventJSON(.messageStart(MessageStart(messageID: id, role: .assistant)))
    let delta = try eventJSON(.messageDelta(MessageDelta(messageID: id, text: "half a th")))
    let file = try await sealedArchive(events: [
      archived(1_700_000_000_000, start),
      archived(1_700_000_001_000, delta),
    ])

    let (fresh, freshProjects, freshServers) = try store()
    try await RecordArchiveCoder.restore(file, passphrase: passphrase, conversations: fresh)

    let restored = try #require(try fresh.conversations().first)
    let events = try fresh.events(for: restored.id)
    #expect(events.count == 5, "the two imported events, plus error, messageEnd and done")
    #expect(events.last?.event.typeTag == "done")
    #expect(events[1].event.typeTag == "message_delta", "what arrived must be kept")
  }

  @Test("importing does not terminate a turn that is streaming right now")
  func aLiveTurnIsNotRepairedByAnImport() async throws {
    let (conversations, projects, servers) = try store()
    let live = try conversations.createConversation(title: "Streaming right now")
    let id = MessageID("live")
    try conversations.importEvents(
      [
        (Date(), .messageStart(MessageStart(messageID: id, role: .assistant))),
        (Date(), .messageDelta(MessageDelta(messageID: id, text: "still going"))),
      ], to: live.id)
    let before = try conversations.events(for: live.id).count

    let ended = MessageID("m1")
    let file = try await sealedArchive(events: [
      archived(
        1_700_000_000_000, try eventJSON(.messageStart(MessageStart(messageID: ended, role: .user)))
      ),
      archived(1_700_000_001_000, try eventJSON(.done(Done()))),
    ])
    try await RecordArchiveCoder.restore(file, passphrase: passphrase, conversations: conversations)

    #expect(
      try conversations.events(for: live.id).count == before,
      "the import must not append anything to a conversation it did not create")
    #expect(
      try conversations.events(for: live.id).last?.event.typeTag == "message_delta",
      "the live turn's log must still end where the runner left it")
  }
}
