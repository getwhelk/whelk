#if os(iOS)
  import ActivityKit
  import Foundation

  struct ArmedSessionAttributes: ActivityAttributes {
    public struct ContentState: Codable, Hashable {
      public enum Phase: String, Codable, Hashable {
        case working
        case waitingForYou
      }

      public var phase: Phase
      public var since: Date

      public init(phase: Phase, since: Date) {
        self.phase = phase
        self.since = since
      }
    }

    public var sessionName: String
    public var host: String?

    public init(sessionName: String, host: String? = nil) {
      self.sessionName = sessionName
      self.host = host
    }
  }
#endif
