import Foundation
import NIOConcurrencyHelpers
import NIOCore
import NIOPosix
import NIOSSH
import WhelkKit

typealias NIOChannel = NIOCore.Channel

/// `@unchecked Sendable` because every mutable field lives in the `state`
/// box, which locks; the closures are `@Sendable` and the keys immutable.
public final class SSHPiTransport: PiTransport, @unchecked Sendable {
  private let host: String
  private let port: Int
  private let username: String
  private let privateKey: NIOSSHPrivateKey
  private let pinnedHostKeySHA256: String?
  private let onHostKeyPinned: (@Sendable (String) -> Bool)?
  private let remoteCommand: String

  private struct ConnectionState: Sendable {
    var group: MultiThreadedEventLoopGroup?
    var parentChannel: NIOChannel?
    var childChannel: NIOChannel?
  }
  private let state = NIOLockedValueBox(ConnectionState())

  public init(
    host: String,
    port: Int,
    username: String,
    privateKey: NIOSSHPrivateKey,
    pinnedHostKeySHA256: String? = nil,
    onHostKeyPinned: (@Sendable (String) -> Bool)? = nil,
    remoteCommand: String
  ) {
    self.host = host
    self.port = port
    self.username = username
    self.privateKey = privateKey
    self.pinnedHostKeySHA256 = pinnedHostKeySHA256
    self.onHostKeyPinned = onHostKeyPinned
    self.remoteCommand = remoteCommand
  }

  public convenience init(
    host: String,
    port: Int,
    username: String,
    rawEd25519PrivateKey: Data,
    pinnedHostKeySHA256: String? = nil,
    onHostKeyPinned: (@Sendable (String) -> Bool)? = nil,
    remoteCommand: String
  ) throws {
    self.init(
      host: host,
      port: port,
      username: username,
      privateKey: try NIOSSHPrivateKey(rawEd25519PrivateKey: rawEd25519PrivateKey),
      pinnedHostKeySHA256: pinnedHostKeySHA256,
      onHostKeyPinned: onHostKeyPinned,
      remoteCommand: remoteCommand
    )
  }

  /// How long the remote command has to acknowledge before the connection
  /// is given up on: a stalled server must not leave `open()` waiting forever.
  static let execAcknowledgeTimeout: Duration = .seconds(20)

  public func open() async throws -> AsyncStream<String> {
    try Task.checkCancellation()
    let group = MultiThreadedEventLoopGroup(numberOfThreads: 1)
    // One open at a time: a second open would orphan the first group and
    // its channels, which then leak until the process ends.
    let alreadyOpen = state.withLockedValue { current -> Bool in
      if current.group != nil { return true }
      current.group = group
      return false
    }
    if alreadyOpen {
      try? await group.shutdownGracefully()
      throw PiTransportError.connect(
        "This connection is already open. Close it before opening it again.")
    }

    let outcome = NIOLockedValueBox<PiTransportError?>(nil)
    let username = self.username
    let privateKey = self.privateKey
    let pinnedHostKeySHA256 = self.pinnedHostKeySHA256
    let onHostKeyPinned = self.onHostKeyPinned

    let bootstrap = ClientBootstrap(group: group)
      .channelInitializer { channel in
        channel.eventLoop.makeCompletedFuture {
          let authDelegate = SinglePublicKeyAuthDelegate(
            username: username,
            privateKey: privateKey,
            outcome: outcome
          )
          let hostKeyDelegate = TOFUHostKeyDelegate(
            pinnedFingerprint: pinnedHostKeySHA256,
            onPinned: onHostKeyPinned,
            outcome: outcome
          )
          let sshHandler = NIOSSHHandler(
            role: .client(
              .init(userAuthDelegate: authDelegate, serverAuthDelegate: hostKeyDelegate)
            ),
            allocator: channel.allocator,
            inboundChildChannelInitializer: nil
          )
          try channel.pipeline.syncOperations.addHandler(sshHandler)
        }
      }

    let parentChannel: NIOChannel
    do {
      parentChannel = try await bootstrap.connect(host: host, port: port).get()
    } catch {
      try? await group.shutdownGracefully()
      throw PiTransportError.connect("Couldn't reach \(host):\(port): \(error)")
    }
    state.withLockedValue { $0.parentChannel = parentChannel }

    var continuation: AsyncStream<String>.Continuation!
    let stream = AsyncStream<String> { continuation = $0 }
    let execAckPromise = parentChannel.eventLoop.makePromise(of: Void.self)
    let execHandler = PiExecChannelHandler(
      command: remoteCommand,
      continuation: continuation,
      execAcknowledged: execAckPromise
    )

    let childChannel: NIOChannel
    do {
      childChannel = try await Self.openSessionChannel(
        on: parentChannel,
        execHandler: execHandler,
        outcome: outcome
      )
    } catch {
      continuation.finish()
      try? await parentChannel.close().get()
      try? await group.shutdownGracefully()
      throw (error as? PiTransportError) ?? .connect("\(error)")
    }
    state.withLockedValue { $0.childChannel = childChannel }

    do {
      try await Self.awaitAcknowledgement(execAckPromise.futureResult, command: remoteCommand)
    } catch {
      continuation.finish()
      try? await childChannel.close().get()
      try? await parentChannel.close().get()
      try? await group.shutdownGracefully()
      throw PiTransportError.launch(
        "Connected over SSH, but `\(remoteCommand)` didn't start: \(error)")
    }

    return stream
  }

