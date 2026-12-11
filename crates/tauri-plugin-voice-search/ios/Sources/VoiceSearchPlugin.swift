// SPDX-License-Identifier: MIT
//
// Native voice search for rContact: Apple Speech (SFSpeechRecognizer) fed from
// AVAudioEngine. Partial and final text is streamed to a Tauri Channel; listening
// stops on a second tap (stopListening), after ~1.8 s of silence once speech has
// started, after 8 s with no speech at all, or after 45 s in total.

import AVFoundation
import Speech
import SwiftRs
import Tauri

struct StartArgs: Decodable {
  let onEvent: Channel
}

class VoiceSearchPlugin: Plugin {
  private let audioEngine = AVAudioEngine()
  private var recognizer: SFSpeechRecognizer?
  private var request: SFSpeechAudioBufferRecognitionRequest?
  private var task: SFSpeechRecognitionTask?
  private var channel: Channel?
  private var silenceTimer: Timer?
  private var maxTimer: Timer?
  private var lastText = ""
  private var sentFinal = false
  private var tapInstalled = false
  /// Bumped on every start/stop so late callbacks from an old session are ignored.
  private var session = 0

  private static let silenceAfterSpeech: TimeInterval = 1.8
  private static let noSpeechTimeout: TimeInterval = 8
  private static let maxDuration: TimeInterval = 45

  private func makeRecognizer() -> SFSpeechRecognizer? {
    if let lang = Locale.preferredLanguages.first,
      let r = SFSpeechRecognizer(locale: Locale(identifier: lang))
    {
      return r
    }
    return SFSpeechRecognizer()
  }

  private func hasUsageStrings() -> Bool {
    let info = Bundle.main.infoDictionary ?? [:]
    return info["NSMicrophoneUsageDescription"] != nil
      && info["NSSpeechRecognitionUsageDescription"] != nil
  }

  @objc public func available(_ invoke: Invoke) {
    // Without the Info.plist strings iOS would terminate the app on the permission request.
    guard hasUsageStrings() else {
      invoke.resolve(["available": false, "reason": "Missing microphone/speech usage strings."])
      return
    }
    guard let r = makeRecognizer() else {
      invoke.resolve(["available": false, "reason": "Speech recognition isn't supported for this language."])
      return
    }
    if SFSpeechRecognizer.authorizationStatus() == .restricted {
      invoke.resolve(["available": false, "reason": "Speech recognition is restricted on this iPhone."])
      return
    }
    // `isAvailable` can be briefly false (e.g. offline without on-device support);
    // still offer the button and report a clear error on tap.
    invoke.resolve(["available": true, "onDevice": r.supportsOnDeviceRecognition])
  }

  @objc public func startListening(_ invoke: Invoke) {
    let args: StartArgs
    do {
      args = try invoke.parseArgs(StartArgs.self)
    } catch {
      invoke.reject("Invalid voice search arguments: \(error.localizedDescription)")
      return
    }
    guard hasUsageStrings() else {
      invoke.reject("Voice search isn't set up in this build.", code: "unavailable")
      return
    }
    requestPermissions { [weak self] ok, message in
      DispatchQueue.main.async {
        guard let self = self else { return }
        guard ok else {
          let msg = message ?? "Enable Microphone & Speech Recognition for rContact in iOS Settings."
          args.onEvent.send([
            "type": "state", "listening": false, "error": msg, "errorCode": "permissionDenied",
          ])
          invoke.reject(msg, code: "permissionDenied")
          return
        }
        do {
          try self.begin(channel: args.onEvent)
          invoke.resolve()
        } catch {
          let msg = "Couldn't start voice search: \(error.localizedDescription)"
          self.teardown()
          args.onEvent.send(["type": "state", "listening": false, "error": msg, "errorCode": "startFailed"])
          invoke.reject(msg, code: "startFailed")
        }
      }
    }
  }

  @objc public func stopListening(_ invoke: Invoke) {
    DispatchQueue.main.async { [weak self] in
      self?.finish(error: nil, code: nil)
      invoke.resolve()
    }
  }

  // MARK: - Permissions

