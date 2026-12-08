import Foundation

public struct Agent: Equatable, Sendable, Identifiable {
  public let id: String
  public let name: String
  public let mascot: String
  public let soul: String
  public let workspaces: [String]
  public let route: String?
  public let rung: String?
  public let createdAt: Int64
  public let updatedAt: Int64

  public init(
    id: String, name: String, mascot: String, soul: String, workspaces: [String],
    route: String?, rung: String?, createdAt: Int64, updatedAt: Int64
  ) {
    self.id = id
    self.name = name
    self.mascot = mascot
    self.soul = soul
    self.workspaces = workspaces
    self.route = route
    self.rung = rung
    self.createdAt = createdAt
    self.updatedAt = updatedAt
  }
}

public struct HabitCadence: Equatable, Sendable {
  public let every: String
  public let minute: UInt32?
  public let minuteOfDay: UInt32?
  public let weekday: UInt32?

  public init(every: String, minute: UInt32?, minuteOfDay: UInt32?, weekday: UInt32?) {
    self.every = every
    self.minute = minute
    self.minuteOfDay = minuteOfDay
    self.weekday = weekday
  }

  public static func daily(hour: Int, minute: Int) -> HabitCadence {
    HabitCadence(
      every: "daily", minute: nil, minuteOfDay: UInt32(max(0, hour) * 60 + max(0, minute)),
      weekday: nil)
  }
}

public struct Habit: Equatable, Sendable, Identifiable {
  public let id: String
  public let agent: String
  public let prompt: String
  public let cadence: HabitCadence
  public let offsetMinutes: Int64
  public let paused: Bool
  public let createdAt: Int64
  public let lastRunAt: Int64?
  public let lastOutcome: String?

  public init(
    id: String, agent: String, prompt: String, cadence: HabitCadence, offsetMinutes: Int64,
    paused: Bool, createdAt: Int64, lastRunAt: Int64?, lastOutcome: String?
  ) {
    self.id = id
    self.agent = agent
    self.prompt = prompt
    self.cadence = cadence
    self.offsetMinutes = offsetMinutes
    self.paused = paused
    self.createdAt = createdAt
    self.lastRunAt = lastRunAt
    self.lastOutcome = lastOutcome
  }
}

public struct AgentClient: Sendable {
  public static func agents(
    baseURL: URL, token: String?, urlSession: URLSession? = nil,
    timeout: TimeInterval = SeatClient.requestTimeout
  ) async throws -> [Agent] {
    let body = try await ServerModelsClient.send(
      "GET", "agents", body: nil, baseURL: baseURL, token: token, urlSession: urlSession,
      timeout: timeout)
    guard let wire = try? JSONDecoder().decode(AgentsWire.self, from: Data(body.utf8)) else {
      throw AdapterError.serverAnswerUnreadable
    }
    return wire.agents.map { $0.model() }
  }

  public static func createAgent(
    name: String, mascot: String, soul: String, baseURL: URL, token: String?,
    urlSession: URLSession? = nil, timeout: TimeInterval = SeatClient.requestTimeout
  ) async throws -> Agent {
    let body = try await ServerModelsClient.send(
      "POST", "agents",
      body: ServerModelsClient.jsonString(["name": name, "mascot": mascot, "soul": soul]),
      baseURL: baseURL, token: token, urlSession: urlSession, timeout: timeout)
    return try decodeAgent(body)
  }

  public static func updateSoul(
    id: String, soul: String, baseURL: URL, token: String?, urlSession: URLSession? = nil,
    timeout: TimeInterval = SeatClient.requestTimeout
  ) async throws -> Agent {
    let body = try await ServerModelsClient.send(
      "PUT", "agents/\(id)", body: ServerModelsClient.jsonString(["soul": soul]),
      baseURL: baseURL, token: token, urlSession: urlSession, timeout: timeout)
    return try decodeAgent(body)
  }

  public static func forgetAgent(
    id: String, baseURL: URL, token: String?, urlSession: URLSession? = nil,
    timeout: TimeInterval = SeatClient.requestTimeout
  ) async throws {
    _ = try await ServerModelsClient.send(
      "DELETE", "agents/\(id)", body: nil, baseURL: baseURL, token: token, urlSession: urlSession,
      timeout: timeout)
  }

