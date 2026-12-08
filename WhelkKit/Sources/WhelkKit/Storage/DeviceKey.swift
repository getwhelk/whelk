import Foundation

public enum DeviceKey {
  public static let account = "whelk.device.key"

  public static func loadOrCreate(in store: any SecretStore) throws -> String {
    if let existing = try store.secret(for: account), existing.count == 64 {
      return existing
    }
    let key = try DatabaseKey.generate()
    try store.setSecret(key, for: account)
    return key
  }

  public static func bytes(_ hex: String) -> [UInt8]? {
    guard hex.count == 64 else { return nil }
    var out: [UInt8] = []
    out.reserveCapacity(32)
    var index = hex.startIndex
    while index < hex.endIndex {
      let next = hex.index(index, offsetBy: 2)
      guard let byte = UInt8(hex[index..<next], radix: 16) else { return nil }
      out.append(byte)
      index = next
    }
    return out
  }
}
