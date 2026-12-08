import Foundation

public actor ModelCatalog {
  private let serverStore: ServerStore
  private let urlSession: URLSession
  private var inFlight: [ServerID: Task<[ModelInfo], Error>] = [:]

  public init(serverStore: ServerStore, urlSession: URLSession = .shared) {
    self.serverStore = serverStore
    self.urlSession = urlSession
  }

  public func models(for server: ServerConfig, refresh: Bool = false) async throws -> [ModelInfo] {
    if !refresh, !server.cachedModels.isEmpty {
      return server.cachedModels
    }
    if let existing = inFlight[server.id] {
      return try await existing.value
    }
    let store = serverStore
    let session = urlSession
    let task = Task<[ModelInfo], Error> {
      let adapter = try store.adapter(for: server, urlSession: session)
      let models = try await adapter.models()
      var updated = server
      updated.cachedModels = models
      try store.save(updated)
      return models
    }
    inFlight[server.id] = task
    defer { inFlight[server.id] = nil }
    return try await task.value
  }
}
