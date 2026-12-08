import AVFoundation
import Foundation
import Speech

@MainActor
@Observable
final class VoiceTranscriber {
  enum State: Equatable {
    case idle
    case listening
    case unavailable(String)
  }

  enum Mode {
    case dictation
    case continuous
  }

  private(set) var state: State = .idle
  private(set) var transcript = ""

  private var mode: Mode = .dictation
  private var consecutiveErrors = 0
  private static let maxConsecutiveErrors = 3
  private var settledText = ""
  private var onFinalHandler: ((String) -> Void)?
  var onSegment: ((String, Date) -> Void)?

  private let audioEngine = AVAudioEngine()
  private var recognizer: SFSpeechRecognizer?
  private var request: SFSpeechAudioBufferRecognitionRequest?
  private var task: SFSpeechRecognitionTask?

  private enum StartError: Error {
    case noInput
  }

  /// Whether a tap may be installed on the input with this format. installTap
  /// raises an uncatchable Objective-C exception when either value is zero, so
  /// the caller must check first. This is the fault that crashed the mic button.
  nonisolated static func canInstallTap(sampleRate: Double, channelCount: UInt32) -> Bool {
    sampleRate > 0 && channelCount > 0
  }

  var isListening: Bool { state == .listening }

  func requestAuthorization() async -> Bool {
    let speech = await MediaAuthorization.speech()
    guard speech == .authorized else {
      state = .unavailable(
        String(
          localized: "Whelk needs permission to recognize speech. Turn it on in Settings.",
          comment: "Shown when speech recognition permission is refused."
        ))
      return false
    }
    let microphone = await MediaAuthorization.microphone()
    guard microphone else {
      state = .unavailable(
        String(
          localized: "Whelk needs permission to use the microphone. Turn it on in Settings.",
          comment: "Shown when microphone permission is refused."
        ))
      return false
    }
    return true
  }

  func start(mode: Mode = .dictation, onFinal: @escaping (String) -> Void) async {
    guard state != .listening else { return }
    guard await requestAuthorization() else { return }
    self.mode = mode
    self.onFinalHandler = onFinal
    settledText = ""
    consecutiveErrors = 0

    let recognizer = SFSpeechRecognizer(locale: .current) ?? SFSpeechRecognizer()
    guard let recognizer, recognizer.isAvailable else {
      state = .unavailable(
        String(
          localized: "Speech recognition isn't available for this language.",
          comment: "Shown when no speech recognizer exists for the user's locale."
        ))
      return
    }
    guard recognizer.supportsOnDeviceRecognition else {
      state = .unavailable(
        String(
          localized:
            "This language has no on-device speech model, and Whelk won't send your voice off the device. Download the language in Settings to use voice.",
          comment:
            "Shown when the locale has no on-device speech model, so recognition would require a server."
        ))
      return
    }
    self.recognizer = recognizer

    let request = SFSpeechAudioBufferRecognitionRequest()
    request.shouldReportPartialResults = true
    request.requiresOnDeviceRecognition = true
    self.request = request

    do {
      try configureSession()
    } catch {
      audioEngine.inputNode.removeTap(onBus: 0)
      deactivateSession()
      state = .unavailable(
        String(
          localized: "Couldn't start the microphone. Close anything else using it and try again.",
          comment: "Shown when the audio session can't be configured for recording."
        ))
      return
    }

    transcript = ""
    state = .listening
    startTask(on: recognizer, request: request)
  }

  private func startTask(
    on recognizer: SFSpeechRecognizer, request: SFSpeechAudioBufferRecognitionRequest
  ) {
    task = recognizer.recognitionTask(with: request) { [weak self] result, error in
      guard let self else { return }
      Task { @MainActor in
        if let result {
          let heard = result.bestTranscription.formattedString
          self.consecutiveErrors = 0
          self.transcript =
            self.settledText.isEmpty
            ? heard
            : self.settledText + " " + heard
          if result.isFinal {
            switch self.mode {
            case .dictation:
              let final = self.transcript
              self.stop()
              if !final.isEmpty { self.onFinalHandler?(final) }
            case .continuous:
              self.settledText = self.transcript
              self.onSegment?(heard, Date())
              self.rollToNextSegment()
            }
          }
        }
        if error != nil {
          switch self.mode {
          case .dictation:
            let heard = self.transcript
            self.stop()
            if !heard.isEmpty { self.onFinalHandler?(heard) }
          case .continuous:
            self.consecutiveErrors += 1
            self.settledText = self.transcript
            if self.consecutiveErrors >= Self.maxConsecutiveErrors {
              let heard = self.transcript
              self.stop()
              if !heard.isEmpty { self.onFinalHandler?(heard) }
            } else {
              self.rollToNextSegment()
            }
          }
        }
      }
    }
  }

  private func rollToNextSegment() {
    guard state == .listening, let recognizer else { return }
    task?.cancel()
    let next = SFSpeechAudioBufferRecognitionRequest()
    next.shouldReportPartialResults = true
    next.requiresOnDeviceRecognition = true
    request = next
    startTask(on: recognizer, request: next)
  }

  func finish() {
    let captured = transcript
    let tail = String(captured.dropFirst(settledText.count))
      .trimmingCharacters(in: .whitespacesAndNewlines)
    if !tail.isEmpty { onSegment?(tail, Date()) }
    stop()
    if !captured.isEmpty { onFinalHandler?(captured) }
  }

  func stop() {
    guard state == .listening || audioEngine.isRunning else { return }
    audioEngine.stop()
    audioEngine.inputNode.removeTap(onBus: 0)
    request?.endAudio()
    task?.cancel()
    request = nil
    task = nil
    if case .unavailable = state {} else { state = .idle }
    deactivateSession()
  }

  private func configureSession() throws {
    #if os(iOS)
      let session = AVAudioSession.sharedInstance()
      try session.setCategory(
        .playAndRecord, mode: .spokenAudio, options: [.duckOthers, .defaultToSpeaker])
      try session.setActive(true, options: .notifyOthersOnDeactivation)
    #endif

    let input = audioEngine.inputNode
    let format = input.outputFormat(forBus: 0)
    // installTap raises an Objective-C exception that no Swift catch can hold
    // when the format has no sample rate or no channel. The microphone is not
    // ready, so refuse here and let the caller show the actionable message.
    guard Self.canInstallTap(sampleRate: format.sampleRate, channelCount: format.channelCount)
    else {
      throw StartError.noInput
    }
    input.removeTap(onBus: 0)
    input.installTap(onBus: 0, bufferSize: 1024, format: format) { [weak self] buffer, _ in
      self?.request?.append(buffer)
    }
    audioEngine.prepare()
    try audioEngine.start()
  }

  private func deactivateSession() {
    #if os(iOS)
      try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
    #endif
  }
}
