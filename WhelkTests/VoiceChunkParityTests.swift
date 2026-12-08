import Testing
import WhelkCore

@testable import Whelk

struct VoiceChunkParityTests {
  @Test func aHalfWrittenClauseIsNotSpokenYet() {
    #expect(speakableChunk(text: "The answer is", spokenPrefix: 0) == nil)
  }

  @Test func aFinishedSentenceIsSpokenAndTheFragmentWaits() throws {
    let chunk = try #require(speakableChunk(text: "One. Two", spokenPrefix: 0))
    #expect(chunk.text == "One.")
    #expect(chunk.spokenPrefix == 4)
  }

  @Test func aGrowingReplyIsNeverSpokenTwice() throws {
    let first = try #require(speakableChunk(text: "One. ", spokenPrefix: 0))
    let second = try #require(speakableChunk(text: "One. Two. ", spokenPrefix: first.spokenPrefix))
    #expect(second.text == "Two.")
  }

  @Test func theTailSpeaksAnEndingThatNeverGotItsPunctuation() throws {
    let spoken = try #require(speakableChunk(text: "Ready. Set", spokenPrefix: 0))
    let tail = try #require(speakableTail(text: "Ready. Set", spokenPrefix: spoken.spokenPrefix))
    #expect(tail.text == "Set")
    #expect(speakableTail(text: "Ready. Set", spokenPrefix: tail.spokenPrefix) == nil)
  }

  @Test func thePrefixSurvivesAReplyThatOpensWithAnEmoji() throws {
    let chunk = try #require(speakableChunk(text: "🐚 Hello. Next", spokenPrefix: 0))
    #expect(chunk.text == "🐚 Hello.")
    let tail = try #require(speakableTail(text: "🐚 Hello. Next", spokenPrefix: chunk.spokenPrefix))
    #expect(tail.text == "Next")
  }
}
