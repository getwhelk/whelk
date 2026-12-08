import Foundation
import Testing

@testable import Whelk
@testable import WhelkKit

@Suite("Discovery table parity")
struct LocalhostDiscoveryParityTests {
  private func swiftTable() -> [Int: Set<String>] {
    var byPort: [Int: Set<String>] = [:]
    for dialect in Dialect.allCases where !dialect.discoveryPorts.isEmpty {
      for port in dialect.discoveryPorts {
        byPort[port, default: []].insert(dialect.rawValue)
      }
    }
    return byPort
  }

  private func coreTable() -> [Int: Set<String>] {
    var byPort: [Int: Set<String>] = [:]
    for probe in portProbes() {
      byPort[Int(probe.port)] = Set(probe.claimants.map(\.wireValue))
    }
    return byPort
  }

  @Test("The two tables name the same ports and the same claimants")
  func tablesAgree() {
    let swift = swiftTable()
    let core = coreTable()
    #expect(
      Set(swift.keys) == Set(core.keys),
      "ports differ: Swift has \(Set(swift.keys).sorted()), the core has \(Set(core.keys).sorted())"
    )
    for (port, claimants) in core {
      #expect(
        swift[port] == claimants,
        "port \(port) is claimed by \(claimants.sorted()) in the core and \(swift[port]?.sorted() ?? []) in Swift"
      )
    }
  }

  @Test("The Whelk Server's port and handshake are the core's")
  func whelkServerAgrees() {
    #expect(LocalhostEndpointDiscovery.whelkServerPort == Int(whelkServerPort()))
    #expect(LocalhostEndpointDiscovery.whelkServerIdentityPath == whelkServerIdentityPath())
    for body in [
      #"{"whelk":"server","discovery":1,"auth":{"scheme":"bearer"}}"#,
      #"{"error":"unauthorized"}"#, "<html>nginx</html>", "", #"{"whelk":"client"}"#,
    ] {
      #expect(
        LocalhostEndpointDiscovery.isWhelkServerAnswer(body) == isWhelkServerAnswer(body: body),
        "the two sides disagree on whether \(body) names a Whelk Server")
    }
  }

  @Test("The probe path is the same on both sides")
  func probePathsAgree() {
    for probe in portProbes() {
      guard let first = probe.claimants.first,
        let dialect = Dialect(rawValue: first.wireValue)
      else {
        Issue.record("the core claims \(probe.port) for a flavor Swift does not know")
        continue
      }
      #expect(
        probe.modelsPath == "\(dialect.apiPathPrefix)/models",
        "port \(probe.port): the core probes \(probe.modelsPath) and Swift probes \(dialect.apiPathPrefix)/models"
      )
    }
  }

  @Test("The identity route is the same on both sides")
  func identityRoutesAgree() {
    for probe in portProbes() where probe.claimants.count > 1 {
      for claimant in probe.claimants {
        guard let dialect = Dialect(rawValue: claimant.wireValue) else {
          Issue.record("the core knows a flavor Swift does not: \(claimant.wireValue)")
          continue
        }
        #expect(
          dialect.identityPath == claimant.identityPath,
          "\(claimant.wireValue): the core says \(claimant.identityPath ?? "none") and Swift says \(dialect.identityPath ?? "none")"
        )
      }
    }
  }

  @Test("The tie-break is the same on both sides")
  func resolutionAgrees() async {
    for probe in portProbes() where probe.claimants.count > 1 {
      let claimants = probe.claimants.compactMap { Dialect(rawValue: $0.wireValue) }
      #expect(claimants.count == probe.claimants.count, "Swift does not know every claimant")

      for answered in [[], [LocalDialect.llamaCpp], probe.claimants] {
        let fromCore = resolveLocalDialect(claimants: probe.claimants, answered: answered)

        let answering = Set(answered.compactMap { $0.identityPath })
        let base = URL(string: "http://127.0.0.1:\(probe.port)")!
        let fromSwift = await LocalhostEndpointDiscovery.resolve(
          claimants,
          base: base,
          probe: { url in answering.contains(url.lastPathComponent) }
        )

        #expect(
          fromCore?.wireValue == fromSwift.rawValue,
          "port \(probe.port) with \(answered.map(\.wireValue)) answering: the core says \(fromCore?.wireValue ?? "none") and Swift says \(fromSwift.rawValue)"
        )

        let reversed: [LocalDialect] = probe.claimants.reversed()
        let coreReversed = resolveLocalDialect(claimants: reversed, answered: answered)
        let swiftReversed = await LocalhostEndpointDiscovery.resolve(
          claimants.reversed(),
          base: base,
          probe: { url in answering.contains(url.lastPathComponent) }
        )
        #expect(
          coreReversed?.wireValue == swiftReversed.rawValue,
          "port \(probe.port) reversed, with \(answered.map(\.wireValue)) answering: the core says \(coreReversed?.wireValue ?? "none") and Swift says \(swiftReversed.rawValue)"
        )
      }
    }
  }

  @Test("The candidate label matches what Swift renders")
  func labelsAgree() {
    #expect(
      candidateName(dialect: .lmStudio, host: "127.0.0.1", port: 1234)
        == "\(Dialect.lmStudio.displayName) (127.0.0.1:1234)"
    )
    #expect(
      candidateName(dialect: .ollama, host: "gpu-box", port: 11434)
        == "\(Dialect.ollama.displayName) (gpu-box:11434)"
    )
  }
}

extension LocalDialect {
  fileprivate var wireValue: String { dialectWire(dialect: self) }
  fileprivate var identityPath: String? { dialectIdentityPath(dialect: self) }
}
