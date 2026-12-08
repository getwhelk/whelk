import Foundation
import WhelkCore

enum ModelPricing {
  static let lastChecked: Date = {
    let parts = pricesLastChecked()
    guard parts.count >= 2 else { return .distantPast }
    return DateComponents(
      calendar: .current,
      timeZone: .gmt,
      year: Int(parts[0]),
      month: Int(parts[1])
    ).date ?? .distantPast
  }()

  static func spend(model: String?, promptTokens: Int64, completionTokens: Int64) -> Double? {
    estimatedSpendUsd(
      model: model,
      promptTokens: promptTokens,
      completionTokens: completionTokens
    )
  }
}
