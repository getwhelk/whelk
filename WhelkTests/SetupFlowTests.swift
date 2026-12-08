import Foundation
import Testing
import WhelkKit

@testable import Whelk

@Suite("Setup flow")
struct SetupFlowTests {

  @Test("the review can always be finished, and says what it did not write")
  func finishingIsNeverRefused() {
    var state = SetupState(onDeviceAvailable: false)
    state.step = SetupState.reviewStep
    #expect(!state.writesServerRow)
    #expect(state.canAdvance, "a person with no server yet must still be able to leave first run")
    #expect(
      state.summary.first?.applied == false,
      "the review says no row was written, which is what stops it lying"
    )

    state.hub = .onDevice
    #expect(state.writesServerRow)
    #expect(state.summary.first?.applied == true)

    var typed = SetupState()
    typed.step = SetupState.reviewStep
    typed.hub = .discovered
    #expect(!typed.writesServerRow, "a chosen kind with no address still writes nothing")
    #expect(typed.summary.first?.applied == false)
    typed.hubAddress = "mac-studio.local:41235"
    #expect(typed.writesServerRow)
    #expect(typed.summary.first?.applied == true)
  }

  @Test("a server on this machine resolves to loopback")
  func thisMachineHasAnAddress() {
    var state = SetupState()
    state.hub = .thisMachine
    #expect(state.hubURL?.absoluteString.contains("127.0.0.1") == true)
    #expect(state.hubURL?.absoluteString.contains("41235") == true)
    #expect(state.savesHubRow)
  }

  @Test("the on-device model has no server address")
  func onDeviceHasNoURL() {
    var state = SetupState()
    state.hub = .onDevice
    #expect(state.hubURL == nil)
    #expect(!state.savesHubRow)
    #expect(state.writesServerRow, "it writes a row, just not a server one")
  }

  @Test("an address choice with an empty field writes nothing")
  func emptyAddressWritesNothing() {
    var state = SetupState()
    state.hub = .manual
    state.hubAddress = ""
    #expect(state.hubURL == nil)
    #expect(!state.writesServerRow)
  }

  @Test("approvals open on the choice marked Recommended")
  func approvalsPreselectRecommended() {
    #expect(SetupState().approvals == .changesAndCommands)
    #expect(SetupState.Approvals.recommended == .changesAndCommands)
  }

  @Test("each approvals choice is stored in the spelling every client writes")
  func approvalsStoreTheSharedSpelling() {
    for choice in SetupState.Approvals.allCases {
      #expect(choice.stored == choice.rawValue)
      #expect(SetupState.Approvals(rawValue: choice.stored) == choice)
    }
  }

  @Test("the saved choice sets the rung an armed session starts at")
  func savedChoiceSetsTheStartingRung() throws {
    let defaults = try #require(UserDefaults(suiteName: "SetupFlowTests.startingRung"))
    defer { defaults.removePersistentDomain(forName: "SetupFlowTests.startingRung") }

    #expect(SetupState.Approvals.saved(in: defaults) == .recommended)
    defaults.set("noSuchChoice", forKey: SettingsKeys.approvalPolicy)
    #expect(SetupState.Approvals.saved(in: defaults) == .recommended)

    defaults.set(SetupState.Approvals.everyAction.stored, forKey: SettingsKeys.approvalPolicy)
    #expect(SetupState.Approvals.saved(in: defaults).startingRung == .everyAction)
    #expect(SetupState.Approvals.changesAndCommands.startingRung == .writes)
    #expect(SetupState.Approvals.readOnlyAutomatic.startingRung == .leavesWorkspace)
  }

  @Test("with no device model, the flow opens unanswered and the answer step waits for one")
  func nothingIsPreselectedWithoutADeviceModel() {
    let state = SetupState(onDeviceAvailable: false)
    #expect(state.hub == nil)
    #expect(state.writtenServer == nil)
    #expect(
      state.approvals == .recommended, "the default policy is set, so no step must ask for it")
    #expect(state.routing == .classifyOnDevice)

    #expect(state.step == SetupState.welcomeStep)
    #expect(state.canAdvance, "the welcome always advances")

    var answer = SetupState(onDeviceAvailable: false)
    answer.step = SetupState.answerStep
    #expect(!answer.canAdvance, "the answer step waits for a choice")
    answer.hub = SetupState.Hub.defaultForThisPlatform
    #expect(answer.canAdvance)

    var cloud = SetupState(onDeviceAvailable: false)
    cloud.step = SetupState.answerStep
    cloud.hub = .cloudKey
    #expect(!cloud.canAdvance, "a cloud row with no key answers nothing")
    cloud.hubToken = "sk-ant-test"
    #expect(cloud.canAdvance)
  }

  @Test("a device model that is not ready yet is shown with its reason, never hidden")
  func onDevicePresenceIsNeverASilentGap() {
    #expect(OnDeviceModel.classify(available: true, downloading: false, reason: nil) == .ready)
    #expect(
      OnDeviceModel.classify(available: true, downloading: true, reason: "ignored") == .ready,
      "a ready model is ready, whatever the other flags say")
    #expect(
      OnDeviceModel.classify(available: false, downloading: true, reason: "Still downloading.")
        == .recoverable("Still downloading."),
      "a model that downloads shows the reason, so it is not a silent gap")
    #expect(
      OnDeviceModel.classify(available: false, downloading: false, reason: "Turn it on.")
        == .recoverable("Turn it on."),
      "an off switch shows the reason and the action")
    #expect(
      OnDeviceModel.classify(available: false, downloading: false, reason: nil) == .absent,
      "with no reason and no model, there is nothing to show and nothing to do here")
  }

  @Test("with a device model, the flow pre-arms it and the answer step needs no tap")
  func deviceModelIsPreArmed() {
    let state = SetupState(onDeviceAvailable: true)
    #expect(state.hub == .onDevice, "the device model is the default, so no answer is a dead end")
    #expect(state.writesServerRow, "the pre-armed default writes its row on finish")
    #expect(state.savesHubRow == false, "the device model is never a server")

    state.step = SetupState.answerStep
    #expect(
      state.canAdvance,
      "the answer step opens already answered, so the first chat needs zero taps and no typing")
    #expect(
      state.finishesFromAnswerStep,
      "the device model has nothing to review, so the answer step finishes into the chat")

    let server = SetupState(onDeviceAvailable: false)
    server.step = SetupState.answerStep
    server.hub = .manual
    #expect(
      !server.finishesFromAnswerStep,
      "a server answer has an address and a token to review, so the review stays")
  }

  @Test("a whitespace-only cloud key cannot leave the answer step")
  func whitespaceCloudKeyCannotAdvance() {
    var state = SetupState()
    state.step = SetupState.answerStep
    state.hub = .cloudKey
    for blank in ["   ", "\t", "\n ", " \t\n"] {
      state.hubToken = blank
      #expect(!state.canAdvance, "a blank cloud key must not write a cloud row")
      #expect(state.credential == nil, "a blank cloud key is not a credential")
    }
    state.hubToken = "sk-ant-test"
    #expect(state.canAdvance)
  }

  @Test("the flow is three steps, and stepping is clamped at both ends")
  func steppingIsClamped() {
    #expect(SetupState.stepCount == 3)
    #expect(SetupState.welcomeStep == .welcome)
    #expect(SetupState.answerStep == .answer)
    #expect(SetupState.reviewStep == .review)

    let state = SetupState()
    state.retreat()
    #expect(state.step == SetupState.welcomeStep, "a back tap on the first step stays put")

    for _ in 0..<20 { state.advance() }
    #expect(state.step == SetupState.reviewStep, "past the last step is the last step")
    #expect(state.isLastStep)
  }

  @Test("the review reads back the chosen answer")
  func summaryReadsTheAnswer() {
    let state = SetupState()
    state.hub = .manual
    state.hubAddress = "mac-studio.local:41235"

    #expect(state.summary.count == 1, "the review is the single answer, not a list of defaults")
    #expect(state.summary.first?.term == "Answers")
    #expect(state.summary.first?.detail == "mac-studio.local:41235")
    #expect(state.summary.first?.applied == true)
  }

  @Test("an unset address says so rather than showing an empty line")
  func manualWithoutAnAddress() {
    let state = SetupState()
    state.hub = .manual
    #expect(state.summary.first?.detail == "Not set")
    #expect(state.summary.first?.applied == false)
  }

  @Test("an address the write would refuse is not marked applied")
  func anUnusableAddressIsNotApplied() {
    for typed in ["my hub", "http://", "://nope", " ", "hub local:41235"] {
      let state = SetupState()
      state.hub = .manual
      state.hubAddress = typed
      #expect(
        state.savesHubRow == false,
        "`\(typed)` is not an address the write would accept, so the review must not claim it"
      )
      #expect(state.summary.first?.applied == false)
    }

    let good = SetupState()
    good.hub = .manual
    good.hubAddress = "mac-studio.local:41235"
    #expect(good.savesHubRow)
  }

  @Test("choosing the on-device model applies without an address, and is not a server")
  func onDeviceIsAppliedAndIsNotAHub() {
    let state = SetupState()
    state.hub = .onDevice

    #expect(state.hub?.needsAddress == false)
    #expect(state.writesServerRow)
    #expect(
      state.savesHubRow == false, "an on-device row is never paired, so the note must not show")
    #expect(state.summary.first?.applied == true)
    #expect(state.summary.first?.detail == "The model on this device")

    state.hubAddress = "mac-studio.local:41235"
    #expect(state.savesHubRow == false)
  }

  @Test("the no-server answers lead, with the cloud key last")
  func noServerAnswersLead() {
    #expect(
      SetupState.Hub.fallbacks(onDeviceAvailable: true) == [.providerDirect, .onDevice, .cloudKey])
    #expect(SetupState.Hub.fallbacks(onDeviceAvailable: false) == [.providerDirect, .cloudKey])

    #expect(
      SetupState.Hub.hubChoicesOnThisPlatform.contains(.onDevice) == false,
      "the device answers when no server does, so it is never one of the server choices"
    )
    #expect(
      SetupState.Hub.hubChoicesOnThisPlatform.contains(.providerDirect) == false,
      "reaching a runtime directly is a no-server answer, not a server choice"
    )
    #expect(
      SetupState.Hub.hubChoicesOnThisPlatform.contains(.cloudKey) == false,
      "a cloud key is a no-server answer, not a server choice"
    )
  }

  @Test("adding the on-device model twice writes one row")
  @MainActor
  func addingTheOnDeviceModelTwiceWritesOneRow() async throws {
    let environment = AppEnvironment(inMemory: true)
    await environment.recordOpened()

    let first = try environment.addOnDeviceModel()
    let second = try environment.addOnDeviceModel()

    #expect(first.id == second.id, "the second call returns the row already there")
    #expect(try environment.servers.servers().filter { $0.kind == .onDevice }.count == 1)
  }

  @Test("an address is asked for where there is one to type, the direct runtime included")
  func remoteChoicesNeedAnAddress() {
    #expect(SetupState.Hub.onDevice.needsAddress == false)
    #expect(SetupState.Hub.thisMachine.needsAddress == false)
    #expect(SetupState.Hub.cloudKey.needsAddress == false)
    #expect(SetupState.Hub.discovered.needsAddress)
    #expect(SetupState.Hub.manual.needsAddress)
    #expect(
      SetupState.Hub.providerDirect.needsAddress,
      "the direct runtime is reached at one address the person types in first run"
    )
  }

  @Test("reaching a runtime directly writes one model server at the typed address")
  func providerDirectWritesOneModelServer() {
    let state = SetupState()
    state.hub = .providerDirect
    #expect(state.writtenServers.isEmpty, "nothing is written until an address is typed")
    #expect(state.writesServerRow == false)
    #expect(state.summary.first?.detail == "A model server you run")

    state.hubAddress = "http://desk.local:1234"
    state.hubToken = "  sk-abc  "

    let servers = state.writtenServers
    #expect(servers.count == 1)
    #expect(servers.first?.kind == .openAICompat)
    #expect(servers.first?.url.absoluteString == "http://desk.local:1234")
    #expect(servers.first?.apiKey == "sk-abc", "an optional key rides with the row, trimmed")
    #expect(state.writesServerRow)
    #expect(state.savesHubRow == false, "a model server is not a Whelk Server")
    #expect(state.hubURL == nil)
  }

  @Test("a server and a cloud key carry a credential, and an untyped key does not")
  func credentialFollowsTheAnswer() {
    let state = SetupState()
    state.hub = .manual
    state.hubAddress = "mac-studio.local:41235"
    state.hubToken = "  secret  "
    #expect(state.credential == "secret")
    #expect(state.savesHubRow)

    state.hub = .cloudKey
    #expect(state.credential == "secret", "the cloud key reuses the same field")

    state.hubToken = "   "
    #expect(state.credential == nil)
  }
}

