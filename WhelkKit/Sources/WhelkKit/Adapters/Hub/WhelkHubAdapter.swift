import Foundation
import WhelkCore

/// The approval ladder is one enum, in whelk-core. These conformances let the
/// Apple arming UI list the rungs, tag a picker, and read a rung's wire name,
/// which the core enum does not carry on its own.
extension ApprovalRung: CaseIterable, Identifiable {
  public static var allCases: [ApprovalRung] { approvalRungLadder() }
  public static let standard: ApprovalRung = .leavesWorkspace
  public var id: String { approvalRungWire(rung: self) }
}

public struct WhelkHubAdapter: AgentSession {
  public var baseURL: URL
  public var sessionID: String
  public var token: String?
  public var member: String?
  var urlSession: WhelkURLSession

  public init(
    baseURL: URL, sessionID: String, token: String? = nil, member: String? = nil,
    urlSession: URLSession? = nil
  ) {
    self.baseURL = baseURL
    self.sessionID = sessionID
    self.token = token
    self.member = member
    self.urlSession = WhelkURLSession(urlSession ?? OpenAICompatAdapter.sharedStreamingSession)
  }

  public typealias Handshake = HubHandshake
  public typealias Checkpoint = HubCheckpoint
  public typealias ConnectorInfo = HubConnector
  public typealias ConnectorEgressWire = HubEgress
  public typealias NamedMcpServer = HubMcpServer
  public typealias KnownWorkspace = HubWorkspace
  public typealias MentionCandidates = HubMentions
  public typealias BroughtConnector = HubBroughtServer
  public typealias BroughtConnectors = HubBrought
  public typealias HubLoopStatus = WhelkCore.HubLoopStatus

  public struct SessionInfo: Sendable {
    public var sessionID: String
    public init(sessionID: String) { self.sessionID = sessionID }
  }

  public static let connectTimeout: TimeInterval = TimeInterval(hubConnectSeconds())
  public static var expectedProtocol: Int { Int(hubExpectedProtocol()) }
  public static let replayFromStart = -1
  static let messagePostTimeout: TimeInterval = 3600

  static func request(_ call: HubCall, baseURL: URL, bearer: String?) -> URLRequest {
    var request = call.urlRequest(baseURL: baseURL, bearer: bearer)
    let zone = TimeZone.current
    request.setValue(zone.identifier, forHTTPHeaderField: "x-whelk-timezone")
    request.setValue(
      String(zone.secondsFromGMT() / 60), forHTTPHeaderField: "x-whelk-tz-offset-min")
    if let units = WireUnits.headerValue() {
      request.setValue(units, forHTTPHeaderField: "x-whelk-units")
    }
    return request
  }

  static func retryBearer(status: Int, token: String?, member: String?) -> String? {
    hubRetryBearer(status: UInt16(clamping: max(status, 0)), token: token, member: member)
  }

  static func isRefusal(_ status: Int) -> Bool {
    hubIsRefusal(status: UInt16(clamping: max(status, 0)))
  }

  static func refusalError(status: Int, message: String?) -> AdapterError {
    AdapterError(hubRefusal(status: UInt16(clamping: max(status, 0)), body: message ?? ""))
  }

  static func requireCompatible(_ handshake: Handshake, address: String) throws {
    if let refused = hubIncompatibility(handshake: handshake, address: address) {
      throw AdapterError(refused)
    }
  }

  static func nameSkewIfRefused(
    status: Int, baseURL: URL, probe: String?, urlSession: WhelkURLSession, timeout: TimeInterval
  ) async throws {
    guard isRefusal(status) else { return }
    guard
      let handshake = try? await handshake(
        baseURL: baseURL, token: probe, urlSession: urlSession.session, timeout: timeout)
    else { return }
    try requireCompatible(handshake, address: baseURL.hostPortDescription)
  }

  private static func status(of response: URLResponse) -> Int {
    (response as? HTTPURLResponse)?.statusCode ?? -1
  }

  static func attemptWithCredential(
    _ call: HubCall, baseURL: URL, token: String?, member: String?,
    urlSession: WhelkURLSession, delegate: (any URLSessionTaskDelegate)? = nil
  ) async throws -> (Data, Int) {
    var (data, response) = try await urlSession.data(
      for: request(call, baseURL: baseURL, bearer: token), delegate: delegate)
    if let retry = retryBearer(status: status(of: response), token: token, member: member) {
      (data, response) = try await urlSession.data(
        for: request(call, baseURL: baseURL, bearer: retry), delegate: delegate)
    }
    return (data, status(of: response))
  }

  static func send(
    _ call: HubCall, baseURL: URL, token: String?, member: String?,
    urlSession: WhelkURLSession, probeSkew: Bool = true,
    delegate: (any URLSessionTaskDelegate)? = nil
  ) async throws -> Data {
    let (data, status) = try await attemptWithCredential(
      call, baseURL: baseURL, token: token, member: member, urlSession: urlSession,
      delegate: delegate)
    if probeSkew {
      try await nameSkewIfRefused(
        status: status, baseURL: baseURL, probe: member ?? token, urlSession: urlSession,
        timeout: connectTimeout)
    }
    guard (200..<300).contains(status) else {
      throw refusalError(status: status, message: String(data: data, encoding: .utf8))
    }
    return data
  }

