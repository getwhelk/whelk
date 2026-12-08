import Foundation

public struct MessageAttachment: Sendable, Equatable, Codable, Identifiable {
  public enum Kind: String, Sendable, Codable, Equatable {
    case image
    case pdf
    case text

    public var isImagePart: Bool { self == .image }
  }

  public var id: String
  public var kind: Kind
  public var mimeType: String
  public var filename: String?
  public var data: Data

  public init(
    id: String = UUID().uuidString,
    kind: Kind,
    mimeType: String,
    filename: String? = nil,
    data: Data
  ) {
    self.id = id
    self.kind = kind
    self.mimeType = mimeType
    self.filename = filename
    self.data = data
  }

  public var dataURL: String {
    "data:\(mimeType);base64,\(data.base64EncodedString())"
  }

  public var base64: String {
    data.base64EncodedString()
  }
}
