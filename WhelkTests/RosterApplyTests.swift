import Foundation
import Testing

@testable import Whelk
@testable import WhelkKit

@Suite("Roster apply", .serialized)
@MainActor
struct RosterApplyTests {
  private let hubA = URL(string: "http://hub-a.local:4096")!
  private let hubB = URL(string: "http://hub-b.local:4096")!

  private func withRestoredWorkHost(_ body: () async throws -> Void) async rethrows {
    let key = SettingsKeys.agentServerURL
    let before = UserDefaults.standard.string(forKey: key)
    defer {
      UserDefaults.standard.set(before, forKey: key)
    }
    try await body()
  }

  private func entry(
    _ url: URL, _ kind: ServerKind, token: String? = nil, name: String? = nil,
    workspace: String? = nil
  ) -> (url: URL, token: String?, name: String?, kind: ServerKind, workspace: String?) {
    (url: url, token: token, name: name, kind: kind, workspace: workspace)
  }

  @Test("a paired Whelk Server carries the code's workspace, so it can arm")
  func pairedWorkspaceLandsOnTheRow() async throws {
    try await withRestoredWorkHost {
      let environment = AppEnvironment(inMemory: true)
      await environment.recordOpened()

      environment.applyRoster([entry(hubA, .whelkHub, name: "Hub A", workspace: "/srv/whelk")])

      let row = try #require(try environment.servers.agentServers().first)
      #expect(row.workspace == "/srv/whelk")
    }
  }

  @Test("a rescan keeps the workspace typed here over the code's")
  func rescanKeepsATypedWorkspace() async throws {
    try await withRestoredWorkHost {
      let environment = AppEnvironment(inMemory: true)
      await environment.recordOpened()
      environment.applyRoster([entry(hubA, .whelkHub, name: "Hub A")])
      var mine = try #require(try environment.servers.agentServers().first)
      mine.workspace = "/home/me/work"
      try environment.servers.save(mine)

      environment.applyRoster([entry(hubA, .whelkHub, name: "Hub A", workspace: "/srv/whelk")])

      let after = try #require(try environment.servers.agentServers().first)
      #expect(after.workspace == "/home/me/work")
    }
  }

  @Test("two backends of one kind stay two rows")
  func twoOfOneKindStayTwoRows() async throws {
    try await withRestoredWorkHost {
      let environment = AppEnvironment(inMemory: true)
      await environment.recordOpened()

      let outcome = environment.applyRoster([
        entry(hubA, .whelkHub, name: "Hub A"),
        entry(hubB, .whelkHub, name: "Hub B"),
      ])

      let agents = try environment.servers.agentServers()
      #expect(outcome.added == 2)
      #expect(agents.count == 2, "the second entry repointed the first instead of adding a row")
      #expect(Set(agents.map(\.baseURL)) == [hubA, hubB])
      #expect(Set(agents.map(\.name)) == ["Hub A", "Hub B"])
    }
  }

  @Test("the reported count matches the rows that landed")
  func reportedCountMatchesRows() async throws {
    try await withRestoredWorkHost {
      let environment = AppEnvironment(inMemory: true)
      await environment.recordOpened()

      let outcome = environment.applyRoster([
        entry(hubA, .whelkHub),
        entry(hubB, .opencode),
        entry(URL(string: "http://studio.local:1234")!, .openAICompat),
      ])

      let rows = try environment.servers.servers()
      #expect(outcome.added == 3)
      #expect(rows.count == 3)
    }
  }

  @Test("two token-protected servers each keep their own token")
  func twoTokensStayApart() async throws {
    try await withRestoredWorkHost {
      let environment = AppEnvironment(inMemory: true)
      await environment.recordOpened()

      let outcome = environment.applyRoster([
        entry(hubA, .whelkHub, token: "token-a", name: "Hub A"),
        entry(hubB, .whelkHub, token: "token-b", name: "Hub B"),
      ])

      let agents = try environment.servers.agentServers()
      #expect(outcome.added == 2)
      #expect(agents.count == 2, "a row was lost with its key")
      for row in agents {
        let expected = row.baseURL == hubA ? "token-a" : "token-b"
        #expect(try environment.servers.apiKey(for: row.id) == expected)
      }
    }
  }

  @Test("a tokenless rescan leaves an existing key alone")
  func rescanWithoutATokenKeepsTheKey() async throws {
    try await withRestoredWorkHost {
      let environment = AppEnvironment(inMemory: true)
      await environment.recordOpened()
      _ = environment.applyRoster([entry(hubA, .whelkHub, token: "token-a", name: "Hub A")])

      _ = environment.applyRoster([entry(hubA, .whelkHub, name: "Hub A")])

      let row = try #require(try environment.servers.agentServers().first)
      #expect(try environment.servers.apiKey(for: row.id) == "token-a")
    }
  }

  @Test("applying the same code twice does not duplicate rows")
  func reapplyingIsIdempotent() async throws {
    try await withRestoredWorkHost {
      let environment = AppEnvironment(inMemory: true)
      await environment.recordOpened()
      let code = [
        entry(hubA, .whelkHub, name: "Hub A"),
        entry(hubB, .whelkHub, name: "Hub B"),
      ]

      environment.applyRoster(code)
      environment.applyRoster(code)

      let agents = try environment.servers.agentServers()
      #expect(agents.count == 2)
    }
  }