  public static func openConversation(
    id: String, baseURL: URL, token: String?, urlSession: URLSession? = nil,
    timeout: TimeInterval = SeatClient.requestTimeout
  ) async throws -> String {
    let body = try await ServerModelsClient.send(
      "POST", "agents/\(id)/conversation", body: nil, baseURL: baseURL, token: token,
      urlSession: urlSession, timeout: timeout)
    guard let wire = try? JSONDecoder().decode(ConversationWire.self, from: Data(body.utf8)) else {
      throw AdapterError.serverAnswerUnreadable
    }
    return wire.sessionId
  }

  public static func memory(
    id: String, baseURL: URL, token: String?, urlSession: URLSession? = nil,
    timeout: TimeInterval = SeatClient.requestTimeout
  ) async throws -> [MemoryEntry] {
    let body = try await ServerModelsClient.send(
      "GET", "agents/\(id)/memory", body: nil, baseURL: baseURL, token: token,
      urlSession: urlSession, timeout: timeout)
    guard let wire = try? JSONDecoder().decode(MemoryListWire.self, from: Data(body.utf8)) else {
      throw AdapterError.serverAnswerUnreadable
    }
    return wire.entries.map {
      MemoryEntry(
        id: $0.id, text: $0.text, tags: $0.tags ?? [], parentID: $0.parentId,
        createdAt: $0.createdAt ?? 0)
    }
  }

  public static func addMemory(
    id: String, text: String, baseURL: URL, token: String?, urlSession: URLSession? = nil,
    timeout: TimeInterval = SeatClient.requestTimeout
  ) async throws -> MemoryEntry {
    let body = try await ServerModelsClient.send(
      "POST", "agents/\(id)/memory", body: ServerModelsClient.jsonString(["text": text]),
      baseURL: baseURL, token: token, urlSession: urlSession, timeout: timeout)
    return try decodeEntry(body)
  }

  public static func editMemory(
    id: String, entry: UInt64, text: String, baseURL: URL, token: String?,
    urlSession: URLSession? = nil, timeout: TimeInterval = SeatClient.requestTimeout
  ) async throws -> MemoryEntry {
    let body = try await ServerModelsClient.send(
      "PUT", "agents/\(id)/memory/\(entry)", body: ServerModelsClient.jsonString(["text": text]),
      baseURL: baseURL, token: token, urlSession: urlSession, timeout: timeout)
    return try decodeEntry(body)
  }

  public static func forgetMemory(
    id: String, entry: UInt64, baseURL: URL, token: String?, urlSession: URLSession? = nil,
    timeout: TimeInterval = SeatClient.requestTimeout
  ) async throws -> [UInt64] {
    let body = try await ServerModelsClient.send(
      "DELETE", "agents/\(id)/memory/\(entry)", body: nil, baseURL: baseURL, token: token,
      urlSession: urlSession, timeout: timeout)
    guard let wire = try? JSONDecoder().decode(MemoryForgetWire.self, from: Data(body.utf8)) else {
      throw AdapterError.serverAnswerUnreadable
    }
    return wire.removed
  }

  public static func habits(
    id: String, baseURL: URL, token: String?, urlSession: URLSession? = nil,
    timeout: TimeInterval = SeatClient.requestTimeout
  ) async throws -> [Habit] {
    let body = try await ServerModelsClient.send(
      "GET", "agents/\(id)/habits", body: nil, baseURL: baseURL, token: token,
      urlSession: urlSession, timeout: timeout)
    guard let wire = try? JSONDecoder().decode(HabitsWire.self, from: Data(body.utf8)) else {
      throw AdapterError.serverAnswerUnreadable
    }
    return wire.habits.map { $0.model() }
  }

  public static func pauseHabit(
    id: String, habit: String, paused: Bool, baseURL: URL, token: String?,
    urlSession: URLSession? = nil, timeout: TimeInterval = SeatClient.requestTimeout
  ) async throws -> Habit {
    let body = try await ServerModelsClient.send(
      "POST", "agents/\(id)/habits/\(habit)/pause",
      body: "{\"paused\": \(paused)}", baseURL: baseURL,
      token: token, urlSession: urlSession, timeout: timeout)
    guard let wire = try? JSONDecoder().decode(HabitWire.self, from: Data(body.utf8)) else {
      throw AdapterError.serverAnswerUnreadable
    }
    return wire.model()
  }

