import Testing

@testable import Whelk

@Suite("Voice transcriber")
struct VoiceTranscriberTests {
  @Test("a tap installs only on a real input format, so the mic button never crashes")
  func tapRefusesAnInvalidFormat() {
    #expect(VoiceTranscriber.canInstallTap(sampleRate: 48000, channelCount: 1))
    #expect(VoiceTranscriber.canInstallTap(sampleRate: 44100, channelCount: 2))

    #expect(
      !VoiceTranscriber.canInstallTap(sampleRate: 0, channelCount: 0),
      "a zero format is the state that raised the uncatchable exception")
    #expect(
      !VoiceTranscriber.canInstallTap(sampleRate: 48000, channelCount: 0),
      "no channel is not a usable microphone")
    #expect(
      !VoiceTranscriber.canInstallTap(sampleRate: 0, channelCount: 1),
      "no sample rate is not a usable microphone")
  }
}
