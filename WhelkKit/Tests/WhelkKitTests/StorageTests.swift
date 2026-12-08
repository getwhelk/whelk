import Foundation
import Testing

@testable import WhelkKit

@Suite("Event-log storage")
struct StorageTests {

  private func makeStore() throws -> ConversationStore {
    ConversationStore(record: try WhelkRecord.inMemory())
  }

  @Test("every event round-trips through the store byte-identically")
  func roundTripThroughStore() throws {
    let store = try makeStore()
    let conversation = try store.createConversation()
    let samples = SessionEventCodingTests.samples
    try store.appendBatch(samples, to: conversation.id)
    let replayed = try store.events(for: conversation.id).map(\.event)
    #expect(replayed == samples)
  }

  @Test("renaming writes the title and leaves activity alone")
  func renameLeavesActivityAlone() throws {
    let store = try makeStore()
    var conversation = try store.createConversation(title: "Untitled thing")
    conversation.serverId = ServerID("srv-1")
    conversation.pinned = true
    try store.updateConversation(conversation)
    let before = try #require(try store.conversations().first { $0.id == conversation.id })

    try store.setTitle("What it actually became", id: conversation.id)

    let after = try #require(try store.conversations().first { $0.id == conversation.id })
    #expect(after.title == "What it actually became")
    #expect(after.updatedAt == before.updatedAt)
    #expect(after.pinned == before.pinned)
    #expect(after.serverId == before.serverId)
  }

  @Test("the agent-backend binding round-trips through the store")
  func armingBindingRoundTrips() throws {
    let store = try makeStore()
    var convo = try store.createConversation(title: "Refactor auth")
    convo.agentHarness = .opencode
    convo.agentHost = "http://gpu-box:41234"
    convo.agentWorkspace = "~/whelk"
    convo.agentSessionId = "sess_123"
    try store.updateConversation(convo)

    let reloaded = try #require(try store.conversation(id: convo.id))
    #expect(reloaded.agentHarness == .opencode)
    #expect(reloaded.agentHost == "http://gpu-box:41234")
    #expect(reloaded.agentWorkspace == "~/whelk")
    #expect(reloaded.agentSessionId == "sess_123")
  }

  @Test("the launch repair leaves an armed hub conversation alone")
  func repairSkipsArmedHubLogs() throws {
    let store = try makeStore()
    var convo = try store.createConversation(title: "armed")
    convo.agentHarness = .whelkHub
    convo.agentHost = "http://hub.local:41235"
    convo.agentSessionId = "sess_1"
    try store.updateConversation(convo)

    try store.appendBatch(
      [
        .messageStart(MessageStart(messageID: MessageID("m1"), role: .assistant, model: "m")),
        .messageDelta(MessageDelta(messageID: MessageID("m1"), text: "half a th")),
      ], to: convo.id)
    let before = try store.events(for: convo.id).count

    try store.repairInterruptedConversations()

    #expect(try store.events(for: convo.id).count == before)
  }

  @Test("the launch repair still terminates a plain interrupted turn")
  func repairStillTerminatesChatLogs() throws {
    let store = try makeStore()
    let convo = try store.createConversation(title: "plain chat")
    try store.appendBatch(
      [
        .messageStart(MessageStart(messageID: MessageID("m1"), role: .assistant, model: "m")),
        .messageDelta(MessageDelta(messageID: MessageID("m1"), text: "half a th")),
      ], to: convo.id)
    let before = try store.events(for: convo.id).count

    try store.repairInterruptedConversations()

    #expect(try store.events(for: convo.id).count > before)
  }

  @Test("appendFromAgent writes the events and the position they were read at together")
  func appendFromAgentIsAtomic() throws {
    let store = try makeStore()
    let convo = try store.createConversation(title: "armed")

    try store.appendFromAgent(
      [.messageStart(MessageStart(messageID: MessageID("m1"), role: .assistant, model: "m"))],
      to: convo.id,
      cursor: 41
    )

    let reloaded = try #require(try store.conversation(id: convo.id))
    #expect(reloaded.agentCursor == 41)
    #expect(try store.events(for: convo.id).count == 1)
  }

