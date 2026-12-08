import Foundation

extension SessionError {
  public static func undecodable(underlying: String, messageID: MessageID? = nil) -> SessionError {
    SessionError(
      code: .decode,
      message: String(
        localized: "The response couldn't be read.",
        bundle: .module,
        comment: "Shown when a streamed frame cannot be decoded."
      ),
      underlying: underlying,
      messageID: messageID,
      messageKey: .streamUnreadable
    )
  }

  public static func onDeviceInterrupted(underlying: String, messageID: MessageID? = nil)
    -> SessionError
  {
    SessionError(
      code: .server,
      message: String(
        localized: "The on-device model couldn't finish this response.",
        bundle: .module,
        comment: "Shown when the on-device model fails part-way through a reply."
      ),
      underlying: underlying,
      messageID: messageID,
      messageKey: .onDeviceInterrupted
    )
  }

  public static func onDeviceUnavailable(messageID: MessageID? = nil) -> SessionError {
    SessionError(
      code: .network,
      message: String(
        localized:
          "The on-device model isn't available. Turn on Apple Intelligence in your device's settings, or pick a server.",
        bundle: .module,
        comment: "Shown when the on-device model cannot be used on this device."
      ),
      messageID: messageID,
      messageKey: .onDeviceUnavailable
    )
  }

  public static func unroutable(_ reason: ErrorReason) -> SessionError {
    SessionError(
      code: .unknown,
      message: SessionError.sentence(for: reason),
      messageKey: reason
    )
  }
}

extension SessionError {
  public var displayMessage: String {
    guard let messageKey, messageKey != .unknown,
      let rendered = Self.sentence(for: messageKey, arguments: messageArgs ?? [:])
    else { return message }
    return rendered
  }

