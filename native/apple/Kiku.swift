import SwiftUI
import AVFoundation
import Speech
#if os(macOS)
import ScreenCaptureKit
#endif

func readJapanese(_ text: String) async -> [[String]] {
    await Task.detached(priority: .userInitiated) {
        guard let result = text.withCString({ kiku_read($0) }) else { return [[String]]() }
        defer { kiku_free(result) }
        return String(cString: result).split(separator: "\n").map {
            $0.split(separator: "\t", omittingEmptySubsequences: false).map(String.init)
        }.filter { $0.count == 4 }
    }.value
}

#if os(macOS)
private final class AudioOutput: NSObject, SCStreamOutput, SCStreamDelegate {
    let request: SFSpeechAudioBufferRecognitionRequest
    var stopped: ((Error) -> Void)?
    init(_ request: SFSpeechAudioBufferRecognitionRequest) { self.request = request }
    func stream(_ stream: SCStream, didStopWithError error: Error) { stopped?(error) }
    func stream(_ stream: SCStream, didOutputSampleBuffer sampleBuffer: CMSampleBuffer,
                of type: SCStreamOutputType) {
        if type == .audio && sampleBuffer.isValid && sampleBuffer.dataReadiness == .ready {
            request.appendAudioSampleBuffer(sampleBuffer)
        }
    }
}
#endif

@MainActor final class Listener: ObservableObject {
    @Published var active = false
    @Published var status = ""
    @Published var draft = ""
    var onFinal: ((String) -> Void)?
    private var generation = UUID()
    private var task: SFSpeechRecognitionTask?
    private var request: SFSpeechAudioBufferRecognitionRequest?
    private var speech: SFSpeechRecognizer?
    private var engine: AVAudioEngine?
    #if os(macOS)
    private var stream: SCStream?
    private var output: AudioOutput?
    #endif

    func start(system: Bool) {
        guard !active else { return }
        active = true
        status = "Checking speech permission…"
        let id = UUID()
        generation = id
        Task {
            let auth = await withCheckedContinuation { cont in
                SFSpeechRecognizer.requestAuthorization { cont.resume(returning: $0) }
            }
            guard id == generation else { return }
            guard auth == .authorized else { return fail("Allow Speech Recognition in Privacy settings.") }
            guard let recognizer = SFSpeechRecognizer(locale: Locale(identifier: "ja-JP")),
                  recognizer.isAvailable else { return fail("Japanese speech recognition is unavailable. Check your connection.") }
            speech = recognizer
            let req = SFSpeechAudioBufferRecognitionRequest()
            request = req
            req.shouldReportPartialResults = true
            req.requiresOnDeviceRecognition = recognizer.supportsOnDeviceRecognition
            req.addsPunctuation = true
            do {
                if system {
                    #if os(macOS)
                    status = "Allow system audio capture to continue."
                    let content = try await SCShareableContent.excludingDesktopWindows(true, onScreenWindowsOnly: true)
                    guard id == generation else { return }
                    guard let display = content.displays.first else { return fail("No display available.") }
                    let filter = SCContentFilter(display: display, excludingWindows: [])
                    let settings = SCStreamConfiguration()
                    settings.capturesAudio = true
                    settings.excludesCurrentProcessAudio = true
                    settings.sampleRate = 16000
                    settings.channelCount = 1
                    settings.width = 2
                    settings.height = 2
                    settings.minimumFrameInterval = CMTime(value: 1, timescale: 1)
                    let sink = AudioOutput(req)
                    sink.stopped = { [weak self] error in
                        Task { @MainActor in
                            guard let self, self.generation == id else { return }
                            self.fail(error.localizedDescription)
                        }
                    }
                    let capture = SCStream(filter: filter, configuration: settings, delegate: sink)
                    try capture.addStreamOutput(sink, type: .audio, sampleHandlerQueue: DispatchQueue(label:"app.kiku.audio"))
                    stream = capture
                    output = sink
                    try await capture.startCapture()
                    guard id == generation else { try? await capture.stopCapture(); return }
                    #endif
                } else {
                    let allowed = await AVCaptureDevice.requestAccess(for: .audio)
                    guard id == generation else { return }
                    guard allowed else { return fail("Allow microphone access in Privacy settings.") }
                    #if os(iOS)
                    let audio = AVAudioSession.sharedInstance()
                    try audio.setCategory(.playAndRecord, mode: .measurement, options: [.mixWithOthers, .defaultToSpeaker])
                    try audio.setActive(true)
                    #endif
                    let source = AVAudioEngine()
                    let input = source.inputNode
                    let format = input.outputFormat(forBus: 0)
                    guard format.sampleRate > 0 && format.channelCount > 0 else { return fail("No microphone input available.") }
                    input.installTap(onBus: 0, bufferSize: 1024, format: format) { buffer, _ in req.append(buffer) }
                    engine = source
                    source.prepare()
                    try source.start()
                }
                status = system ? "Listening to Mac audio" : "Listening through the microphone"
                let previous = draft.isEmpty ? "" : draft + "\n"
                task = recognizer.recognitionTask(with: req) { [weak self] result, error in
                    Task { @MainActor in
                        guard let self, self.generation == id else { return }
                        if let result {
                            let line = result.bestTranscription.formattedString
                            self.draft = previous + line
                            if result.isFinal {
                                self.onFinal?(line)
                                self.stop()
                                return
                            }
                        }
                        if let error { self.fail(error.localizedDescription) }
                    }
                }
            } catch {
                if generation == id { fail(error.localizedDescription) }
            }
        }
    }

    private func fail(_ reason: String) { stop(); status = reason }
    func stop() {
        guard active else { return }
        generation = UUID()
        active = false
        status = "Stopped"
        engine?.stop()
        engine?.inputNode.removeTap(onBus: 0)
        engine = nil
        #if os(macOS)
        if let capture = stream { Task { try? await capture.stopCapture() } }
        stream = nil
        output = nil
        #else
        try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
        #endif
        request?.endAudio()
        task?.cancel()
        task = nil
        request = nil
        speech = nil
    }
}

@main struct KikuApp: App {
    var body: some Scene {
        WindowGroup { ContentView().preferredColorScheme(.light) }
    }
}
