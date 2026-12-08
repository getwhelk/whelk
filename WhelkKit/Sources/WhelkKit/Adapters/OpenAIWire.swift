import Foundation

struct WireModelList: Decodable {
  var data: [WireModel]?
}

struct WireModel: Decodable {
  var id: String
  var ownedBy: String?
  var whelkExposure: String?

  enum CodingKeys: String, CodingKey {
    case id
    case ownedBy = "owned_by"
    case whelkExposure = "whelk_exposure"
  }
}

public enum ModelExposure: String, Sendable, Equatable, Codable, Hashable {
  case local
  case cloud

  public static let unstated: ModelExposure = .local
}

public struct ModelInfo: Sendable, Equatable, Codable, Identifiable, Hashable {
  public var id: String
  public var ownedBy: String?
  public var exposure: ModelExposure?
  public var reasoning: Bool

  public var resolvedExposure: ModelExposure { exposure ?? .unstated }

  public init(
    id: String, ownedBy: String? = nil, exposure: ModelExposure? = nil, reasoning: Bool = false
  ) {
    self.id = id
    self.ownedBy = ownedBy
    self.exposure = exposure
    self.reasoning = reasoning
  }

  private enum CodingKeys: String, CodingKey {
    case id, ownedBy, exposure, reasoning
  }

  public init(from decoder: Decoder) throws {
    let container = try decoder.container(keyedBy: CodingKeys.self)
    id = try container.decode(String.self, forKey: .id)
    ownedBy = try container.decodeIfPresent(String.self, forKey: .ownedBy)
    exposure = try container.decodeIfPresent(ModelExposure.self, forKey: .exposure)
    reasoning = try container.decodeIfPresent(Bool.self, forKey: .reasoning) ?? false
  }
}
