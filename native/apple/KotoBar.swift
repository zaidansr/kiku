import SwiftUI
import AVFoundation
import Speech
#if os(macOS)
import ScreenCaptureKit
#endif

func readJapanese(_ text: String) async -> [[String]] {
    await Task.detached(priority: .userInitiated) {
        guard let result = text.withCString({ kotobar_read($0) }) else { return [[String]]() }
        defer { kotobar_free(result) }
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
    private var panel: NSPanel?
    func showPanel() {
        if panel == nil {
            let window = NSPanel(contentRect: NSRect(x: 0, y: 0, width: 655, height: 200),
                                 styleMask: [.titled, .closable, .resizable, .nonactivatingPanel],
                                 backing: .buffered, defer: false)
            window.title = "KotoBar"
            window.level = .floating
            window.hidesOnDeactivate = false
            window.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary]
            window.isReleasedWhenClosed = false
            window.contentView = NSHostingView(rootView: FloatingCaptions(listener: self))
            window.center()
            panel = window
        }
        panel?.orderFrontRegardless()
    }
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
                    try capture.addStreamOutput(sink, type: .audio, sampleHandlerQueue: DispatchQueue(label:"app.kotobar.audio"))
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
        panel?.close()
        panel = nil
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

#if os(macOS)
private struct FloatingCaptions: View {
    @ObservedObject var listener: Listener
    @State private var words: [[String]] = []
    private let colors: [Color] = [.mint, .orange, .cyan, .pink, .yellow]
    var body: some View {
        VStack {
            HStack {
                Text(listener.status).font(.caption)
                Spacer()
                Button("Stop", action: listener.stop)
            }
            if words.isEmpty { Text("Waiting for Japanese…").frame(maxHeight: .infinity) }
            else {
                ScrollView(.horizontal) {
                    HStack(alignment: .top, spacing: 18) {
                        ForEach(Array(words.enumerated()), id: \.offset) { index, word in
                            VStack(spacing: 5) {
                                Text(word[0]).font(.title2.bold())
                                Text(word[1])
                                Text(word[2])
                                Text(word[3]).font(.caption)
                            }.foregroundStyle(colors[index % colors.count])
                        }
                    }
                }.defaultScrollAnchor(.trailing)
            }
        }
        .padding().frame(minWidth: 350, maxWidth: .infinity, minHeight: 170, maxHeight: .infinity)
        .background(Color(red: 0.07, green: 0.15, blue: 0.18)).preferredColorScheme(.dark)
        .task(id: listener.draft) {
            try? await Task.sleep(nanoseconds: 90_000_000)
            guard !Task.isCancelled else { return }
            let output = await readJapanese(String(listener.draft.suffix(96)))
            if !Task.isCancelled { words = Array(output.suffix(9)) }
        }
    }
}
#endif

@main struct KotoBarApp: App {
    var body: some Scene {
        WindowGroup {
            ContentView().preferredColorScheme(.light).task {
                #if os(macOS) || targetEnvironment(simulator)
                if ProcessInfo.processInfo.arguments.contains("--kotobar-smoke-test") {
                    let answer = await readJapanese("日本語")
                    let path = FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask)[0]
                    try? FileManager.default.createDirectory(at: path, withIntermediateDirectories: true)
                    if answer.first == ["日本語", "にほんご", "nihongo", "Japanese"] {
                        try? "passed".write(to: path.appendingPathComponent("kotobar-test-ok"), atomically: true, encoding: .utf8)
                    }
                }
                #endif
            }
        }
    }
}
