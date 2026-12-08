import Foundation

#if canImport(SystemExtensions) && DIRECT_BUILD
  import SystemExtensions

  enum SystemExtensionOutcome: Equatable, Sendable {
    case activated
    case needsApproval
    case failed(String)
  }

  @MainActor
  final class SystemExtensionActivator: NSObject {
    private var continuation: CheckedContinuation<SystemExtensionOutcome, Never>?
    private var request: OSSystemExtensionRequest?

    func activate(identifier: String) async -> SystemExtensionOutcome {
      await withCheckedContinuation { continuation in
        self.continuation = continuation
        let request = OSSystemExtensionRequest.activationRequest(
          forExtensionWithIdentifier: identifier, queue: .main)
        request.delegate = self
        self.request = request
        OSSystemExtensionManager.shared.submitRequest(request)
      }
    }

    private func finish(_ outcome: SystemExtensionOutcome) {
      continuation?.resume(returning: outcome)
      continuation = nil
      request = nil
    }
  }

  extension SystemExtensionActivator: @preconcurrency OSSystemExtensionRequestDelegate {
    func request(
      _ request: OSSystemExtensionRequest,
      actionForReplacingExtension existing: OSSystemExtensionProperties,
      withExtension extension: OSSystemExtensionProperties
    ) -> OSSystemExtensionRequest.ReplacementAction {
      .replace
    }

    func requestNeedsUserApproval(_ request: OSSystemExtensionRequest) {
      finish(.needsApproval)
    }

    func request(
      _ request: OSSystemExtensionRequest,
      didFinishWithResult result: OSSystemExtensionRequest.Result
    ) {
      switch result {
      case .completed:
        finish(.activated)
      case .willCompleteAfterReboot:
        finish(
          .failed(
            String(
              localized:
                "Restart this Mac to finish turning on the Whelk network extension, then join again.",
              comment: "Private network: the system extension needs a restart to activate.")))
      @unknown default:
        finish(.activated)
      }
    }

    func request(_ request: OSSystemExtensionRequest, didFailWithError error: Error) {
      finish(
        .failed(
          String(
            localized:
              "This Mac could not turn on the Whelk network extension: \(error.localizedDescription) Open it in System Settings, then join again.",
            comment: "Private network: the system extension activation failed.")))
    }
  }
#endif