  private func requestPermissions(_ done: @escaping (Bool, String?) -> Void) {
    SFSpeechRecognizer.requestAuthorization { status in
      guard status == .authorized else {
        done(false, "Enable Speech Recognition for rContact in iOS Settings → Privacy & Security → Speech Recognition.")
        return
      }
      let micDone: (Bool) -> Void = { granted in
        done(
          granted,
          granted ? nil : "Enable the Microphone for rContact in iOS Settings → Privacy & Security → Microphone.")
      }
      if #available(iOS 17.0, *) {
        AVAudioApplication.requestRecordPermission(completionHandler: micDone)
      } else {
        AVAudioSession.sharedInstance().requestRecordPermission(micDone)
      }
    }
  }

  // MARK: - Listening session (main thread)

  private func begin(channel: Channel) throws {
    // A new start while listening ends the old session cleanly first.
    if channel != nil { finish(error: nil, code: nil) } else { teardown() }
    session += 1
    let mySession = session

    guard let recognizer = makeRecognizer(), recognizer.isAvailable else {
      throw NSError(
        domain: "VoiceSearch", code: 1,
        userInfo: [NSLocalizedDescriptionKey: "Speech recognition isn't available right now (check your connection)."])
    }
    self.recognizer = recognizer
    self.channel = channel
    lastText = ""
    sentFinal = false

    let audioSession = AVAudioSession.sharedInstance()
    try audioSession.setCategory(.record, mode: .measurement, options: .duckOthers)
    try audioSession.setActive(true, options: .notifyOthersOnDeactivation)

    let request = SFSpeechAudioBufferRecognitionRequest()
    request.shouldReportPartialResults = true
    request.taskHint = .search
    if recognizer.supportsOnDeviceRecognition {
      request.requiresOnDeviceRecognition = true
    }
    self.request = request

    let input = audioEngine.inputNode
    let format = input.outputFormat(forBus: 0)
    guard format.sampleRate > 0, format.channelCount > 0 else {
      throw NSError(
        domain: "VoiceSearch", code: 2,
        userInfo: [NSLocalizedDescriptionKey: "No microphone input is available."])
    }
    input.installTap(onBus: 0, bufferSize: 1024, format: format) { [weak request] buffer, _ in
      request?.append(buffer)
    }
    tapInstalled = true

    audioEngine.prepare()
    try audioEngine.start()

    task = recognizer.recognitionTask(with: request) { [weak self] result, error in
      DispatchQueue.main.async {
        guard let self = self, self.session == mySession else { return }
        if let result = result {
          let text = result.bestTranscription.formattedString
          if !text.isEmpty {
            self.lastText = text
            self.armSilenceTimer(Self.silenceAfterSpeech)
          }
          self.channel?.send(["type": "result", "text": text, "isFinal": result.isFinal])
          if result.isFinal {
            self.sentFinal = true
            self.finish(error: nil, code: nil)
            return
          }
        }
        if let error = error {
          // "No speech detected" just means nothing was said: end quietly.
          let ns = error as NSError
          let quiet = ns.domain == "kAFAssistantErrorDomain" && [203, 216, 301, 1110].contains(ns.code)
          self.finish(
            error: quiet ? nil : "Voice search stopped: \(error.localizedDescription)",
            code: quiet ? nil : "recognitionFailed")
        }
      }
    }

    channel.send(["type": "state", "listening": true])
    armSilenceTimer(Self.noSpeechTimeout)
    maxTimer = Timer.scheduledTimer(withTimeInterval: Self.maxDuration, repeats: false) { [weak self] _ in
      guard let self = self, self.session == mySession else { return }
      self.finish(error: nil, code: nil)
    }
  }

  private func armSilenceTimer(_ interval: TimeInterval) {
    silenceTimer?.invalidate()
    let mySession = session
    silenceTimer = Timer.scheduledTimer(withTimeInterval: interval, repeats: false) { [weak self] _ in
      guard let self = self, self.session == mySession else { return }
      self.finish(error: nil, code: nil)
    }
  }

  /// Stop listening, keep what was heard as the final text, and report listening=false.
  private func finish(error: String?, code: String?) {
    guard let channel = channel else {
      teardown()
      return
    }
    if !sentFinal && !lastText.isEmpty {
      channel.send(["type": "result", "text": lastText, "isFinal": true])
      sentFinal = true
    }
    var state: JsonObject = ["type": "state", "listening": false]
    if let error = error { state["error"] = error }
    if let code = code { state["errorCode"] = code }
    teardown()
    channel.send(state)
  }

  /// Release the mic and recognizer. Safe to call repeatedly.
  private func teardown() {
    session += 1
    silenceTimer?.invalidate()
    silenceTimer = nil
    maxTimer?.invalidate()
    maxTimer = nil
    if audioEngine.isRunning {
      audioEngine.stop()
    }
    if tapInstalled {
      audioEngine.inputNode.removeTap(onBus: 0)
      tapInstalled = false
    }
    request?.endAudio()
    task?.cancel()
    request = nil
    task = nil
    recognizer = nil
    channel = nil
    try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
  }
}

@_cdecl("init_plugin_voice_search")
public func initPlugin() -> Plugin {
  return VoiceSearchPlugin()
}
