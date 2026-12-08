import NIOCore
import NIOSSH
import WhelkKit

enum SSHTransportInternalError: Error {
  case execRejected
  case channelClosedBeforeExecAck
  case hostKeyRejected
}

/// `@unchecked Sendable` because NIO drives every handler method on the
/// channel's event loop, and the fields below are written from those methods
/// only; nothing reads them from another thread.
final class PiExecChannelHandler: ChannelInboundHandler, @unchecked Sendable {
  typealias InboundIn = SSHChannelData

  private let command: String
  private let continuation: AsyncStream<String>.Continuation
  private let execAcknowledged: EventLoopPromise<Void>

  private var parser = JSONLParser()
  private var streamFinished = false
  private var execSettled = false

  init(
    command: String, continuation: AsyncStream<String>.Continuation,
    execAcknowledged: EventLoopPromise<Void>
  ) {
    self.command = command
    self.continuation = continuation
    self.execAcknowledged = execAcknowledged
  }

  func channelActive(context: ChannelHandlerContext) {
    context.fireChannelActive()
    let execRequest = SSHChannelRequestEvent.ExecRequest(command: command, wantReply: true)
    context.triggerUserOutboundEvent(execRequest).whenFailure { [weak self] error in
      self?.failExec(error)
    }
  }

  func channelRead(context: ChannelHandlerContext, data: NIOAny) {
    let data = unwrapInboundIn(data)
    guard data.type == .channel, case .byteBuffer(let bytes) = data.data else {
      return
    }
    for line in parser.feed(bytes.readableBytesView) {
      continuation.yield(line)
    }
  }

  func userInboundEventTriggered(context: ChannelHandlerContext, event: Any) {
    switch event {
    case is ChannelSuccessEvent:
      succeedExec()
    case is ChannelFailureEvent:
      failExec(SSHTransportInternalError.execRejected)
    default:
      context.fireUserInboundEventTriggered(event)
    }
  }

  func channelInactive(context: ChannelHandlerContext) {
    finishStream()
    failExec(SSHTransportInternalError.channelClosedBeforeExecAck)
    context.fireChannelInactive()
  }

  func errorCaught(context: ChannelHandlerContext, error: Error) {
    finishStream()
    failExec(error)
    context.fireErrorCaught(error)
  }

  private func finishStream() {
    guard !streamFinished else { return }
    streamFinished = true
    for line in parser.finish() { continuation.yield(line) }
    continuation.finish()
  }

  private func succeedExec() {
    guard !execSettled else { return }
    execSettled = true
    execAcknowledged.succeed(())
  }

  private func failExec(_ error: Error) {
    guard !execSettled else { return }
    execSettled = true
    execAcknowledged.fail(error)
  }
}
