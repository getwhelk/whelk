import Foundation
import Testing

@testable import Whelk
@testable import WhelkKit

struct RecordSealTests {
  @Test("A record nobody touched, or one written before the seal existed, shows no badge")
  func quietStates() {
    #expect(RecordSealCheck.label(.intact, .signed) == nil)
    #expect(RecordSealCheck.label(.unsealed, .unsigned) == nil)
  }

  @Test("An entry changed after it was written says so")
  func rewritten() throws {
    let label = try #require(
      RecordSealCheck.label(.broken(atSeq: 2, reason: .rewritten), .unsigned))
    #expect(label.contains("changed after it was written"))
  }

  @Test("Every break has a sentence, and none of them is empty")
  func everyBreakSpeaks() throws {
    for reason in [SealBreak.rewritten, .removed, .reordered] {
      let label = try #require(
        RecordSealCheck.label(.broken(atSeq: 1, reason: reason), .unsigned))
      #expect(label.hasPrefix("Seal broken:"))
    }
  }

  @Test("A signature that no longer matches is a broken seal even when the chain is intact")
  func forged() throws {
    let label = try #require(RecordSealCheck.label(.intact, .forged))
    #expect(label.contains("signature no longer matches"))
  }

  @Test("A conversation nobody signed shows nothing, because unsigned is not broken")
  func unsignedIsQuiet() {
    #expect(RecordSealCheck.label(.intact, .unsigned) == nil)
  }
}

struct RecordSigningTests {
  private func store() throws -> ConversationStore {
    ConversationStore(
      record: try WhelkRecord.inMemory(deviceSecrets: InMemorySecretStore()),
      projector: RustProjector())
  }

  private func conversation(_ store: ConversationStore) throws -> ConversationID {
    try store.createConversation(title: "Sealed").id
  }

  @Test("A device key is minted once and read back the same")
  func deviceKeyIsStable() throws {
    let secrets = InMemorySecretStore()
    let first = try DeviceKey.loadOrCreate(in: secrets)
    let second = try DeviceKey.loadOrCreate(in: secrets)
    #expect(first == second)
    #expect(DeviceKey.bytes(first)?.count == 32)
  }

  @Test("A key this build cannot read is refused rather than truncated")
  func deviceKeyRefusesWhatItCannotRead() {
    #expect(DeviceKey.bytes("") == nil)
    #expect(DeviceKey.bytes("abc") == nil)
    #expect(DeviceKey.bytes(String(repeating: "z", count: 64)) == nil)
    #expect(DeviceKey.bytes(String(repeating: "ab", count: 31)) == nil)
  }

  @Test("A turn still being written carries no signature")
  func midTurnIsUnsigned() throws {
    let store = try store()
    let id = try conversation(store)
    _ = try store.appendBatch(
      [.messageDelta(MessageDelta(messageID: MessageID("m"), text: "one"))], to: id)
    #expect(try store.recordSeal(for: id) == nil)
  }

  @Test("A turn that comes to rest is signed without anybody asking")
  func restingTurnIsSigned() throws {
    let store = try store()
    let id = try conversation(store)
    _ = try store.appendBatch(
      [
        .messageDelta(MessageDelta(messageID: MessageID("m"), text: "one")),
        .done(Done()),
      ], to: id)
    #expect(try store.recordSeal(for: id) != nil)
    let report = try store.sealReport(for: id)
    #expect(report.state == .intact)
    #expect(report.signature == .signed)
  }

  @Test("A turn signed at rest still verifies after another device writes the same seqs")
  func anotherDevicesRowsDoNotMoveThisDevicesSeal() throws {
    let store = try store()
    let id = try conversation(store)
    for seq in [Int64(1), 2] {
      try store.applyRemoteEvent(
        conversationID: id, device: "other-device", seq: seq, timestampMillis: 1_700_000_000_000,
        typeTag: "message_delta",
        payload:
          "{\"type\":\"message_delta\",\"message_id\":\"o\",\"channel\":\"text\",\"text\":\"theirs\"}",
        chain: "")
    }
    _ = try store.appendBatch(
      [
        .messageDelta(MessageDelta(messageID: MessageID("m"), text: "mine")),
        .done(Done()),
      ], to: id)
    try store.applyRemoteEvent(
      conversationID: id, device: "other-device", seq: 4, timestampMillis: 1_700_000_000_000,
      typeTag: "message_delta",
      payload:
        "{\"type\":\"message_delta\",\"message_id\":\"o\",\"channel\":\"text\",\"text\":\"late\"}",
      chain: "")
    #expect(try store.recordSeal(for: id) != nil)
    #expect(try store.sealReport(for: id).signature == .signed)
  }