  private static func unreachable(_ baseURL: URL, _ timeout: TimeInterval, _ error: URLError)
    -> AdapterError
  {
    .agentUnreachable(
      address: baseURL.hostPortDescription, seconds: Int(timeout),
      reason: AdapterError.unreachableReason(error))
  }

  private static func collectBody(_ bytes: URLSession.AsyncBytes, limit: Int = 4096) async
    -> String?
  {
    var data = Data()
    do {
      for try await byte in bytes {
        data.append(byte)
        if data.count >= limit { break }
      }
    } catch {}
    return data.isEmpty ? nil : String(decoding: data, as: UTF8.self)
  }

  static func openStream(
    _ call: HubCall, baseURL: URL, token: String?, member: String?, urlSession: WhelkURLSession
  ) async throws -> URLSession.AsyncBytes {
    var (bytes, response) = try await urlSession.bytes(
      for: request(call, baseURL: baseURL, bearer: token))
    if let retry = retryBearer(status: status(of: response), token: token, member: member) {
      _ = await collectBody(bytes)
      (bytes, response) = try await urlSession.bytes(
        for: request(call, baseURL: baseURL, bearer: retry))
    }
    let status = status(of: response)
    guard (200..<300).contains(status) else {
      let message = await collectBody(bytes)
      try await nameSkewIfRefused(
        status: status, baseURL: baseURL, probe: member ?? token, urlSession: urlSession,
        timeout: connectTimeout)
      throw refusalError(status: status, message: message)
    }
    return bytes
  }

  public static func handshake(
    baseURL: URL,
    token: String? = nil,
    urlSession: URLSession? = nil,
    timeout: TimeInterval = connectTimeout
  ) async throws -> Handshake {
    var request = request(hubHandshakeCall(), baseURL: baseURL, bearer: token)
    request.timeoutInterval = timeout
    let session = WhelkURLSession(urlSession ?? OpenAICompatAdapter.sharedStreamingSession)
    let waitDelegate = ConnectivityWaitDelegate(bound: .seconds(Int64(timeout)))
    let data: Data
    let response: URLResponse
    do {
      (data, response) = try await session.data(for: request, delegate: waitDelegate)
    } catch let urlError as URLError where AdapterError.isUnreachable(urlError, waitDelegate) {
      throw unreachable(baseURL, timeout, urlError)
    }
    waitDelegate.cancelCountdown()
    let status = status(of: response)
    if status != 404, !(200..<300).contains(status) {
      throw AdapterError.http(status: status, serverMessage: String(data: data, encoding: .utf8))
    }
    return hubHandshake(
      status: UInt16(clamping: max(status, 0)), body: String(decoding: data, as: UTF8.self))
  }

  public static func modelGap(
    baseURL: URL,
    token: String? = nil,
    urlSession: URLSession? = nil,
    timeout: TimeInterval = connectTimeout
  ) async -> String? {
    var request = request(hubHandshakeCall(), baseURL: baseURL, bearer: token)
    request.timeoutInterval = timeout
    let session = WhelkURLSession(urlSession ?? OpenAICompatAdapter.sharedStreamingSession)
    guard let (data, response) = try? await session.data(for: request),
      (200..<300).contains(status(of: response))
    else { return nil }
    return modelGapFromApp(appJson: String(decoding: data, as: UTF8.self))?.notice
  }

  @discardableResult
  public static func verify(
    baseURL: URL,
    token: String? = nil,
    urlSession: URLSession? = nil,
    timeout: TimeInterval = connectTimeout
  ) async throws -> Handshake {
    let handshake = try await self.handshake(
      baseURL: baseURL, token: token, urlSession: urlSession, timeout: timeout)
    try requireCompatible(handshake, address: baseURL.hostPortDescription)
    return handshake
  }