  public static func runHabit(
    id: String, habit: String, baseURL: URL, token: String?, urlSession: URLSession? = nil,
    timeout: TimeInterval = SeatClient.requestTimeout
  ) async throws {
    _ = try await ServerModelsClient.send(
      "POST", "agents/\(id)/habits/\(habit)/run", body: nil, baseURL: baseURL, token: token,
      urlSession: urlSession, timeout: timeout)
  }

  public static func forgetHabit(
    id: String, habit: String, baseURL: URL, token: String?, urlSession: URLSession? = nil,
    timeout: TimeInterval = SeatClient.requestTimeout
  ) async throws {
    _ = try await ServerModelsClient.send(
      "DELETE", "agents/\(id)/habits/\(habit)", body: nil, baseURL: baseURL, token: token,
      urlSession: urlSession, timeout: timeout)
  }

  private static func decodeAgent(_ body: String) throws -> Agent {
    guard let wire = try? JSONDecoder().decode(AgentWire.self, from: Data(body.utf8)) else {
      throw AdapterError.serverAnswerUnreadable
    }
    return wire.model()
  }

  private static func decodeEntry(_ body: String) throws -> MemoryEntry {
    guard let row = try? JSONDecoder().decode(MemoryRow.self, from: Data(body.utf8)) else {
      throw AdapterError.serverAnswerUnreadable
    }
    return MemoryEntry(
      id: row.id, text: row.text, tags: row.tags ?? [], parentID: row.parentId,
      createdAt: row.createdAt ?? 0)
  }

  private struct AgentsWire: Decodable {
    let agents: [AgentWire]
  }

  private struct AgentWire: Decodable {
    let id: String
    let name: String
    let mascot: String?
    let soul: String?
    let workspaces: [String]?
    let route: String?
    let rung: String?
    let createdAt: Int64?
    let updatedAt: Int64?

    func model() -> Agent {
      Agent(
        id: id, name: name, mascot: mascot ?? "", soul: soul ?? "", workspaces: workspaces ?? [],
        route: route, rung: rung, createdAt: createdAt ?? 0, updatedAt: updatedAt ?? 0)
    }

    enum CodingKeys: String, CodingKey {
      case id, name, mascot, soul, workspaces, route, rung
      case createdAt = "created_at"
      case updatedAt = "updated_at"
    }
  }

  private struct ConversationWire: Decodable {
    let sessionId: String
    enum CodingKeys: String, CodingKey {
      case sessionId = "session_id"
    }
  }

  private struct MemoryListWire: Decodable {
    let entries: [MemoryRow]
  }

  private struct MemoryRow: Decodable {
    let id: UInt64
    let text: String
    let tags: [String]?
    let parentId: UInt64?
    let createdAt: Int64?
    enum CodingKeys: String, CodingKey {
      case id, text, tags
      case parentId = "parent_id"
      case createdAt = "created_at"
    }
  }

  private struct MemoryForgetWire: Decodable {
    let removed: [UInt64]
  }

  private struct HabitsWire: Decodable {
    let habits: [HabitWire]
  }

  private struct HabitWire: Decodable {
    let id: String
    let agent: String
    let prompt: String
    let cadence: CadenceWire
    let offsetMinutes: Int64?
    let paused: Bool?
    let createdAt: Int64?
    let lastRunAt: Int64?
    let lastOutcome: String?

    func model() -> Habit {
      Habit(
        id: id, agent: agent, prompt: prompt,
        cadence: HabitCadence(
          every: cadence.every, minute: cadence.minute, minuteOfDay: cadence.minuteOfDay,
          weekday: cadence.weekday), offsetMinutes: offsetMinutes ?? 0, paused: paused ?? false,
        createdAt: createdAt ?? 0, lastRunAt: lastRunAt, lastOutcome: lastOutcome)
    }

    enum CodingKeys: String, CodingKey {
      case id, agent, prompt, cadence, paused
      case offsetMinutes = "offset_minutes"
      case createdAt = "created_at"
      case lastRunAt = "last_run_at"
      case lastOutcome = "last_outcome"
    }
  }

  private struct CadenceWire: Decodable {
    let every: String
    let minute: UInt32?
    let minuteOfDay: UInt32?
    let weekday: UInt32?
    enum CodingKeys: String, CodingKey {
      case every, minute, weekday
      case minuteOfDay = "minute_of_day"
    }
  }
}