  public static func sentence(for reason: ErrorReason, arguments: [String: String]) -> String? {
    switch reason {
    case .invalidBaseURL:
      return String(
        localized:
          "That server address doesn't look like a URL. Try something like http://mac-studio.local:1234.",
        bundle: .module,
        comment: "Shown when the server address the user typed can't be parsed as a URL."
      )
    case .apiKeyRejected:
      return String(
        localized: "The server rejected your API key. Check it in server settings.",
        bundle: .module,
        comment: "Shown when the server answers 401 or 403."
      )
    case .noChatEndpoint:
      return String(
        localized:
          "No chat endpoint at this address. Is it an OpenAI-compatible server, and is the path just the host and port?",
        bundle: .module,
        comment: "Shown when the server answers 404 to a chat request."
      )
    case .serverErrorStatus:
      guard let status = arguments["status"] else { return nil }
      return String(
        localized: "The server returned an error (HTTP \(status)). Check the server's logs.",
        bundle: .module,
        comment: "Shown for any other HTTP error status. The placeholder is the status code."
      )
    case .modelSlowToRespond:
      return String(
        localized: "The server took too long to respond. Is a model loaded?",
        bundle: .module,
        comment: "Shown when the request times out, most often because no model is loaded."
      )
    case .seatRequired:
      return String(
        localized: "You need a seat for this. Join with an invite, then try again.",
        bundle: .module,
        comment: "Shown when a member route refuses because the caller has no valid seat lease."
      )
    case .serverAnswerUnreadable:
      return String(
        localized: "The server's answer could not be read. Check the server's logs.",
        bundle: .module,
        comment: "Shown when the server's response could not be parsed into a usable value."
      )
    case .connectionDropped:
      return String(
        localized: "The connection dropped mid-response. Your partial reply is saved.",
        bundle: .module,
        comment: "Shown when the connection drops while a reply is streaming."
      )
    case .answerGone:
      return String(
        localized:
          "The server no longer holds the rest of this answer. What arrived is saved. Send the prompt again for a new answer.",
        bundle: .module,
        comment:
          "Shown when a dropped answer cannot be resumed because the server no longer holds it."
      )
    case .upstreamRetrying:
      guard let seconds = arguments["seconds"], let attempt = arguments["attempt"],
        let attempts = arguments["attempts"]
      else { return nil }
      return String(
        localized:
          "The model server did not answer. Trying again in \(seconds) s (attempt \(attempt) of \(attempts)).",
        bundle: .module,
        comment:
          "Shown while Whelk Server waits to send a failed model request again. The placeholders are the wait in seconds, the attempt number and the number of attempts."
      )
    case .transportSecurityBlocked:
      return String(
        localized:
          "The system blocked an insecure connection to this server. Use HTTPS, or reach the server over your LAN or VPN.",
        bundle: .module,
        comment: "Shown when App Transport Security refuses a plain-HTTP server."
      )
    case .serverUnreachable:
      return String(
        localized: "Can't reach your server. Is it running, and is your VPN connected?",
        bundle: .module,
        comment: "Shown for any other network failure reaching the server."
      )
    case .notAChatStream:
      return String(
        localized:
          "The server answered but not with a chat stream. Double-check the address points at an OpenAI-compatible endpoint.",
        bundle: .module,
        comment: "Shown when the server responds but never sends a decodable chat chunk."
      )
    case .frameTooLarge:
      guard let megabytes = arguments["megabytes"] else { return nil }
      return String(
        localized:
          "The server sent one reply frame larger than \(megabytes) MB without ending it, so Whelk stopped reading rather than run out of memory. Check the server is sending a chat stream and not something else.",
        bundle: .module,
        comment: "Shown when one streamed frame exceeds the parser's size bound."
      )
    case .noNetworkPath:
      return String(
        localized: "No network path to your server. Is your VPN connected?",
        bundle: .module,
        comment: "Shown when the connectivity wait expires with no network path at all."
      )
    case .cleartextToPublicHost:
      return String(
        localized:
          "This address is on the public internet and uses plain HTTP, so everything sent to it (your prompts, any API key) would travel unencrypted. Use HTTPS, or reach the server over your LAN, a VPN or Tailscale.",
        bundle: .module,
        comment: "Shown when the client refuses to send to a public host over plain HTTP."
      )
    case .ambiguousHostLiteral:
      return String(
        localized:
          "This address writes the host as a number, so Whelk can't tell whether it stays on your network. Write the host in full, like 192.168.1.50 or mac-studio.local, or use HTTPS.",
        bundle: .module,
        comment:
          "Shown when the client refuses to send to a host written as an integer or hex literal."
      )
    case .agentRefused:
      guard let address = arguments["address"] else { return nil }
      return String(
        localized:
          "Nothing is listening at \(address). The address is reachable, so check the agent is actually running there.",
        bundle: .module,
        comment:
          "Shown when a connection to an agent is refused, meaning the host is up but no agent is listening."
      )
    case .agentUnknownHost:
      guard let address = arguments["address"] else { return nil }
      return String(
        localized:
          "Can't find \(address). Check the name is right, and that your VPN is connected if the machine is on one.",
        bundle: .module,
        comment: "Shown when the agent's hostname does not resolve."
      )
    case .agentTimedOut:
      guard let address = arguments["address"], let seconds = arguments["seconds"] else {
        return nil
      }
      return String(
        localized:
          "No answer from the agent at \(address) after \(seconds) seconds. Check it is running and that the address can be reached from this device.",
        bundle: .module,
        comment:
          "Shown when an agent never answers within the bound. Names the silence and the duration without claiming which bound ran out."
      )
    case .agentNoNetwork:
      guard let address = arguments["address"] else { return nil }
      return String(
        localized: "No network path to \(address). Is your VPN connected?",
        bundle: .module,
        comment: "Shown when there is no usable network path to the agent at all."
      )
    case .protocolHubUnknownVersion:
      guard let address = arguments["address"] else { return nil }
      return String(
        localized:
          "The server at \(address) is older than this app, and doesn't say which version of the connection it speaks. Update the server, then try again.",
        bundle: .module,
        comment: "Shown when a server predates the protocol field in its handshake."
      )
    case .protocolHubBehind:
      guard let address = arguments["address"], let hub = arguments["hub"],
        let client = arguments["client"]
      else { return nil }
      return String(
        localized:
          "The server at \(address) speaks version \(hub) of the connection, and this app speaks \(client). Update the server, then try again.",
        bundle: .module,
        comment: "Shown when the server's wire protocol is older than the client's."
      )
    case .protocolClientBehind:
      guard let address = arguments["address"], let hub = arguments["hub"],
        let client = arguments["client"]
      else { return nil }
      return String(
        localized:
          "The server at \(address) speaks version \(hub) of the connection, and this app speaks \(client). Update the app, then try again.",
        bundle: .module,
        comment: "Shown when the server's wire protocol is newer than the client's."
      )
    case .rateLimited:
      return String(
        localized: "That server is refusing new requests for now, and didn't say for how long.",
        bundle: .module,
        comment: "Shown when a server returns a usage limit with no Retry-After header."
      )
    case .rateLimitedUntil:
      guard let raw = arguments["resets_at"], let epoch = TimeInterval(raw) else { return nil }
      let resetsAt = Date(timeIntervalSince1970: epoch)
      return String(
        localized:
          "That server is refusing new requests until \(resetsAt.formatted(date: .omitted, time: .shortened)).",
        bundle: .module,
        comment:
          "Shown when a server returns a usage limit; the placeholder is the local time it resets."
      )
    case .turnCutOff:
      return String(
        localized:
          "This reply stopped part way through because Whelk closed. What arrived is saved.",
        bundle: .module,
        comment: "Shown for a turn that log repair found interrupted by the app closing."
      )
    case .turnNeverStarted:
      return String(
        localized:
          "Whelk closed before this reply started, so nothing was received. Send it again.",
        bundle: .module,
        comment: "Shown for a prompt that log repair found had no reply at all."
      )
    case .streamUnreadable:
      return String(
        localized: "The response couldn't be read.",
        bundle: .module,
        comment: "Shown when a streamed frame cannot be decoded."
      )
    case .onDeviceInterrupted:
      return String(
        localized: "The on-device model couldn't finish this response.",
        bundle: .module,
        comment: "Shown when the on-device model fails part-way through a reply."
      )
    case .onDeviceUnavailable:
      return String(
        localized:
          "The on-device model isn't available. Turn on Apple Intelligence in your device's settings, or pick a server.",
        bundle: .module,
        comment: "Shown when the on-device model cannot be used on this device."
      )
    case .noServer:
      return String(
        localized: "No server is configured yet. Add one in Settings, then send this again.",
        bundle: .module,
        comment: "Shown when routing finds no server and no on-device model for a turn."
      )
    case .noModelKnown:
      guard let server = arguments["server"] else { return nil }
      return String(
        localized:
          "\(server) has no model yet. Choose a model to start.",
        bundle: .module,
        comment:
          "Shown when a server is configured but has no model to route to. The placeholder is the server name."
      )
    case .onDeviceNotDownloaded:
      return String(
        localized:
          "The on-device model hasn't downloaded yet. Finish the download, or pick a server.",
        bundle: .module,
        comment: "Shown when the on-device model is supported but not yet on the device."
      )
    case .onDeviceTooLong:
      return String(
        localized:
          "This conversation is longer than the on-device model accepts. Pick a server to continue it.",
        bundle: .module,
        comment: "Shown when a turn is too long for the on-device model."
      )
    case .agentReportedError:
      return String(
        localized: "The agent reported an error.",
        bundle: .module,
        comment: "Shown when the pi agent reports an error with no message of its own."
      )
    case .agentServerReportedError:
      return String(
        localized: "The agent server reported an error.",
        bundle: .module,
        comment: "Shown when the agent server reports an error with no message of its own."
      )
    case .cloudModelReportedError:
      return String(
        localized: "The cloud model reported an error.",
        bundle: .module,
        comment: "Shown when a cloud model reports an error with no message of its own."
      )
    case .agentAnsweredWithoutSession:
      return String(
        localized:
          "Couldn't start a session on that server. It answered, but not with a session. Check the workspace path and try again.",
        bundle: .module,
        comment: "Shown when a server answers the session mint successfully but sends no session."
      )
    case .serverFailedUnclassified:
      return String(
        localized: "Something went wrong talking to the server.",
        bundle: .module,
        comment: "Shown when a turn failed on something none of the other reasons describes."
      )
    case .cloudFailedUnclassified:
      return String(
        localized: "Something went wrong talking to the cloud server.",
        bundle: .module,
        comment: "Shown when a cloud turn failed on something none of the other reasons describes."
      )
    case .agentFailedUnclassified:
      return String(
        localized: "Something went wrong talking to the agent server.",
        bundle: .module,
        comment: "Shown when an agent turn failed on something none of the other reasons describes."
      )
    case .serverSaid:
      return arguments["said"]
    case .armedTailStopped:
      switch arguments["reason"] {
      case "hub_unreachable":
        return String(
          localized:
            "The server stopped answering, so this session is no longer being followed. Open it again to reconnect.",
          bundle: .module,
          comment: "Shown when a Work session's tail gives up after the server stops answering."
        )
      case "writes_failing":
        return String(
          localized:
            "This device could not record what the server sent, so following stopped rather than losing events. The record is unchanged.",
          bundle: .module,
          comment: "Shown when an armed session's tail stops because this device can't save events."
        )
      case "undecodable_frame":
        return String(
          localized:
            "The server sent something this version of Whelk cannot read, so following stopped rather than showing a transcript that may be wrong.",
          bundle: .module,
          comment: "Shown when an armed session's tail stops on a frame this app can't decode."
        )
      default:
        return nil
      }
    case .agentSendFailed:
      return String(
        localized:
          "Couldn't send that to the agent. The conversation still uses the server, so try again when it is reachable.",
        bundle: .module,
        comment: "Shown when posting a turn to the Whelk Server fails."
      )
    case .agentAnswerFailed:
      return String(
        localized:
          "Couldn't send your answer to the server. The agent is still waiting, so try again.",
        bundle: .module,
        comment: "Shown when an answer to a permission request does not reach the Whelk Server."
      )
    case .agentMissingBackend:
      return String(
        localized:
          "This conversation's Work backend is no longer in your servers. Add it back, or continue as a chat.",
        bundle: .module,
        comment: "Shown when a conversation's Work backend was removed from the servers."
      )
    case .recordWriteRefused:
      return String(
        localized:
          "This device refused to write to the conversation record, so the reply stopped part way through and what you see is incomplete. Check free storage, then try again.",
        bundle: .module,
        comment: "Shown when the event log cannot be written during a turn."
      )
    case .sshUnreachable:
      return String(
        localized:
          "Can't reach this host over SSH. Is it online, and are you on the right network or VPN?",
        bundle: .module,
        comment: "Shown when the SSH connection to a pi host can't be established."
      )
    case .sshKeyRejected:
      return String(
        localized:
          "SSH rejected your key for this host. Check the username and that this key is authorized.",
        bundle: .module,
        comment: "Shown when SSH authentication to a pi host is refused."
      )
    case .sshHostKeyChanged:
      return String(
        localized:
          "This host's SSH key changed since you first connected. If you didn't expect this, do not proceed: it could be a machine-in-the-middle.",
        bundle: .module,
        comment: "Shown when a pi host's SSH key no longer matches the pinned one."
      )
    case .piLaunchFailed:
      return String(
        localized:
          "Connected over SSH, but couldn't start pi on the host. Is `pi` installed and on PATH there?",
        bundle: .module,
        comment: "Shown when SSH connects but the pi agent fails to launch."
      )
    case .sshConnectionDropped:
      return String(
        localized:
          "Lost the SSH connection to the pi agent before it finished. Your reply so far is saved.",
        bundle: .module,
        comment: "Shown when the SSH channel closes mid-turn."
      )
    case .connectorOff:
      guard let name = arguments["name"] else { return nil }
      return String(
        localized:
          "The agent needed the \(name) connector, which is off. Turn it on to answer this, or ask something else.",
        bundle: .module,
        comment:
          "Shown when a turn needed a connector that is off. The placeholder is the connector name."
      )
    case .unknown:
      return nil
    }
  }

  public static func sentence(for reason: ErrorReason) -> String {
    sentence(for: reason, arguments: [:])
      ?? String(
        localized: "Something went wrong, and Whelk couldn't say what.",
        bundle: .module,
        comment: "Last-resort failure copy, shown only if a reason carries no renderable sentence."
      )
  }
}
