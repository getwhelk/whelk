import Foundation
import Testing

@testable import WhelkKit

@Suite("Conversation title")
struct ConversationTitleTests {
  @Test("an empty or whitespace title is untitled")
  func emptyIsUntitled() {
    #expect(ConversationStore.isUntitled(""))
    #expect(ConversationStore.isUntitled("   "))
    #expect(ConversationStore.isUntitled("\n\t "))
  }

  @Test("the default placeholder title is untitled")
  func defaultTitleIsUntitled() {
    #expect(ConversationStore.isUntitled(ConversationStore.defaultTitle))
  }

  @Test("a real title is not untitled")
  func realTitleIsTitled() {
    #expect(!ConversationStore.isUntitled("Fix the flaky test"))
  }

  @Test("a conversation created with the default is untitled, so auto-naming fires")
  func aDefaultConversationIsUntitled() throws {
    let store = ConversationStore(record: try WhelkRecord.inMemory())
    let conversation = try store.createConversation()
    #expect(ConversationStore.isUntitled(conversation.title))

    try store.setTitle("What's the weather in Cabo San Lucas tomorrow?", id: conversation.id)
    let fetched = try store.conversation(id: conversation.id)
    let renamed = try #require(fetched)
    #expect(!ConversationStore.isUntitled(renamed.title))
  }
}