  public static func createSession(
    baseURL: URL,
    workspace: String,
    modelEndpoint: String,
    model: String,
    systemPrompt: String? = nil,
    mcpServers: [String] = [],
    skills: [String] = [],
    policy: ApprovalRung? = nil,
    git: HubGitSource? = nil,
    token: String? = nil,
    member: String? = nil,
    path: String = "session",
    urlSession: URLSession? = nil,
    timeout: TimeInterval = connectTimeout
  ) async throws -> SessionInfo {
    do {
      try requireCompatible(
        await handshake(
          baseURL: baseURL, token: member ?? token, urlSession: urlSession, timeout: timeout),
        address: baseURL.hostPortDescription)
    } catch let error as AdapterError {
      guard case .http(let status, _) = error,
        hubMintFallsThrough(status: UInt16(clamping: max(status, 0)))
      else { throw error }
    }
    var call = hubMintCall(
      ask: HubSessionAsk(
        workspace: workspace, model: model, modelEndpoint: modelEndpoint,
        systemPrompt: systemPrompt, policy: policy.map { approvalRungWire(rung: $0) },
        mcpServers: mcpServers,
        skills: skills, git: git),
      path: path)
    call.timeoutSeconds = UInt32(timeout)
    let session = WhelkURLSession(urlSession ?? OpenAICompatAdapter.sharedStreamingSession)
    let waitDelegate = ConnectivityWaitDelegate(bound: .seconds(Int64(timeout)))
    let data: Data
    let status: Int
    do {
      (data, status) = try await attemptWithCredential(
        call, baseURL: baseURL, token: token, member: member, urlSession: session,
        delegate: waitDelegate)
    } catch let urlError as URLError where AdapterError.isUnreachable(urlError, waitDelegate) {
      throw unreachable(baseURL, timeout, urlError)
    }
    waitDelegate.cancelCountdown()
    guard (200..<300).contains(status) else {
      throw refusalError(status: status, message: String(data: data, encoding: .utf8))
    }
    guard let sessionID = hubSessionId(body: String(decoding: data, as: UTF8.self)) else {
      throw AdapterError.agentAnsweredWithoutSession
    }
    return SessionInfo(sessionID: sessionID)
  }

  func send(_ call: HubCall, probeSkew: Bool = true) async throws -> Data {
    try await Self.send(
      call, baseURL: baseURL, token: token, member: member, urlSession: urlSession,
      probeSkew: probeSkew)
  }

  func text(_ call: HubCall) async throws -> String {
    String(decoding: try await send(call), as: UTF8.self)
  }

  static func read<T>(_ value: T?) throws -> T {
    guard let value else { throw AdapterError.serverAnswerUnreadable }
    return value
  }

  public func respond(to request: PermissionRequestID, selecting option: PermissionOptionID)
    async throws
  {
    let waitDelegate = ConnectivityWaitDelegate(bound: .seconds(Int64(Self.connectTimeout)))
    do {
      _ = try await Self.send(
        hubPermissionCall(
          sessionId: sessionID, requestId: request.rawValue, optionId: option.rawValue),
        baseURL: baseURL, token: token, member: member, urlSession: urlSession,
        delegate: waitDelegate)
    } catch let urlError as URLError where AdapterError.isUnreachable(urlError, waitDelegate) {
      throw Self.unreachable(baseURL, Self.connectTimeout, urlError)
    }
    waitDelegate.cancelCountdown()
  }

  public struct Received: Sendable {
    public var event: SessionEvent
    public var raw: String
    public var seq: Int?

    public init(event: SessionEvent, raw: String, seq: Int?) {
      self.event = event
      self.raw = raw
      self.seq = seq
    }
  }

  public static func received(fromFrame data: String, seq: Int?) -> Received {
    if let event = try? JSONDecoder().decode(SessionEvent.self, from: Data(data.utf8)) {
      return Received(event: event, raw: data, seq: seq)
    }
    let fallback = SessionEvent.error(
      .undecodable(underlying: "hub frame failed to decode: \(data)"))
    let fallbackRaw =
      (try? JSONEncoder().encode(fallback)).flatMap { String(data: $0, encoding: .utf8) } ?? data
    return Received(event: fallback, raw: fallbackRaw, seq: seq)
  }

  public func events(
    sessionID: String,
    since: Int = replayFromStart
  ) -> AsyncThrowingStream<Received, Error> {
    tail(hubEventsCall(sessionId: sessionID, since: Int64(since)), member: member)
  }

  public func share(sessionID: String) async throws -> String {
    try Self.read(parseHubShare(body: try await text(hubShareCall(sessionId: sessionID))))
  }

  @discardableResult
  public func unshare(sessionID: String) async throws -> Bool {
    let body = try await text(hubUnshareCall(sessionId: sessionID))
    return (try? JSONDecoder().decode(Unshared.self, from: Data(body.utf8)))?.revoked ?? false
  }

  private struct Unshared: Decodable {
    var revoked: Bool
  }

  public func watchSummary(share: String) async throws -> HubSessionSummary {
    let data = try await Self.send(
      hubWatchCall(share: share), baseURL: baseURL, token: token, member: nil,
      urlSession: urlSession, probeSkew: false)
    return try Self.read(parseHubWatch(body: String(decoding: data, as: UTF8.self)))
  }

  public func watchEvents(
    share: String,
    since: Int = replayFromStart
  ) -> AsyncThrowingStream<Received, Error> {
    tail(hubWatchEventsCall(share: share, since: Int64(since)), member: nil)
  }

  public static func resolveWatch(
    share: String, candidates: [(baseURL: URL, bearer: String?)], urlSession: URLSession? = nil
  ) async -> (adapter: WhelkHubAdapter, summary: HubSessionSummary)? {
    for candidate in candidates {
      var adapter = WhelkHubAdapter(
        baseURL: candidate.baseURL, sessionID: "", token: candidate.bearer,
        urlSession: urlSession)
      guard let summary = try? await adapter.watchSummary(share: share) else { continue }
      adapter.sessionID = summary.sessionId
      return (adapter, summary)
    }
    return nil
  }

