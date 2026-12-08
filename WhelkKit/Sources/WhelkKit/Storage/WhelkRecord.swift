import Foundation
import Synchronization

public final class WhelkRecord: Sendable {
  let store: Record
  let changes = RecordChanges()

  private init(store: Record) {
    self.store = store
    store.setObserver(observer: changes)
  }

  public static func open(
    path: String, secrets: any SecretStore, deviceSecrets: (any SecretStore)?
  ) throws -> WhelkRecord {
    let key = try DatabaseKey.loadOrCreate(in: secrets)
    do {
      return WhelkRecord(
        store: try Record.open(
          path: path, passphrase: Data(key.utf8), origin: .apple,
          deviceSeed: deviceSeed(in: deviceSecrets)))
    } catch let refusal as RecordError {
      throw RecordOpenError(refusal)
    }
  }

  public static func inMemory(deviceSecrets: (any SecretStore)? = nil) throws -> WhelkRecord {
    WhelkRecord(store: try Record.inMemory(deviceSeed: deviceSeed(in: deviceSecrets)))
  }

  public static func companionPaths(for path: String) -> [String] {
    ["-wal", "-shm", "-journal"].map { path + $0 }
  }

  private static func deviceSeed(in secrets: (any SecretStore)?) -> Data? {
    guard let secrets, let hex = try? DeviceKey.loadOrCreate(in: secrets) else { return nil }
    return DeviceKey.bytes(hex).map { Data($0) }
  }

  func observe<Value: Sendable>(
    when matches: @escaping @Sendable (RecordChange) -> Bool,
    removingDuplicates same: (@Sendable (Value, Value) -> Bool)? = nil,
    read: @escaping @Sendable () throws -> Value
  ) -> AsyncThrowingStream<Value, any Error> {
    let (values, output) = AsyncThrowingStream<Value, any Error>.makeStream(
      bufferingPolicy: .bufferingNewest(1))
    let (signals, signal) = AsyncStream<Void>.makeStream(bufferingPolicy: .bufferingNewest(1))
    let watch = changes.watch(matches, wake: signal)
    signal.yield()
    let reader = Task.detached(priority: .userInitiated) {
      var last: Value?
      for await _ in signals {
        let value: Value
        do {
          value = try read()
        } catch {
          output.finish(throwing: error)
          return
        }
        if let last, let same, same(last, value) { continue }
        last = value
        output.yield(value)
      }
      output.finish()
    }
    output.onTermination = { [changes] _ in
      reader.cancel()
      changes.stop(watch)
      signal.finish()
    }
    return values
  }
}

final class RecordChanges: RecordObserver, Sendable {
  private struct Watch {
    let matches: @Sendable (RecordChange) -> Bool
    let wake: AsyncStream<Void>.Continuation
  }

  private struct Watches {
    var next: UInt64 = 0
    var held: [UInt64: Watch] = [:]
  }

  private let watches = Mutex(Watches())

  func changed(change: RecordChange) {
    let woken = watches.withLock { $0.held.values.filter { $0.matches(change) }.map(\.wake) }
    for wake in woken { wake.yield() }
  }

  func watch(
    _ matches: @escaping @Sendable (RecordChange) -> Bool,
    wake: AsyncStream<Void>.Continuation
  ) -> UInt64 {
    watches.withLock { state in
      state.next += 1
      state.held[state.next] = Watch(matches: matches, wake: wake)
      return state.next
    }
  }

  func stop(_ watch: UInt64) {
    _ = watches.withLock { $0.held.removeValue(forKey: watch) }
  }
}

extension RecordChange {
  func touches(_ table: String, conversation: ConversationID? = nil) -> Bool {
    guard tables.contains(table) else { return false }
    guard let conversation, !conversationIds.isEmpty else { return true }
    return conversationIds.contains(conversation.rawValue)
  }
}

public enum RecordOpenError: Error, Equatable {
  case keyRejected
  case newerThanThisBuild
  case noSpace
  case adoptionRefused(AdoptionRefusal)
  case failed(String)

  init(_ refusal: RecordError) {
    switch refusal {
    case .KeyRejected: self = .keyRejected
    case .NewerThanThisBuild: self = .newerThanThisBuild
    case .NoSpace: self = .noSpace
    case .AdoptionRefused(let reason): self = .adoptionRefused(reason)
    case .Sqlite(let detail): self = .failed(detail)
    }
  }

  public var offersNewRecord: Bool { self == .keyRejected }

  public var userMessage: String? {
    switch self {
    case .keyRejected:
      String(
        localized:
          "The key that unlocks this record is not in the keychain, or the file is damaged. This can happen after a restore. Try again first.",
        bundle: .module,
        comment: "Shown when the record does not open with the key in the keychain.")
    case .newerThanThisBuild:
      String(
        localized:
          "A newer version of Whelk wrote this record, so this version cannot read it safely. The record is intact. Update Whelk to open it.",
        bundle: .module,
        comment: "Shown when the database on disk was written by a newer build.")
    case .noSpace:
      String(
        localized:
          "The device is out of storage, so Whelk did not change the record. Free some space and try again.",
        bundle: .module,
        comment: "Shown when the record cannot open because the disk is full.")
    case .adoptionRefused:
      String(
        localized:
          "Whelk could not bring this record up to date, so it left the record as it was. The record is intact. Update Whelk, then try again.",
        bundle: .module,
        comment: "Shown when the first open of a record from an older build refuses the upgrade."
      )
    case .failed:
      nil
    }
  }
}

extension Date {
  init(recordMillis millis: Int64) {
    self.init(timeIntervalSince1970: Double(millis) / 1000)
  }

  var recordMillis: Int64 {
    Int64((timeIntervalSince1970 * 1000).rounded())
  }
}