  @Test("the agent cursor only ever moves forward")
  func agentCursorIsMonotonic() throws {
    let store = try makeStore()
    let convo = try store.createConversation(title: "armed")

    try store.appendFromAgent([], to: convo.id, cursor: 100)
    try store.appendFromAgent([], to: convo.id, cursor: 40)
    #expect(try #require(try store.conversation(id: convo.id)).agentCursor == 100)
    try store.appendFromAgent([], to: convo.id, cursor: 140)
    #expect(try #require(try store.conversation(id: convo.id)).agentCursor == 140)
  }

  @Test("a nil cursor leaves the stored one alone")
  func agentCursorIgnoresNil() throws {
    let store = try makeStore()
    let convo = try store.createConversation(title: "armed")
    try store.appendFromAgent([], to: convo.id, cursor: 12)

    try store.appendFromAgent(
      [.messageStart(MessageStart(messageID: MessageID("m1"), role: .assistant))],
      to: convo.id,
      cursor: nil
    )
    #expect(try #require(try store.conversation(id: convo.id)).agentCursor == 12)
  }

  @Test("appendBatch(binding:) persists the event and the row together")
  func appendAndMutateIsAtomic() throws {
    let store = try makeStore()
    let convo = try store.createConversation(title: "arming")

    try store.appendBatch(
      [
        .agentBoundary(
          AgentBoundary(armed: true, harness: "opencode", host: "http://h:1", sessionId: "s1"))
      ],
      to: convo.id,
      binding: AgentBindingChange(harness: .opencode, host: "http://h:1", sessionID: "s1")
    )

    #expect(
      try store.events(for: convo.id).last?.event
        == .agentBoundary(
          AgentBoundary(armed: true, harness: "opencode", host: "http://h:1", sessionId: "s1")))
    let reloaded = try #require(try store.conversation(id: convo.id))
    #expect(reloaded.agentHarness == .opencode)
    #expect(reloaded.agentSessionId == "s1")
  }

  @Test("seq is dense, monotonic, and per-conversation")
  func seqAssignment() throws {
    let store = try makeStore()
    let a = try store.createConversation(title: "A")
    let b = try store.createConversation(title: "B")

    try store.append(.done(Done()), to: a.id)
    try store.appendBatch([.done(Done()), .done(Done())], to: b.id)
    try store.append(.done(Done()), to: a.id)

    #expect(try store.events(for: a.id).map(\.seq) == [0, 1])
    #expect(try store.events(for: b.id).map(\.seq) == [0, 1])
  }

  @Test("replay from a cursor is exclusive and ordered — the reconnect primitive")
  func replayFromCursor() throws {
    let store = try makeStore()
    let conversation = try store.createConversation()
    let events: [SessionEvent] = (1...5).map {
      .messageDelta(MessageDelta(messageID: MessageID("m"), text: "\($0)"))
    }
    try store.appendBatch(events, to: conversation.id)
    let tail = try store.events(for: conversation.id, after: EventCursor(seq: 2, device: ""))
    #expect(tail.map(\.seq) == [3, 4])
  }

  @Test("replay from a cursor keeps the other device's row at the same seq")
  func replayFromCursorKeepsTheOtherDevice() throws {
    let store = try makeStore()
    let conversation = try store.createConversation()
    try store.appendBatch(
      (1...3).map { .messageDelta(MessageDelta(messageID: MessageID("m"), text: "\($0)")) },
      to: conversation.id)
    try store.applyRemoteEvent(
      conversationID: conversation.id, device: "remote", seq: 1, timestampMillis: 1,
      typeTag: "done", payload: #"{"type":"done"}"#, chain: "")
    let tail = try store.events(for: conversation.id, after: EventCursor(seq: 1, device: ""))
    #expect(tail.map { "\($0.seq)/\($0.device)" } == ["1/remote", "2/"])
  }

  @Test("appending bumps updatedAt so the list sorts by activity")
  func updatedAtBumps() async throws {
    let store = try makeStore()
    let first = try store.createConversation(title: "first")
    _ = try store.createConversation(title: "second")
    try await Task.sleep(for: .milliseconds(2))
    try store.append(.done(Done()), to: first.id)
    let titles = try store.conversations().map(\.title)
    #expect(titles == ["first", "second"])
  }

  @Test("pinned conversations sort above recency")
  func pinnedSort() throws {
    let store = try makeStore()
    let old = try store.createConversation(title: "old-pinned")
    _ = try store.createConversation(title: "new")
    try store.setPinned(true, id: old.id)
    try store.append(.done(Done()), to: old.id)
    let titles = try store.conversations().map(\.title)
    #expect(titles.first == "old-pinned")
  }

  @Test("deleting a conversation cascades its events")
  func cascadeDelete() throws {
    let store = try makeStore()
    let keep = try store.createConversation(title: "keep")
    let drop = try store.createConversation(title: "drop")
    try store.append(.done(Done()), to: keep.id)
    try store.append(.done(Done()), to: drop.id)

    try store.deleteConversation(id: drop.id)

    #expect(try store.conversations().map(\.title) == ["keep"])
    #expect(try store.events(for: drop.id).isEmpty)
    #expect(try store.events(for: keep.id).count == 1)
  }

  @Test("transcript() folds the stored log")
  func transcriptFold() throws {
    let store = try makeStore()
    let conversation = try store.createConversation()
    let id = MessageID("m1")
    try store.appendBatch(
      [
        .messageStart(MessageStart(messageID: id, role: .assistant, model: "qwen")),
        .messageDelta(MessageDelta(messageID: id, text: "Hel")),
        .messageDelta(MessageDelta(messageID: id, text: "lo")),
        .messageEnd(MessageEnd(messageID: id, stopReason: .natural)),
        .done(Done()),
      ], to: conversation.id)

    let transcript = try store.transcript(for: conversation.id)
    #expect(transcript.messages.count == 1)
    #expect(transcript.messages.first?.text == "Hello")
    #expect(!transcript.isStreaming)
  }
}