  public static func shareRevoked(_ error: any Error) -> Bool {
    guard case .http(let status, _) = error as? AdapterError else { return false }
    return status == 404
  }

  private func tail(_ call: HubCall, member: String?) -> AsyncThrowingStream<Received, Error> {
    AsyncThrowingStream { continuation in
      let task = Task {
        do {
          let bytes = try await Self.openStream(
            call, baseURL: baseURL, token: token, member: member, urlSession: urlSession)
          let frames = SseFrameDecoder()
          for try await chunk in bytes.chunks() {
            try Task.checkCancellation()
            for frame in frames.push(bytes: Data(chunk)) where !frame.data.isEmpty {
              continuation.yield(
                Self.received(fromFrame: frame.data, seq: frame.id.flatMap(Int.init)))
            }
            if frames.overflowed() { throw AdapterError.frameTooLarge }
          }
          continuation.finish()
        } catch {
          continuation.finish(throwing: error)
        }
      }
      continuation.onTermination = { _ in task.cancel() }
    }
  }

  @discardableResult
  public func sendMessage(_ text: String, images: [String] = [], messageID: String? = nil)
    async throws -> Bool
  {
    try await postMessage(text: text, queueID: nil, messageID: messageID, images: images)
  }

  @discardableResult
  public func sendFollowUp(_ text: String, queueID: QueueID, images: [String] = []) async throws
    -> Bool
  {
    try await postMessage(
      text: text, queueID: queueID.rawValue, messageID: queueID.rawValue, images: images)
  }

  private func postMessage(text: String, queueID: String?, messageID: String?, images: [String])
    async throws -> Bool
  {
    let answer = try await send(
      hubMessageCall(
        sessionId: sessionID, text: text, queueId: queueID, messageId: messageID, images: images,
        timeoutSeconds: 0))
    return hubImagesWithheld(body: String(decoding: answer, as: UTF8.self))
  }

  public func setModel(_ model: String) async throws {
    _ = try await send(hubModelCall(sessionId: sessionID, model: model))
  }

  /// The seats a council could fan to on this session (WHK-608): the server's
  /// configured upstreams, their exposure and models.
  public func councilSeats() async throws -> [CouncilSeatOption] {
    let data = try await send(hubCouncilSeatsCall(sessionId: sessionID))
    return parseCouncilSeats(body: String(decoding: data, as: UTF8.self))
  }

  /// Start a council on this session (WHK-608): fan the prompt to the picked
  /// seats, review, and synthesize. The server emits the stages into the tail.
  public func startCouncil(
    text: String, seats: [HubCouncilSeat], review: Bool, chairman: String?
  ) async throws {
    _ = try await send(
      hubCouncilCall(
        sessionId: sessionID, text: text, seats: seats, review: review, chairman: chairman))
  }

  public static func sendFailure(underlying: any Error) -> SessionError {
    if let adapter = underlying as? AdapterError, adapter.errorCode != .network {
      return adapter.sessionError(messageID: nil)
    }
    return SessionError(
      code: .network,
      message: SessionError.sentence(for: .agentSendFailed),
      underlying: "\(underlying)",
      messageKey: .agentSendFailed
    )
  }

  public func abort() async throws {
    _ = try await send(hubAbortCall(sessionId: sessionID))
  }

  public func fetchDiff() async throws -> String {
    try Self.read(hubDiff(body: try await text(hubDiffCall(sessionId: sessionID))))
  }

  public func changes() async throws -> String {
    try await text(hubChangesCall(sessionId: sessionID))
  }

  public func changeDiff(path: String) async throws -> String {
    try Self.read(
      hubPatch(body: try await text(hubChangeDiffCall(sessionId: sessionID, path: path))))
  }

  public func changeRefs() async throws -> String {
    try await text(hubRefsCall(sessionId: sessionID))
  }

  public func writeChanges(_ action: String, body: [String: String]) async throws -> String {
    try await text(hubWriteChangesCall(sessionId: sessionID, action: action, fields: body))
  }

  public func checkpoints() async throws -> [Checkpoint] {
    try Self.read(hubCheckpoints(body: try await text(hubCheckpointsCall(sessionId: sessionID))))
  }

  public func rewind(to index: Int) async throws {
    _ = try await send(hubRewindCall(sessionId: sessionID, index: Int64(index)))
  }

  public func connectorAuthURL(_ connectorID: String) async throws -> URL {
    let body = try await text(hubConnectorAuthCall(connectorId: connectorID))
    guard let raw = hubAuthUrl(body: body, baseUrl: baseURL.absoluteString),
      let url = URL(string: raw)
    else { throw AdapterError.serverAnswerUnreadable }
    return url
  }

  public func connectors() async throws -> [ConnectorInfo] {
    try Self.read(
      hubConnectors(body: try await text(hubSessionConnectorsCall(sessionId: sessionID))))
  }

