#if os(macOS)
  import AVFoundation
  import Foundation
  import ScreenCaptureKit
  import Speech

  @MainActor
  @Observable
  final class SystemAudioTranscriber: NSObject {
    enum State: Equatable {
      case idle
      case capturing
      case unavailable(String)
    }

    private(set) var state: State = .idle

    private var onSegment: ((String, Date) -> Void)?

    private var stream: SCStream?
    private var recognizer: SFSpeechRecognizer?
    private var request: SFSpeechAudioBufferRecognitionRequest?
    private var task: SFSpeechRecognitionTask?
    private nonisolated let sink = AudioSink()
    private var latestPartial = ""

    func start(onSegment: @escaping (String, Date) -> Void) async {
      guard state != .capturing else { return }
      self.onSegment = onSegment
      latestPartial = ""

      guard await requestSpeechAuthorization() else {
        state = .unavailable(
          String(
            localized:
              "Whelk needs permission to use speech recognition. Grant it in System Settings to record a meeting.",
            comment: "Shown when speech recognition permission is refused for meeting capture."
          ))
        return
      }
      guard let recognizer = onDeviceRecognizer() else { return }
      self.recognizer = recognizer

      let request = SFSpeechAudioBufferRecognitionRequest()
      request.shouldReportPartialResults = true
      request.requiresOnDeviceRecognition = true
      self.request = request
      sink.set(request)

      do {
        try await startCapture()
      } catch {
        state = .unavailable(
          String(
            localized:
              "Whelk needs Screen Recording permission to hear the other side of a call. Grant it in System Settings, Privacy & Security, then start the recording again.",
            comment:
              "Shown when ScreenCaptureKit can't capture system audio, which on macOS needs Screen Recording permission."
          ))
        return
      }

      state = .capturing
      startRecognitionTask(on: recognizer, request: request)
    }

    func stop() {
      let tail = latestPartial.trimmingCharacters(in: .whitespacesAndNewlines)
      latestPartial = ""
      if !tail.isEmpty { onSegment?(tail, Date()) }

      let stream = self.stream
      self.stream = nil
      Task { try? await stream?.stopCapture() }
      sink.set(nil)
      request?.endAudio()
      task?.cancel()
      request = nil
      task = nil
      if case .unavailable = state {} else { state = .idle }
    }

    private func startCapture() async throws {
      let content = try await SCShareableContent.excludingDesktopWindows(
        false, onScreenWindowsOnly: true
      )
      guard let display = content.displays.first else {
        throw CaptureError.noDisplay
      }
      let filter = SCContentFilter(display: display, excludingWindows: [])

      let configuration = SCStreamConfiguration()
      configuration.capturesAudio = true
      configuration.excludesCurrentProcessAudio = true
      configuration.sampleRate = 48_000
      configuration.channelCount = 2
      configuration.width = 2
      configuration.height = 2
      configuration.minimumFrameInterval = CMTime(value: 1, timescale: 1)

      let stream = SCStream(filter: filter, configuration: configuration, delegate: nil)
      try stream.addStreamOutput(
        self, type: .audio, sampleHandlerQueue: .global(qos: .userInitiated))
      try await stream.startCapture()
      self.stream = stream
    }

    private enum CaptureError: Error {
      case noDisplay
    }

    private func startRecognitionTask(
      on recognizer: SFSpeechRecognizer,
      request: SFSpeechAudioBufferRecognitionRequest
    ) {
      task = recognizer.recognitionTask(with: request) { [weak self] result, error in
        guard let self else { return }
        let text = result?.bestTranscription.formattedString
        let isFinal = result?.isFinal ?? false
        let failed = error != nil
        Task { @MainActor in
          self.handle(text: text, isFinal: isFinal, failed: failed)
        }
      }
    }

    private func handle(text: String?, isFinal: Bool, failed: Bool) {
      if failed {
        rearm()
        return
      }
      guard let text else { return }
      guard isFinal else {
        latestPartial = text
        return
      }
      latestPartial = ""
      let settled = text.trimmingCharacters(in: .whitespacesAndNewlines)
      if !settled.isEmpty {
        onSegment?(settled, Date())
      }
      rearm()
    }

    private func rearm() {
      guard state == .capturing, let recognizer else { return }
      task?.cancel()
      let next = SFSpeechAudioBufferRecognitionRequest()
      next.shouldReportPartialResults = true
      next.requiresOnDeviceRecognition = true
      request = next
      sink.set(next)
      startRecognitionTask(on: recognizer, request: next)
    }

    private func onDeviceRecognizer() -> SFSpeechRecognizer? {
      let recognizer = SFSpeechRecognizer(locale: .current) ?? SFSpeechRecognizer()
      guard let recognizer, recognizer.isAvailable else {
        state = .unavailable(
          String(
            localized: "Speech recognition isn't available for this language.",
            comment: "Shown when no speech recognizer exists for the user's locale."
          ))
        return nil
      }
      guard recognizer.supportsOnDeviceRecognition else {
        state = .unavailable(
          String(
            localized:
              "This language has no on-device speech model, and Whelk won't send a meeting off the device. Download the language in Settings to record one.",
            comment:
              "Shown when the locale has no on-device speech model, so recognition would require a server."
          ))
        return nil
      }
      return recognizer
    }

    private func requestSpeechAuthorization() async -> Bool {
      await MediaAuthorization.speech() == .authorized
    }
  }

  private final class AudioSink: @unchecked Sendable {
    private let lock = NSLock()
    private var request: SFSpeechAudioBufferRecognitionRequest?

    func set(_ request: SFSpeechAudioBufferRecognitionRequest?) {
      lock.withLock { self.request = request }
    }

    func append(_ buffer: AVAudioPCMBuffer) {
      lock.withLock { request?.append(buffer) }
    }
  }

  extension SystemAudioTranscriber: SCStreamOutput {
    nonisolated func stream(
      _ stream: SCStream,
      didOutputSampleBuffer sampleBuffer: CMSampleBuffer,
      of type: SCStreamOutputType
    ) {
      guard type == .audio, sampleBuffer.isValid else { return }
      guard let buffer = Self.pcmBuffer(from: sampleBuffer) else { return }
      sink.append(buffer)
    }

    private nonisolated static func pcmBuffer(from sampleBuffer: CMSampleBuffer)
      -> AVAudioPCMBuffer?
    {
      guard let description = sampleBuffer.formatDescription,
        let streamDescription = description.audioStreamBasicDescription,
        let format = withUnsafePointer(
          to: streamDescription, { AVAudioFormat(streamDescription: $0) })
      else { return nil }

      let frames = AVAudioFrameCount(sampleBuffer.numSamples)
      guard frames > 0,
        let buffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: frames)
      else { return nil }
      buffer.frameLength = frames

      let audioBufferList = buffer.mutableAudioBufferList
      let status = CMSampleBufferCopyPCMDataIntoAudioBufferList(
        sampleBuffer,
        at: 0,
        frameCount: Int32(frames),
        into: audioBufferList
      )
      return status == noErr ? buffer : nil
    }
  }
#endif