  /// The exec acknowledgment, or a timeout, or the caller's cancellation,
  /// whichever comes first.
  private static func awaitAcknowledgement(
    _ future: EventLoopFuture<Void>, command: String
  ) async throws {
    try await withThrowingTaskGroup(of: Void.self) { tasks in
      tasks.addTask { try await future.get() }
      tasks.addTask {
        try await Task.sleep(for: execAcknowledgeTimeout)
        throw PiTransportError.launch(
          "`\(command)` did not acknowledge within \(execAcknowledgeTimeout.components.seconds) seconds."
        )
      }
      defer { tasks.cancelAll() }
      try await tasks.next()
    }
  }

  private static func openSessionChannel(
    on parentChannel: NIOChannel,
    execHandler: PiExecChannelHandler,
    outcome: NIOLockedValueBox<PiTransportError?>
  ) async throws -> NIOChannel {
    try await withCheckedThrowingContinuation {
      (continuation: CheckedContinuation<NIOChannel, Error>) in
      parentChannel.eventLoop.execute {
        let sshHandler: NIOSSHHandler
        do {
          sshHandler = try parentChannel.pipeline.syncOperations.handler(type: NIOSSHHandler.self)
        } catch {
          continuation.resume(throwing: PiTransportError.connect("\(error)"))
          return
        }

        let settled = NIOLockedValueBox(false)
        let settleOnce: @Sendable () -> Bool = {
          settled.withLockedValue { existing in
            defer { existing = true }
            return !existing
          }
        }

        let childPromise = parentChannel.eventLoop.makePromise(of: NIOChannel.self)
        childPromise.futureResult.whenComplete { result in
          guard settleOnce() else { return }
          continuation.resume(with: result)
        }

        parentChannel.closeFuture.whenComplete { _ in
          guard settleOnce() else { return }
          let reason =
            outcome.withLockedValue { $0 }
            ?? .connect("SSH connection closed before the session channel opened")
          continuation.resume(throwing: reason)
        }

        sshHandler.createChannel(childPromise, channelType: .session) { childChannel, _ in
          childChannel.eventLoop.makeCompletedFuture {
            try childChannel.pipeline.syncOperations.addHandler(execHandler)
          }
        }
      }
    }
  }

  public func send(_ line: String) async throws {
    guard let childChannel = state.withLockedValue({ $0.childChannel }) else {
      throw PiTransportError.dropped("Transport is not open")
    }
    var buffer = childChannel.allocator.buffer(capacity: line.utf8.count + 1)
    buffer.writeString(line)
    buffer.writeInteger(UInt8(0x0A))
    do {
      try await childChannel.writeAndFlush(
        SSHChannelData(type: .channel, data: .byteBuffer(buffer))
      ).get()
    } catch {
      throw PiTransportError.dropped("\(error)")
    }
  }

  public func close() async {
    let (parentChannel, childChannel, group) = state.withLockedValue { state in
      defer {
        state.parentChannel = nil
        state.childChannel = nil
        state.group = nil
      }
      return (state.parentChannel, state.childChannel, state.group)
    }

    if let childChannel {
      try? await childChannel.close().get()
    }
    if let parentChannel {
      try? await parentChannel.close().get()
    }
    if let group {
      try? await group.shutdownGracefully()
    }
  }
}