  public static func pickedMcpServers(_ servers: [NamedMcpServer], picked: Set<String>)
    -> [String]
  {
    hubPickedMcpServers(servers: servers, picked: Array(picked))
  }

  public static func namedMcpServers(from data: Data) throws -> [NamedMcpServer] {
    try read(hubMcpServers(body: String(decoding: data, as: UTF8.self)))
  }

  private static func shared(
    _ call: HubCall, baseURL: URL, token: String?, member: String?, urlSession: URLSession?
  ) async throws -> String {
    let session = WhelkURLSession(urlSession ?? OpenAICompatAdapter.sharedStreamingSession)
    let data = try await send(
      call, baseURL: baseURL, token: token, member: member, urlSession: session)
    return String(decoding: data, as: UTF8.self)
  }

  public static func mcpServers(
    baseURL: URL, token: String?, member: String? = nil, urlSession: URLSession? = nil
  ) async throws -> [NamedMcpServer] {
    try read(
      hubMcpServers(
        body: try await shared(
          hubMcpServersCall(), baseURL: baseURL, token: token, member: member,
          urlSession: urlSession)))
  }

  public static func workspaces(
    baseURL: URL, token: String?, member: String? = nil, urlSession: URLSession? = nil
  ) async throws -> [KnownWorkspace] {
    try read(
      hubWorkspaces(
        body: try await shared(
          hubWorkspacesCall(), baseURL: baseURL, token: token, member: member,
          urlSession: urlSession)))
  }

  public static func setConnectorAccess(
    baseURL: URL, token: String?, member: String? = nil, urlSession: URLSession? = nil,
    connector: String, access: String
  ) async throws {
    _ = try await shared(
      hubConnectorAccessCall(connectorId: connector, access: access), baseURL: baseURL,
      token: token, member: member, urlSession: urlSession)
  }

  public static func catalog(
    baseURL: URL, token: String?, member: String? = nil, urlSession: URLSession? = nil
  ) async throws -> [ConnectorInfo] {
    try read(
      hubConnectors(
        body: try await shared(
          hubCatalogCall(), baseURL: baseURL, token: token, member: member,
          urlSession: urlSession)))
  }

  public func mentionCandidates(prefix: String) async throws -> MentionCandidates {
    hubMentions(
      body: String(
        decoding: try await send(
          hubMentionsCall(sessionId: sessionID, prefix: prefix), probeSkew: false),
        as: UTF8.self))
  }

  public func broughtConnectors() async throws -> BroughtConnectors {
    try Self.read(hubBrought(body: try await text(hubBroughtCall())))
  }

  public func startLoop(
    prompt: String, maxIterations: UInt32, doneMarker: String?, maxSpendMicros: UInt64
  ) async throws {
    _ = try await send(
      hubStartLoopCall(
        sessionId: sessionID, prompt: prompt, maxIterations: maxIterations,
        doneMarker: doneMarker, maxSpendMicros: maxSpendMicros))
  }

  public func verdict(messageID: MessageID, kind: VerdictKind, correction: String?) async throws {
    _ = try await send(
      hubVerdictCall(
        sessionId: sessionID, messageId: messageID.rawValue, verdict: kind.rawValue,
        correction: correction))
  }

  public func stopLoop() async throws -> Bool {
    hubLoopStopped(body: try await text(hubStopLoopCall(sessionId: sessionID)))
  }

  public func loopStatus() async throws -> HubLoopStatus {
    try Self.read(hubLoopStatus(body: try await text(hubLoopStatusCall(sessionId: sessionID))))
  }

  public func setConnector(_ id: String, enabled: Bool) async throws {
    _ = try await send(
      hubSetConnectorCall(sessionId: sessionID, connectorId: id, enabled: enabled))
  }

  public func stream(_ request: ChatRequest) -> AsyncStream<SessionEvent> {
    AsyncStream { continuation in
      let task = Task {
        await run(request, into: continuation)
        continuation.finish()
      }
      continuation.onTermination = { _ in task.cancel() }
    }
  }