@Suite("first run writes what it asked")
struct FirstRunWritesWhatItAsked {
  @Test("a Whelk Server row carries the workspace and the chosen route")
  func hubRowCarriesWorkspaceAndRoute() {
    let state = SetupState()
    state.hub = .manual
    state.hubAddress = "mac-studio.local:41235"
    state.hubWorkspace = "  /home/dg/project  "
    state.defaultModel = "code"
    #expect(state.writtenServers.first?.workspace == "/home/dg/project")
    #expect(state.defaultModelID == "whelk/code")
    state.defaultModel = "general"
    #expect(state.defaultModelID == "whelk/general")
    state.hubWorkspace = " "
    #expect(state.writtenServers.first?.workspace == nil)
  }

  @Test("the direct path has no route to name")
  func directPathHasNoRoute() {
    let state = SetupState()
    state.hub = .providerDirect
    state.defaultModel = "code"
    #expect(state.defaultModelID == nil)
  }

  @Test("an armed conversation starts on the server's route, never on its first listed model")
  func armModelPrefersTheRoute() {
    let listed = [ModelInfo(id: "embed-small"), ModelInfo(id: "whelk/code")]
    var server = ServerConfig(
      name: "Whelk Server", baseURL: URL(string: "http://mac-studio.local:41235")!,
      kind: .whelkHub, cachedModels: listed)
    #expect(AppEnvironment.armModel(for: .code, on: server) == "whelk/code")
    #expect(AppEnvironment.armModel(for: .general, on: server) == nil)
    server.defaultModel = "whelk/general"
    #expect(AppEnvironment.armModel(for: .general, on: server) == "whelk/general")
    #expect(AppEnvironment.armModel(for: .research, on: server) == "whelk/general")
  }
}