extension StorageTests {
  @Test("agent-session linkage round-trips; plain chats stay nil")
  func agentSessionLinkage() throws {
    let store = try ConversationStore(record: WhelkRecord.inMemory())
    let work = try store.createConversation(title: "Work", agentSessionID: "ses_abc")
    let chat = try store.createConversation(title: "Chat")

    #expect(try store.conversation(id: work.id)?.agentSessionId == "ses_abc")
    #expect(try store.conversation(id: chat.id)?.agentSessionId == nil)
  }
}

extension StorageTests {
  @Test("a preset's connector ids round-trip through the column")
  func presetConnectorIDsRoundTrip() throws {
    let store = try ConversationStore(record: WhelkRecord.inMemory())
    let conversation = try store.createConversation(
      title: "From a preset",
      presetConnectorIDs: ["local_files", "github"]
    )

    #expect(
      try store.conversation(id: conversation.id)?.presetConnectorIDs == [
        "local_files", "github",
      ])
  }

  @Test("a conversation started from no preset stores an empty array, not null")
  func noPresetIsAnEmptyArray() throws {
    let store = try ConversationStore(record: WhelkRecord.inMemory())
    let conversation = try store.createConversation(title: "Plain")

    #expect(try store.conversation(id: conversation.id)?.presetConnectorIDs == [])
    #expect(try store.conversation(id: conversation.id)?.presetConnectorIds == "[]")
  }

  @Test("an id carrying a comma survives, which is why this is JSON and not a join")
  func anIDWithSeparatorsSurvives() throws {
    let store = try ConversationStore(record: WhelkRecord.inMemory())
    let conversation = try store.createConversation(
      title: "Odd",
      presetConnectorIDs: ["a,b", "c\"d"]
    )

    #expect(try store.conversation(id: conversation.id)?.presetConnectorIDs == ["a,b", "c\"d"])
  }
}