  private func run(
    _ request: ChatRequest, into continuation: AsyncStream<SessionEvent>.Continuation
  ) async {
    var sawDone = false
    var sawError = false
    var lastMessageID = request.assistantMessageID
    var lastSeq: Int?

    func yield(_ event: SessionEvent) {
      continuation.yield(event)
      switch event {
      case .done: sawDone = true
      case .error: sawError = true
      case .messageStart(let start) where start.role == .assistant: lastMessageID = start.messageID
      default: break
      }
    }

    var postTask: Task<Void, Never>?
    var postFailure: FailureBox?
    defer { postTask?.cancel() }

    var reconnects = 0
    let maxReconnects = 3

    reconnectLoop: while !sawDone {
      do {
        let bytes = try await Self.openStream(
          hubEventsCall(sessionId: sessionID, since: lastSeq.map(Int64.init)), baseURL: baseURL,
          token: token, member: member, urlSession: urlSession)

        if postTask == nil {
          let post = postMessage(text: request.messages.last?.content ?? "")
          postTask = post.task
          postFailure = post.failures
        }

        let frames = SseFrameDecoder()
        let decoder = JSONDecoder()
        for try await chunk in bytes.chunks() {
          for frame in frames.push(bytes: Data(chunk)) where !frame.data.isEmpty {
            if let idText = frame.id, let seq = Int(idText) { lastSeq = seq }
            guard let event = try? decoder.decode(SessionEvent.self, from: Data(frame.data.utf8))
            else { continue }
            yield(event)
          }
          if frames.overflowed() { throw AdapterError.frameTooLarge }
          if sawDone { break reconnectLoop }
          if let failure = postFailure?.value { throw PostFailed(underlying: failure) }
          try Task.checkCancellation()
        }
        if sawDone { break }
        if let failure = postFailure?.value { throw PostFailed(underlying: failure) }
        if reconnects < maxReconnects {
          reconnects += 1
          try? await Task.sleep(for: .milliseconds(300))
          continue reconnectLoop
        }
        terminate(.error, messageID: lastMessageID, synthesizeError: !sawError, yield: yield)
        break
      } catch is CancellationError {
        fireAbort()
        terminate(.cancelled, messageID: lastMessageID, synthesizeError: false, yield: yield)
        break
      } catch let urlError as URLError where urlError.code == .cancelled {
        fireAbort()
        terminate(.cancelled, messageID: lastMessageID, synthesizeError: false, yield: yield)
        break
      } catch let postFailed as PostFailed {
        if let adapterError = postFailed.underlying as? AdapterError {
          terminate(
            .error, messageID: lastMessageID, synthesizeError: !sawError, error: adapterError,
            yield: yield)
        } else if let urlError = postFailed.underlying as? URLError {
          terminate(
            .error, messageID: lastMessageID, synthesizeError: !sawError,
            error: AdapterError.network(urlError.code, description: urlError.localizedDescription),
            yield: yield)
        } else {
          terminate(
            .error, messageID: lastMessageID, synthesizeError: !sawError,
            unknown: postFailed.underlying, yield: yield)
        }
        break
      } catch let urlError as URLError {
        if reconnects < maxReconnects, !sawDone {
          reconnects += 1
          try? await Task.sleep(for: .milliseconds(300))
          continue reconnectLoop
        }
        terminate(
          .error, messageID: lastMessageID, synthesizeError: !sawError,
          error: AdapterError.network(urlError.code, description: urlError.localizedDescription),
          yield: yield)
        break
      } catch let adapterError as AdapterError {
        terminate(
          .error, messageID: lastMessageID, synthesizeError: !sawError, error: adapterError,
          yield: yield)
        break
      } catch {
        terminate(
          .error, messageID: lastMessageID, synthesizeError: !sawError, unknown: error, yield: yield
        )
        break
      }
    }
  }

  private struct PostFailed: Error { let underlying: any Error }

  private func terminate(
    _ reason: StopReason,
    messageID: MessageID,
    synthesizeError: Bool,
    error: AdapterError? = nil,
    unknown: (any Error)? = nil,
    yield: (SessionEvent) -> Void
  ) {
    if synthesizeError {
      let sessionError: SessionError
      if let error {
        sessionError = error.sessionError(messageID: messageID)
      } else if let unknown {
        sessionError = SessionError(
          code: .unknown,
          message: SessionError.sentence(for: .agentFailedUnclassified),
          underlying: String(describing: unknown),
          messageID: messageID,
          messageKey: .agentFailedUnclassified
        )
      } else {
        sessionError = AdapterError.network(
          .networkConnectionLost, description: "hub event stream ended before done"
        ).sessionError(messageID: messageID)
      }
      yield(.error(sessionError))
    }
    yield(.messageEnd(MessageEnd(messageID: messageID, stopReason: reason)))
    yield(.done(Done()))
  }

  public final class FailureBox: @unchecked Sendable {
    private let lock = NSLock()
    private var stored: (any Error)?
    func store(_ error: any Error) { lock.withLock { if stored == nil { stored = error } } }
    public var value: (any Error)? { lock.withLock { stored } }
  }

  private func postMessage(text: String) -> (failures: FailureBox, task: Task<Void, Never>?) {
    let failures = FailureBox()
    let call = hubMessageCall(
      sessionId: sessionID, text: text, queueId: nil, messageId: nil, images: [],
      timeoutSeconds: UInt32(Self.messagePostTimeout))
    let task = Task {
      do {
        _ = try await send(call)
      } catch {
        failures.store(error)
      }
    }
    return (failures, task)
  }

  private func fireAbort() {
    Task { [self] in
      _ = try? await send(hubAbortCall(sessionId: sessionID))
    }
  }
}

extension WhelkHubAdapter {
  public struct PluginEgressWire: Codable, Equatable, Hashable, Sendable {
    public var policy: String?
    public var hosts: [String]?

    public init(policy: String?, hosts: [String]?) {
      self.policy = policy
      self.hosts = hosts
    }
  }

