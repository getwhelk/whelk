import Testing

@testable import Whelk
@testable import WhelkKit

struct SystemPromptCompositionTests {
  @Test("The appearance a person chose is stored the way the core spells it")
  func appearanceStoresTheCoreSpelling() {
    #expect(AppearanceChoice.dark.rawValue == "dark")
    #expect(AppearanceChoice.paper.rawValue == "paper")
    #expect(AppearanceChoice.system.rawValue == "system")
    for choice in AppearanceChoice.allCases {
      #expect(AppearanceChoice(rawValue: choice.rawValue) == choice)
    }
  }

  @Test("A value this build does not know follows the desktop rather than failing")
  func anUnknownAppearanceFollowsTheDesktop() {
    #expect(AppearanceChoice(rawValue: "DARK") == .system)
    #expect(AppearanceChoice(rawValue: "chartreuse") == .system)
    #expect(AppearanceChoice(rawValue: "") == .system)
  }

  @Test("A project's prompt and files stand in front of the conversation's own")
  func theProjectStandsInFront() throws {
    let composed = try #require(
      composeSystemPrompt(
        parts: SystemPromptParts(
          conversation: "Answer in French.",
          appDefault: "Ignored.",
          project: "This is the Whelk repository.",
          files: [PinnedFile(filename: "spec.md", content: "SPEC BODY")]
        )))
    #expect(
      composed == "This is the Whelk repository.\n\n"
        + "<file name=\"spec.md\">\nSPEC BODY\n</file>\n\n"
        + "Answer in French.")
  }

  @Test("The application default applies only when the conversation names none")
  func theDefaultIsTheFallback() {
    #expect(
      composeSystemPrompt(
        parts: SystemPromptParts(
          conversation: "   ", appDefault: "Answer briefly.", project: nil, files: []))
        == "Answer briefly.")
    #expect(
      composeSystemPrompt(
        parts: SystemPromptParts(
          conversation: nil, appDefault: "  ", project: nil, files: [])) == nil)
  }
}

struct SystemPromptAssemblyTests {
  private func file(_ filename: String, _ content: String) -> ProjectFileRecord {
    ProjectFileRecord(projectId: ProjectID("p"), filename: filename, content: content)
  }

  @Test("A conversation inside a project keeps the prompt somebody wrote on it")
  func aConversationInAProjectKeepsItsOwn() {
    let composed = composeSystemPrompt(
      parts: systemPromptParts(
        conversation: "Answer in French.",
        appDefault: "Answer briefly.",
        project: ProjectRecord(name: "Whelk", systemPrompt: "Be terse."),
        files: [file("spec.md", "SPEC BODY")]
      ))
    #expect(
      composed == "Be terse.\n\n<file name=\"spec.md\">\nSPEC BODY\n</file>\n\nAnswer in French.")
  }

  @Test("A conversation inside a project with no prompt of its own keeps the application default")
  func aConversationInAProjectKeepsTheDefault() {
    let composed = composeSystemPrompt(
      parts: systemPromptParts(
        conversation: nil,
        appDefault: "Answer briefly.",
        project: ProjectRecord(name: "Whelk", systemPrompt: "Be terse."),
        files: []
      ))
    #expect(composed == "Be terse.\n\nAnswer briefly.")
  }

  @Test("Outside a project the conversation's own prompt stands over the default")
  func outsideAProject() {
    #expect(
      composeSystemPrompt(
        parts: systemPromptParts(
          conversation: "Answer in French.", appDefault: "Answer briefly.", project: nil, files: [])
      )
        == "Answer in French.")
    #expect(
      composeSystemPrompt(
        parts: systemPromptParts(
          conversation: "   ", appDefault: "Answer briefly.", project: nil, files: []))
        == "Answer briefly.")
  }

  @Test("Nothing set composes nothing")
  func nothingSet() {
    #expect(
      composeSystemPrompt(
        parts: systemPromptParts(conversation: nil, appDefault: "", project: nil, files: [])) == nil
    )
  }
}
