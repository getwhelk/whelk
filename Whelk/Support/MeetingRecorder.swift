import Foundation
import WhelkKit

@MainActor
@Observable
final class MeetingRecorder {
  private(set) var transcript = MeetingTranscript()
  private(set) var isRecording = false

  private let voice = VoiceTranscriber()
  #if os(macOS)
    private let systemAudio = SystemAudioTranscriber()
  #endif

  var micProblem: String? {
    if case .unavailable(let why) = voice.state { return why }
    return nil
  }

  var othersProblem: String? {
    #if os(macOS)
      if case .unavailable(let why) = systemAudio.state { return why }
      return nil
    #else
      return nil
    #endif
  }

  @discardableResult
  func start() async -> Bool {
    guard !isRecording else { return true }
    transcript = MeetingTranscript()

    voice.onSegment = { [weak self] text, at in
      self?.transcript.append(text, from: .me, at: at)
    }
    await voice.start(mode: .continuous) { _ in
    }
    if micProblem != nil { return false }

    #if os(macOS)
      await systemAudio.start { [weak self] text, at in
        self?.transcript.append(text, from: .others, at: at)
      }
    #endif

    isRecording = true
    return true
  }

  @discardableResult
  func finish() -> MeetingTranscript {
    guard isRecording else { return transcript }
    isRecording = false
    voice.finish()
    #if os(macOS)
      systemAudio.stop()
    #endif
    return transcript
  }
}