  public struct PluginCatalogEntry: Codable, Equatable, Hashable, Sendable, Identifiable {
    public var id: String
    public var name: String
    public var summary: String
    public var description: String?
    public var category: String?
    public var publisher: String?
    public var homepage: String?
    public var icon: String?
    public var boundary: String?
    public var isPrivate: Bool
    public var tier: String
    public var license: String?
    public var paid: Bool
    public var egress: PluginEgressWire?
    public var reaches: [String]?
    public var installed: Bool
    public var enabled: Bool
    public var approved: Bool

    enum CodingKeys: String, CodingKey {
      case id, name, summary, description, category, publisher, homepage, icon, boundary
      case isPrivate = "private"
      case tier, license, paid, egress, reaches, installed, enabled, approved
    }

    public init(
      id: String, name: String, summary: String, description: String? = nil,
      category: String? = nil, publisher: String? = nil, homepage: String? = nil,
      icon: String? = nil, boundary: String? = nil, isPrivate: Bool = false, tier: String,
      license: String? = nil, paid: Bool = false, egress: PluginEgressWire? = nil,
      reaches: [String]? = nil, installed: Bool = false, enabled: Bool = false,
      approved: Bool = false
    ) {
      self.id = id
      self.name = name
      self.summary = summary
      self.description = description
      self.category = category
      self.publisher = publisher
      self.homepage = homepage
      self.icon = icon
      self.boundary = boundary
      self.isPrivate = isPrivate
      self.tier = tier
      self.license = license
      self.paid = paid
      self.egress = egress
      self.reaches = reaches
      self.installed = installed
      self.enabled = enabled
      self.approved = approved
    }
  }

  private struct PluginCatalogBody: Codable {
    var plugins: [PluginCatalogEntry]
  }

  static func decodePluginCatalog(body: String) -> [PluginCatalogEntry]? {
    guard let data = body.data(using: .utf8),
      let decoded = try? JSONDecoder().decode(PluginCatalogBody.self, from: data)
    else { return nil }
    return decoded.plugins
  }

  public func pluginCatalog() async throws -> [PluginCatalogEntry] {
    try Self.read(Self.decodePluginCatalog(body: try await text(Self.pluginCatalogCall())))
  }

  public func installPlugin(_ id: String) async throws -> [PluginCatalogEntry] {
    try Self.read(Self.decodePluginCatalog(body: try await text(Self.pluginInstallCall(id: id))))
  }

  public func uninstallPlugin(_ id: String) async throws -> [PluginCatalogEntry] {
    try Self.read(Self.decodePluginCatalog(body: try await text(Self.pluginUninstallCall(id: id))))
  }

  static func pluginCatalogCall() -> HubCall {
    HubCall(
      method: "GET", path: "plugins/catalog", query: [], body: nil, timeoutSeconds: 15,
      eventStream: false)
  }

  static func pluginInstallCall(id: String) -> HubCall {
    HubCall(
      method: "POST", path: "plugins/install", query: [], body: pluginIdBody(id),
      timeoutSeconds: 60, eventStream: false)
  }

  static func pluginUninstallCall(id: String) -> HubCall {
    HubCall(
      method: "POST", path: "plugins/uninstall", query: [], body: pluginIdBody(id),
      timeoutSeconds: 60, eventStream: false)
  }

  private static func pluginIdBody(_ id: String) -> String? {
    guard let data = try? JSONSerialization.data(withJSONObject: ["id": id]),
      let json = String(data: data, encoding: .utf8)
    else { return nil }
    return json
  }
}

extension HubCall {
  func urlRequest(baseURL: URL, bearer: String?) -> URLRequest {
    let wire = hubWireRequest(baseUrl: baseURL.absoluteString, call: self, bearer: bearer)
    var request = URLRequest(url: URL(string: wire.url) ?? baseURL)
    request.httpMethod = wire.method
    for header in wire.headers {
      request.setValue(header.value, forHTTPHeaderField: header.name)
    }
    request.httpBody = wire.body.map { Data($0.utf8) }
    if timeoutSeconds > 0 {
      request.timeoutInterval = TimeInterval(timeoutSeconds)
    }
    return request
  }
}

extension HubCheckpoint: Identifiable {
  public var id: String { reference }
}

extension HubConnector: Identifiable {}

extension HubMcpServer: Identifiable {
  public var id: String { name }
}

extension HubWorkspace: Identifiable {
  public var id: String { path }
}

extension HubSessionSummary: Identifiable {
  public var id: String { sessionId }
}

extension HubDigestSession: Identifiable {
  public var id: String { sessionId }
  public var hadTrouble: Bool { errors > 0 || toolsFailed > 0 }
}

extension HubDigest {
  public typealias Session = HubDigestSession
  public var isEmpty: Bool { sessions.isEmpty }
}

extension HubVitals {
  public var memoryUsedFraction: Double? {
    guard let total = memoryTotal, total > 0, let free = memoryFree else { return nil }
    return Double(total - free) / Double(total)
  }