  private struct DroppingSession: ChatSession {
    let assistant: MessageID

    func stream(_ request: ChatRequest) -> AsyncStream<SessionEvent> {
      AsyncStream { continuation in
        continuation.yield(.messageStart(MessageStart(messageID: assistant, role: .assistant)))
        continuation.yield(.messageDelta(MessageDelta(messageID: assistant, text: "part")))
        continuation.yield(
          .error(
            SessionError(
              code: .network, message: "", messageID: assistant, messageKey: .connectionDropped)))
        continuation.finish()
      }
    }
  }

  private func dropATurn(in id: ConversationID, of store: ConversationStore) async throws {
    let request = ChatRequest(model: "mock", messages: [ChatMessage(role: .user, content: "hi")])
    try await SessionRunner(store: store).run(
      request, in: id, using: DroppingSession(assistant: request.assistantMessageID),
      options: .init(userText: "hi"))
  }

  private func verdict(_ store: ConversationStore, _ id: ConversationID) throws -> (
    SealState, SignatureState
  ) {
    let report = try store.sealReport(for: id)
    return (report.state, report.signature)
  }

  @Test("A turn that drops mid-stream leaves the seal valid")
  func droppedTurnKeepsTheSeal() async throws {
    let store = try store()
    let id = try conversation(store)
    try await dropATurn(in: id, of: store)
    let (state, signature) = try verdict(store, id)
    #expect(state == .intact)
    #expect(signature == .signed)
    #expect(RecordSealCheck.label(state, signature) == nil)
  }

  @Test("A broken seal recovers into a new sealed conversation, and the old one stays")
  func brokenSealRecoversIntoANewSealedConversation() async throws {
    let secrets = InMemorySecretStore()
    let seed = try #require(DeviceKey.bytes(try DeviceKey.loadOrCreate(in: secrets)))
    let device = try #require(devicePublicKey(secretKey: Data(seed)))
    let store = ConversationStore(
      record: try WhelkRecord.inMemory(deviceSecrets: secrets), projector: RustProjector())
    let id = try conversation(store)
    try await dropATurn(in: id, of: store)
    try store.applyRemoteEvent(
      conversationID: id, device: device, seq: 1000,
      timestampMillis: 1_700_000_000_000, typeTag: "message_delta",
      payload:
        "{\"type\":\"message_delta\",\"message_id\":\"x\",\"channel\":\"text\",\"text\":\"forged\"}",
      chain: "not the chain")
    #expect(RecordSealCheck.label(try verdict(store, id).0, .unsigned) != nil)

    let copy = try #require(try store.startSealedCopy(from: id))
    let (state, signature) = try verdict(store, copy.id)
    #expect(state == .intact)
    #expect(signature == .signed)
    #expect(try store.transcript(for: copy.id).messages.last?.text == "part")
    #expect(RecordSealCheck.label(try verdict(store, id).0, .unsigned) != nil)
  }

  @Test("A conversation with no finished message has nothing to copy")
  func nothingFinishedHasNothingToCopy() throws {
    let store = try store()
    let id = try conversation(store)
    _ = try store.appendBatch(
      [.messageStart(MessageStart(messageID: MessageID("a"), role: .assistant))], to: id)
    #expect(try store.startSealedCopy(from: id) == nil)
  }

  @Test("The seal says what it proves and what it does not")
  func theMeaningSaysBothHalves() {
    #expect(RecordSealCheck.meaning.contains("does not show"))
    #expect(!RecordSealCheck.meaning.contains("\u{2014}"))
  }

  @Test("A store with no device key writes a chain and signs nothing")
  func noDeviceKeyStillChains() throws {
    let store = ConversationStore(record: try WhelkRecord.inMemory(), projector: RustProjector())
    let id = try store.createConversation(title: "Unsigned").id
    _ = try store.appendBatch([.done(Done())], to: id)
    #expect(try store.recordSeal(for: id) == nil)
    #expect(try store.sealReport(for: id).state == .intact)
  }
}
