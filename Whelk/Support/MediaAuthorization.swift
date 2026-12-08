import AVFoundation
import Foundation
import Speech

enum MediaAuthorization {
  static func speech() async -> SFSpeechRecognizerAuthorizationStatus {
    if case let current = SFSpeechRecognizer.authorizationStatus(), current != .notDetermined {
      return current
    }
    return await withCheckedContinuation { continuation in
      SFSpeechRecognizer.requestAuthorization { continuation.resume(returning: $0) }
    }
  }

  static func microphone() async -> Bool {
    await withCheckedContinuation { continuation in
      AVAudioApplication.requestRecordPermission { continuation.resume(returning: $0) }
    }
  }
}