  public var loadPerCore: Double? {
    guard let one = load?.first, let cores, cores > 0 else { return nil }
    return one / Double(cores)
  }
}

extension WhelkHubAdapter {
  private func optional<T>(_ call: HubCall, _ decode: (String) -> T?) async throws -> T? {
    let (data, response) = try await urlSession.data(
      for: Self.request(call, baseURL: baseURL, bearer: token))
    guard let http = response as? HTTPURLResponse else { return nil }
    guard http.statusCode != 404, http.statusCode != 401 else { return nil }
    guard (200..<300).contains(http.statusCode) else {
      throw AdapterError.http(
        status: http.statusCode, serverMessage: String(data: data, encoding: .utf8))
    }
    return try Self.read(decode(String(decoding: data, as: UTF8.self)))
  }

  public func vitals() async throws -> HubVitals? {
    try await optional(hubVitalsCall()) { hubVitals(body: $0) }
  }

  public func digest() async throws -> HubDigest? {
    try await optional(hubDigestCall()) { hubDigest(body: $0) }
  }

  public static func listSessions(
    baseURL: URL, token: String?, member: String? = nil, urlSession: URLSession? = nil
  ) async throws -> [HubSessionSummary] {
    try read(
      hubSessions(
        body: try await shared(
          hubSessionsCall(), baseURL: baseURL, token: token, member: member,
          urlSession: urlSession)))
  }

  public static func listSessionGroups(
    baseURL: URL, token: String?, member: String? = nil, urlSession: URLSession? = nil
  ) async throws -> [HubSessionGroup] {
    try read(
      hubSessionGroups(
        body: try await shared(
          hubSessionsCall(), baseURL: baseURL, token: token, member: member,
          urlSession: urlSession)))
  }

  public static func whileAway(
    since: Int64?, baseURL: URL, token: String?, member: String? = nil,
    urlSession: URLSession? = nil
  ) async throws -> HubAway {
    try read(
      hubAway(
        body: try await shared(
          hubAwayCall(since: since), baseURL: baseURL, token: token, member: member,
          urlSession: urlSession)))
  }

  static func tool(
    _ call: HubCall, baseURL: URL, token: String?, urlSession: URLSession?
  ) async throws -> String {
    try await shared(call, baseURL: baseURL, token: token, member: nil, urlSession: urlSession)
  }

  public static func toolReview(
    baseURL: URL, token: String?, urlSession: URLSession? = nil
  ) async throws -> ToolReview {
    try read(
      hubToolReview(
        body: try await tool(
          hubToolReviewCall(), baseURL: baseURL, token: token, urlSession: urlSession)))
  }

  public static func setTool(
    _ name: String, enabled: Bool, baseURL: URL, token: String?, urlSession: URLSession? = nil
  ) async throws -> ReviewedTool {
    try read(
      hubReviewedTool(
        body: try await tool(
          hubSetToolCall(name: name, enabled: enabled), baseURL: baseURL, token: token,
          urlSession: urlSession)))
  }

  public static func describeTool(
    _ name: String, text: String, baseURL: URL, token: String?, urlSession: URLSession? = nil
  ) async throws -> ReviewedTool {
    try read(
      hubReviewedTool(
        body: try await tool(
          hubDescribeToolCall(name: name, text: text), baseURL: baseURL, token: token,
          urlSession: urlSession)))
  }

  public static func rollbackTool(
    _ name: String, to version: Int, baseURL: URL, token: String?, urlSession: URLSession? = nil
  ) async throws -> ReviewedTool {
    try read(
      hubReviewedTool(
        body: try await tool(
          hubRollbackToolCall(name: name, version: Int64(version)), baseURL: baseURL,
          token: token, urlSession: urlSession)))
  }
}

extension ToolReview {
  public func replacing(_ tool: ReviewedTool) -> ToolReview {
    var next = self
    next.tools = tools.map { $0.name == tool.name ? tool : $0 }
    return next
  }
}

extension ReviewedTool: Identifiable {
  public static let mcpKind = "mcp"
  public static let openAPIKind = "openapi"
  public var id: String { name }
}

extension ToolVersion: Identifiable {
  public var id: Int64 { version }
}

extension ToolDiffLine {
  public static let added = "add"
  public static let removed = "remove"
}

extension ApiToolSource: Identifiable {}

extension URLSession.AsyncBytes {
  func chunks(size: Int = 4096) -> AsyncThrowingStream<[UInt8], Error> {
    AsyncThrowingStream { continuation in
      let task = Task {
        var buffer: [UInt8] = []
        buffer.reserveCapacity(size)
        do {
          for try await byte in self {
            buffer.append(byte)
            if byte == UInt8(ascii: "\n") || buffer.count >= size {
              continuation.yield(buffer)
              buffer.removeAll(keepingCapacity: true)
            }
          }
          if !buffer.isEmpty { continuation.yield(buffer) }
          continuation.finish()
        } catch {
          continuation.finish(throwing: error)
        }
      }
      continuation.onTermination = { _ in task.cancel() }
    }
  }
}