  @Test("a rescan keeps a row the person renamed")
  func rescanKeepsARename() async throws {
    try await withRestoredWorkHost {
      let environment = AppEnvironment(inMemory: true)
      await environment.recordOpened()
      environment.applyRoster([entry(hubA, .whelkHub, name: "Hub A")])

      var mine = try #require(try environment.servers.agentServers().first)
      mine.name = "The good one"
      try environment.servers.save(mine)
      environment.applyRoster([entry(hubA, .whelkHub, name: "Hub A")])

      let after = try #require(try environment.servers.agentServers().first)
      #expect(after.name == "The good one")
    }
  }

  @Test("where Work runs is the roster's Whelk Server, and no legacy key is written")
  func workHostIsTheRostersWhelkServer() async throws {
    try await withRestoredWorkHost {
      UserDefaults.standard.removeObject(forKey: SettingsKeys.agentServerURL)
      let environment = AppEnvironment(inMemory: true)
      await environment.recordOpened()
      environment.applyRoster([
        entry(hubA, .whelkHub),
        entry(hubB, .whelkHub),
      ])

      // The roster is the one source: wakes and an armed turn's fallback host
      // read it, so a row the person deletes stops receiving them (RD-893).
      #expect(environment.whelkServer()?.url == hubA)
      #expect(environment.defaultAgentServer()?.baseURL == hubA)
      #expect(UserDefaults.standard.string(forKey: SettingsKeys.agentServerURL) == nil)
    }
  }

  @Test("two chat servers from one code stay two rows")
  func twoChatServersStayTwoRows() async throws {
    try await withRestoredWorkHost {
      let environment = AppEnvironment(inMemory: true)
      await environment.recordOpened()

      let outcome = environment.applyRoster([
        entry(URL(string: "http://studio.local:1234")!, .openAICompat, name: "Studio"),
        entry(URL(string: "http://mini.local:1234")!, .openAICompat, name: "Mini"),
      ])

      let chat = try environment.servers.chatServers()
      #expect(outcome.added == 2)
      #expect(chat.count == 2)
    }
  }

  private func sharedPreset(
    named name: String, claiming origin: WhelkCore.PresetOrigin
  ) -> WhelkCore.SharedPreset {
    stampPreset(
      preset: WhelkCore.SharedPreset(
        version: 1,
        name: name,
        systemPrompt: "Review code. Be terse.",
        modelId: nil,
        connectorIds: [],
        author: "Acme",
        exportedAt: 1_700_000_000,
        origin: nil,
        fingerprint: nil,
        signedBy: nil,
        signature: nil
      ),
      origin: origin
    )
  }

  @Test("a code's presets are stamped team by this device, not by the code")
  func codePresetsAreStampedByTheDevice() async throws {
    try await withRestoredWorkHost {
      let environment = AppEnvironment(inMemory: true)
      await environment.recordOpened()
      let carried = sharedPreset(named: "Reviewer", claiming: .handMade)

      let outcome = environment.applyRoster(
        [entry(hubA, .whelkHub, name: "Hub A")],
        presets: [carried]
      )

      let stored = try environment.presets.presets()
      #expect(outcome.presetsInstalled == 1)
      #expect(stored.count == 1)
      #expect(
        stored.first?.origin == PresetArrival.team,
        "the importer kept the origin the file claimed instead of stamping how it arrived"
      )
      #expect(stored.first?.fingerprint == carried.fingerprint)
    }
  }

  @Test("every preset a code carries is installed and counted")
  func everyCarriedPresetIsInstalled() async throws {
    try await withRestoredWorkHost {
      let environment = AppEnvironment(inMemory: true)
      await environment.recordOpened()

      let outcome = environment.applyRoster(
        [entry(hubA, .whelkHub, name: "Hub A")],
        presets: [
          sharedPreset(named: "Reviewer", claiming: .team),
          sharedPreset(named: "Explainer", claiming: .url),
        ]
      )

      let stored = try environment.presets.presets()
      #expect(outcome.added == 1)
      #expect(outcome.presetsInstalled == 2)
      #expect(Set(stored.map(\.name)) == ["Reviewer", "Explainer"])
      #expect(stored.allSatisfy { $0.origin == PresetArrival.team })
    }
  }

  @Test("a code with no presets installs none")
  func aCodeWithNoPresetsInstallsNone() async throws {
    try await withRestoredWorkHost {
      let environment = AppEnvironment(inMemory: true)
      await environment.recordOpened()

      let outcome = environment.applyRoster([entry(hubA, .whelkHub, name: "Hub A")])

      let stored = try environment.presets.presets()
      #expect(outcome.presetsInstalled == 0)
      #expect(stored.isEmpty)
    }
  }
}

@Suite("Persisted settings keys")
struct PersistedSettingsKeyTests {
  @Test("the Work-backend URL key keeps the spelling an older build wrote")
  func hubServerURLKeepsItsDiskSpelling() {
    #expect(
      SettingsKeys.hubServerURL == "daemonServerURL",
      """
      This key is read by ServerStore.adoptLegacyAgentServer to carry a \
      pre-roster Work backend into a roster row. Change the constant's \
      name as often as you like; changing the string strands the URL on \
      every device that has one, which reads as data loss because the \
      setting is still on disk and the app stops finding it.
      """
    )
  }
}
