import Foundation

public struct MentionGrantRecord: Codable, Sendable, Equatable, Identifiable {
  public var id: String
  public var name: String
  public var token: String
  public var grantedAt: Date

  public init(id: String = UUID().uuidString, name: String, token: String, grantedAt: Date = Date())
  {
    self.id = id
    self.name = name
    self.token = token
    self.grantedAt = grantedAt
  }
}

extension MentionGrantRecord {
  init(_ row: MentionGrantRow) {
    self.init(
      id: row.id, name: row.name, token: row.token,
      grantedAt: Date(timeIntervalSince1970: Double(row.grantedAt)))
  }

  var row: MentionGrantRow {
    MentionGrantRow(
      id: id, name: name, token: token, grantedAt: Int64(grantedAt.timeIntervalSince1970))
  }
}

public struct MentionGrantStore: Sendable {
  private let record: WhelkRecord

  public init(record: WhelkRecord) {
    self.record = record
  }

  public func grants() throws -> [MentionGrantRecord] {
    try record.store.mentionGrants().map(MentionGrantRecord.init)
  }

  public func add(_ grant: MentionGrantRecord) throws {
    try record.store.addMentionGrant(grant: grant.row)
  }

  public func remove(id: String) throws {
    try record.store.removeMentionGrant(id: id)
  }
}
