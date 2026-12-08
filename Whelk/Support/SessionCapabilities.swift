import Foundation
import WhelkKit

enum SessionCapabilities {
  private static let researchPrefix = "session.research."
  private static let skillsPrefix = "session.skills."
  private static let memoryPrefix = "session.memory."

  static func research(for id: ConversationID) -> Bool {
    UserDefaults.standard.bool(forKey: researchPrefix + id.rawValue)
  }

  static func setResearch(_ on: Bool, for id: ConversationID) {
    let key = researchPrefix + id.rawValue
    if on {
      UserDefaults.standard.set(true, forKey: key)
    } else {
      UserDefaults.standard.removeObject(forKey: key)
    }
  }

  static func skills(for id: ConversationID) -> [String] {
    UserDefaults.standard.stringArray(forKey: skillsPrefix + id.rawValue) ?? []
  }

  static func setSkills(_ ids: [String], for id: ConversationID) {
    let key = skillsPrefix + id.rawValue
    if ids.isEmpty {
      UserDefaults.standard.removeObject(forKey: key)
    } else {
      UserDefaults.standard.set(ids, forKey: key)
    }
  }

  static func memory(for id: ConversationID) -> Bool {
    UserDefaults.standard.bool(forKey: memoryPrefix + id.rawValue)
  }

  static func setMemory(_ on: Bool, for id: ConversationID) {
    let key = memoryPrefix + id.rawValue
    if on {
      UserDefaults.standard.set(true, forKey: key)
    } else {
      UserDefaults.standard.removeObject(forKey: key)
    }
  }
}
