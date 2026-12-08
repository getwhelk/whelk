import AVFoundation
import Foundation
import WhelkCore

@MainActor
@Observable
final class VoiceSpeaker: NSObject {
  private let synthesizer = AVSpeechSynthesizer()
  private var spokenPrefixLength: UInt32 = 0

  private(set) var isSpeaking = false

  override init() {
    super.init()
    synthesizer.delegate = self
  }

  func speakNewContent(of text: String) {
    guard let chunk = speakableChunk(text: text, spokenPrefix: spokenPrefixLength) else {
      return
    }
    spokenPrefixLength = chunk.spokenPrefix
    enqueue(chunk.text)
  }

  func finish(_ text: String) {
    guard let tail = speakableTail(text: text, spokenPrefix: spokenPrefixLength) else {
      return
    }
    spokenPrefixLength = tail.spokenPrefix
    enqueue(tail.text)
  }

  func reset() {
    synthesizer.stopSpeaking(at: .immediate)
    spokenPrefixLength = 0
    isSpeaking = false
  }

  private func enqueue(_ sentence: String) {
    let utterance = AVSpeechUtterance(string: sentence)
    utterance.voice = Self.voice(for: AVSpeechSynthesisVoice.currentLanguageCode())
    isSpeaking = true
    synthesizer.speak(utterance)
  }

  static func voice(for language: String) -> AVSpeechSynthesisVoice? {
    let installed = AVSpeechSynthesisVoice.speechVoices()
    let sameRegion = installed.filter { $0.language == language }
    let candidates =
      sameRegion.isEmpty
      ? installed.filter { $0.language.hasPrefix(languagePrefix(of: language)) }
      : sameRegion
    let systemDefault = AVSpeechSynthesisVoice(language: language)
    let best = candidates.max { lhs, rhs in
      (rank(lhs.quality), isDefault(lhs, systemDefault))
        < (rank(rhs.quality), isDefault(rhs, systemDefault))
    }
    return best
      ?? systemDefault
      ?? AVSpeechSynthesisVoice(language: "en-US")
  }

  private static func isDefault(
    _ voice: AVSpeechSynthesisVoice, _ systemDefault: AVSpeechSynthesisVoice?
  ) -> Int {
    voice.identifier == systemDefault?.identifier ? 1 : 0
  }

  private static func languagePrefix(of language: String) -> String {
    (language.split(separator: "-").first.map(String.init) ?? language) + "-"
  }

  private static func rank(_ quality: AVSpeechSynthesisVoiceQuality) -> Int {
    switch quality {
    case .premium: 3
    case .enhanced: 2
    default: 1
    }
  }
}

extension VoiceSpeaker: AVSpeechSynthesizerDelegate {
  nonisolated func speechSynthesizer(
    _ synthesizer: AVSpeechSynthesizer,
    didFinish utterance: AVSpeechUtterance
  ) {
    let stillSpeaking = synthesizer.isSpeaking
    Task { @MainActor in
      self.isSpeaking = stillSpeaking
    }
  }
}
