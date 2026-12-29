import SwiftUI

private enum KotoBar {
    static let ink = Color(red: 0.13, green: 0.22, blue: 0.19)
    static let green = Color(red: 0.24, green: 0.40, blue: 0.31)
    static let cream = Color(red: 0.97, green: 0.96, blue: 0.92)
    static let gold = Color(red: 0.89, green: 0.68, blue: 0.30)
}

struct ContentView: View {
    @StateObject private var listener = Listener()
    @AppStorage("kotobar.saved.phrases") private var savedJSON = "[]"
    @State private var page = "Home"
    @State private var text = "木漏れ日の中を歩く。"
    @State private var words: [[String]] = []
    @State private var loading = false
    @State private var systemAudio = false
    @State private var practiceIndex = 0
    @State private var revealed = false
    @State private var showCredits = false
    @State private var liveWords: [[String]] = []
    @State private var analysisID = UUID()
    private let pages = [("Home", "house"), ("Listen", "waveform"), ("Read", "text.book.closed"), ("Library", "bookmark"), ("Practice", "rectangle.on.rectangle")]
    private var saved: [String] { (try? JSONDecoder().decode([String].self, from: Data(savedJSON.utf8))) ?? [] }

    var body: some View {
        GeometryReader { geo in
            let wide = geo.size.width > 760
            HStack(spacing: 0) {
                if wide { sidebar.frame(width: 210) }
                VStack(spacing: 0) {
                    HStack {
                        if !wide { brand }
                        Spacer()
                        Text("JAPANESE STUDY").font(.system(size: 9, weight: .semibold, design: .rounded)).tracking(1.8).foregroundStyle(KotoBar.green)
                        Button { showCredits = true } label: { Image(systemName: "info.circle") }.buttonStyle(.plain).accessibilityLabel("About KotoBar and credits")
                    }.padding(.horizontal, wide ? 36 : 20).padding(.vertical, 20)
                    ScrollView {
                        VStack(alignment: .leading, spacing: 24) {
                            switch page {
                            case "Listen": listen
                            case "Read": reader
                            case "Library": library
                            case "Practice": practice
                            default: home
                            }
                        }.frame(maxWidth: 920, alignment: .leading).padding(wide ? 36 : 20).frame(maxWidth: .infinity)
                    }
                    if !wide { bottomNavigation }
                }
            }.background(KotoBar.cream).foregroundStyle(KotoBar.ink)
        }
        .tint(KotoBar.green)
        .onDisappear { listener.stop() }
        .onAppear { listener.onFinal = { value in if page == "Listen" { text = value } } }
        .onChange(of: page) { _, _ in if listener.active { listener.stop() } }
        .sheet(isPresented: $showCredits) {
            VStack(alignment: .leading, spacing: 20) {
                brand
                Text("Japanese, one small discovery at a time.").font(.title2)
                Text("Speech recognition may use Apple services. Saved phrases stay on this device. KotoBar’s readings and glosses are learning aids. Context can change meaning.").font(.body)
                ScrollView { Text(credits).font(.caption).frame(maxWidth: .infinity, alignment: .leading).textSelection(.enabled) }
                Button("Done") { showCredits = false }.buttonStyle(.borderedProminent)
            }.padding(28).frame(minWidth: 300, idealWidth: 480, minHeight: 320)
        }
    }

    private var brand: some View {
        HStack(spacing: 9) {
            Image(systemName: "waveform").font(.title2).foregroundStyle(.white).padding(7).background(Color(red: 0.91, green: 0.32, blue: 0.22), in: RoundedRectangle(cornerRadius: 10))
            Text("KotoBar").font(.system(size: 29, weight: .semibold, design: .serif)).tracking(-1)
            Text("聞く").font(.caption).foregroundStyle(KotoBar.green)
        }
    }
    private var sidebar: some View {
        VStack(alignment: .leading, spacing: 32) {
            brand.padding(.top, 24)
            VStack(spacing: 8) {
                ForEach(pages, id: \.0) { item in
                    Button { navigate(item.0) } label: {
                        HStack(spacing: 13) { Image(systemName: item.1).frame(width: 22); Text(item.0); Spacer() }
                            .font(.system(size: 14, weight: page == item.0 ? .semibold : .regular)).padding(13)
                            .background(page == item.0 ? KotoBar.green.opacity(0.10) : Color.clear, in: RoundedRectangle(cornerRadius: 12))
                    }.buttonStyle(.plain)
                }
            }
            Spacer()
            Text("耳をすませて。\nMake room for discovery.").font(.system(size: 13, design: .serif)).lineSpacing(7).foregroundStyle(KotoBar.green)
        }.padding(20).background(Color.white.opacity(0.48))
    }
    private var bottomNavigation: some View {
        HStack {
            ForEach(pages, id: \.0) { item in
                Button { navigate(item.0) } label: {
                    VStack(spacing: 5) { Image(systemName: item.1).font(.system(size: 18)); Text(item.0).font(.system(size: 10)) }.frame(maxWidth: .infinity).foregroundStyle(page == item.0 ? KotoBar.green : KotoBar.ink.opacity(0.55))
                }.buttonStyle(.plain)
            }
        }.padding(.vertical, 14).background(.regularMaterial)
    }
    private func heading(_ eyebrow: String, _ title: String, _ subtitle: String) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            Text(eyebrow.uppercased()).font(.system(size: 10, weight: .bold)).tracking(2).foregroundStyle(KotoBar.green)
            Text(title).font(.system(size: 38, weight: .regular, design: .serif))
            Text(subtitle).font(.system(size: 15)).foregroundStyle(KotoBar.ink.opacity(0.65)).lineSpacing(5)
        }
    }
    private var home: some View {
        Group {
            heading("Welcome to KotoBar", "Japanese, one phrase at a time.", "Listen to Japanese, explore a sentence, and save useful phrases.")
            VStack(alignment: .leading, spacing: 22) {
                HStack { Label("A MOMENT IN JAPANESE", systemImage: "sun.max").font(.system(size: 10, weight: .bold)).tracking(1.5); Spacer(); Text("01").font(.caption.monospaced()) }
                Text("木漏れ日").font(.system(size: 48, design: .serif))
                Text("こもれび  ·  komorebi").font(.system(size: 16)).foregroundStyle(KotoBar.green)
                Text("Sunlight filtering through the trees.").font(.system(size: 22, design: .serif))
                Button { text = "木漏れ日"; navigate("Read"); analyze() } label: { Label("Explore this word", systemImage: "arrow.right") }.buttonStyle(.bordered)
            }.padding(28).frame(maxWidth: .infinity, alignment: .leading).background(KotoBar.gold.opacity(0.18), in: RoundedRectangle(cornerRadius: 24))
            HStack(alignment: .top, spacing: 16) {
                discovery("Listen", "waveform", "Catch a phrase", "Turn spoken Japanese into something you can explore.")
                discovery("Read", "text.book.closed", "Follow your curiosity", "Bring a sentence. Discover its sounds and meanings.")
            }
            Label("\(saved.count) phrases collected in your library", systemImage: "bookmark").font(.caption).foregroundStyle(KotoBar.green)
        }
    }
    private func discovery(_ destination: String, _ icon: String, _ title: String, _ subtitle: String) -> some View {
        Button { navigate(destination) } label: {
            VStack(alignment: .leading, spacing: 13) { Image(systemName: icon).font(.title2).foregroundStyle(KotoBar.green); Text(title).font(.system(size: 20, design: .serif)); Text(subtitle).font(.caption).lineSpacing(4).foregroundStyle(KotoBar.ink.opacity(0.65)); Image(systemName: "arrow.up.right") }.frame(maxWidth: .infinity, alignment: .leading).padding(20).background(.white.opacity(0.65), in: RoundedRectangle(cornerRadius: 20))
        }.buttonStyle(.plain)
    }
    private var listen: some View {
        Group {
            heading("Listen", "Japanese, as you hear it.", "Start recording to see a transcript and live readings.")
            liveCaptions
            VStack(spacing: 22) {
                Image(systemName: listener.active ? "waveform.circle.fill" : "mic.circle").font(.system(size: 76, weight: .ultraLight)).foregroundStyle(KotoBar.green).symbolEffect(.pulse, isActive: listener.active)
                Text(listener.active ? "Listening…" : "Ready when you are").font(.system(size: 24, design: .serif))
                #if os(macOS)
                if listener.active {
                    Button("Show floating captions", systemImage: "macwindow.on.rectangle") { listener.showPanel() }
                }
                Picker("Audio source", selection: $systemAudio) { Text("Microphone").tag(false); Text("System audio").tag(true) }.pickerStyle(.segmented).frame(maxWidth: 320).disabled(listener.active)
                #endif
                Button { if listener.active { listener.stop() } else { listener.start(system: systemAudio) } } label: { Label(listener.active ? "Stop listening" : "Start listening", systemImage: listener.active ? "stop.fill" : "mic.fill").padding(.horizontal, 16).padding(.vertical, 7) }.buttonStyle(.borderedProminent)
                if !listener.status.isEmpty { Text(listener.status).font(.caption).multilineTextAlignment(.center) }
                Text("Speech recognition may use Apple services.").font(.caption).foregroundStyle(.secondary)
            }.padding(28).frame(maxWidth: .infinity).background(.white.opacity(0.65), in: RoundedRectangle(cornerRadius: 24))
            Text("TRANSCRIPT").font(.system(size: 10, weight: .bold)).tracking(2)
            TextEditor(text: $listener.draft).font(.system(size: 22, design: .serif)).scrollContentBackground(.hidden).frame(minHeight: 130).padding(16).background(.white.opacity(0.65), in: RoundedRectangle(cornerRadius: 16)).disabled(listener.active).accessibilityLabel("Transcript; editable when recording is stopped")
            Button { save(listener.draft) } label: { Label("Save transcript", systemImage: "bookmark") }.buttonStyle(.bordered).disabled(listener.draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            Button("Explore transcript →") { text = listener.draft; navigate("Read"); analyze() }.buttonStyle(.borderedProminent).disabled(listener.draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
        }
    }
    private var liveCaptions: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("LIVE CAPTIONS").font(.system(size: 10, weight: .bold)).tracking(2)
            if liveWords.isEmpty {
                Text(listener.draft.isEmpty ? "Your Japanese captions will appear here." : "Preparing readings…").font(.caption).foregroundStyle(.secondary).padding(.vertical, 28)
            } else {
                ScrollView(.horizontal) {
                    HStack(alignment: .top, spacing: 10) {
                        ForEach(Array(liveWords.enumerated()), id: \.offset) { index, word in
                            let color = captionColor(index)
                            VStack(spacing: 9) {
                                Text(word.first ?? "").font(.system(size: 27, weight: .medium, design: .serif)).foregroundStyle(color)
                                Text(word.count > 1 ? word[1] : " ").font(.system(size: 15)).foregroundStyle(color)
                                Text(word.count > 2 ? word[2] : " ").font(.system(size: 12)).foregroundStyle(color.opacity(0.85))
                                Text(word.count > 3 && !word[3].isEmpty ? word[3] : "—").font(.system(size: 12)).foregroundStyle(color).frame(maxWidth: 180).multilineTextAlignment(.center)
                            }.padding(16).frame(minWidth: 100).background(color.opacity(0.08), in: RoundedRectangle(cornerRadius: 16)).overlay(RoundedRectangle(cornerRadius: 16).stroke(color.opacity(0.2), lineWidth: 1))
                        }
                    }.padding(.vertical, 3)
                }
                Text("Japanese · kana · romaji · meaning").font(.caption2).foregroundStyle(.secondary)
            }
        }
        .task(id: listener.draft) {
            let draft = listener.draft.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !draft.isEmpty else { liveWords = []; return }
            do { try await Task.sleep(nanoseconds: 120_000_000) } catch { return }
            guard !Task.isCancelled, page == "Listen" else { return }
            let result = await readJapanese(String(draft.suffix(96)))
            guard !Task.isCancelled, page == "Listen", listener.draft.trimmingCharacters(in: .whitespacesAndNewlines) == draft else { return }
            liveWords = Array(result.suffix(8))
        }
    }
    private func captionColor(_ index: Int) -> Color {
        let colors = [KotoBar.green, Color(red: 0.25, green: 0.37, blue: 0.62), Color(red: 0.62, green: 0.32, blue: 0.28), Color(red: 0.51, green: 0.34, blue: 0.60)]
        return colors[index % colors.count]
    }
    private var reader: some View {
        Group {
            heading("Read", "Understand a Japanese sentence.", "Add Japanese text to explore its readings and word meanings.")
            TextEditor(text: $text).font(.system(size: 25, design: .serif)).scrollContentBackground(.hidden).frame(minHeight: 130).padding(18).background(.white.opacity(0.7), in: RoundedRectangle(cornerRadius: 18)).accessibilityLabel("Japanese text")
            HStack {
                Button { analyze() } label: { Label(loading ? "Reading…" : "Explore text", systemImage: "sparkle") }.buttonStyle(.borderedProminent).disabled(loading || text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                Button { save(text) } label: { Label(saved.contains(text.trimmingCharacters(in: .whitespacesAndNewlines)) ? "Saved" : "Save phrase", systemImage: "bookmark") }.buttonStyle(.bordered).disabled(text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            }
            if loading { ProgressView().frame(maxWidth: .infinity) }
            ForEach(Array(words.enumerated()), id: \.offset) { _, word in
                VStack(alignment: .leading, spacing: 8) {
                    HStack { Text(word.first ?? "").font(.system(size: 27, design: .serif)); Spacer(); Text(word.count > 1 ? word[1] : "").foregroundStyle(KotoBar.green) }
                    if word.count > 2 { Text(word[2]).font(.caption).foregroundStyle(.secondary) }
                    if word.count > 3 { Text(word[3]).font(.body) }
                }.textSelection(.enabled).padding(20).frame(maxWidth: .infinity, alignment: .leading).background(.white.opacity(0.65), in: RoundedRectangle(cornerRadius: 16))
            }
            if !loading && words.isEmpty { Text("Readings will appear here. Try a short Japanese sentence.").font(.caption).foregroundStyle(.secondary) }
        }
    }
    private var library: some View {
        Group {
            heading("Library", "Your saved Japanese.", "Select a phrase to explore it again. Saved on this device.")
            if saved.isEmpty { empty("bookmark", "Your collection starts with a phrase.", "Explore text in Read, then tap Save phrase.") }
            ForEach(saved, id: \.self) { phrase in
                HStack {
                    Button { text = phrase; navigate("Read"); analyze() } label: { Text(phrase).font(.system(size: 23, design: .serif)).frame(maxWidth: .infinity, alignment: .leading) }.buttonStyle(.plain)
                    Button { updateSaved(saved.filter { $0 != phrase }) } label: { Image(systemName: "trash").foregroundStyle(.secondary) }.buttonStyle(.plain).accessibilityLabel("Remove \(phrase)")
                }.padding(20).background(.white.opacity(0.65), in: RoundedRectangle(cornerRadius: 16))
            }
        }
    }
    private var practice: some View {
        Group {
            heading("Practice", "Review your saved phrases.", "Recall a saved phrase, then flip the card to check its reading.")
            if saved.isEmpty { empty("rectangle.on.rectangle", "A little collection goes a long way.", "Save a phrase in Read to begin practicing.") }
            else {
                let phrase = saved[practiceIndex % saved.count]
                Text("\(practiceIndex % saved.count + 1) / \(saved.count)").font(.caption.monospaced()).foregroundStyle(KotoBar.green)
                VStack(spacing: 22) {
                    Text(phrase).font(.system(size: 36, design: .serif)).multilineTextAlignment(.center)
                    if revealed {
                        if loading { ProgressView() }
                        else { ForEach(Array(words.enumerated()), id: \.offset) { _, word in Text(word.dropFirst().filter { !$0.isEmpty }.joined(separator: " · ")).font(.body).multilineTextAlignment(.center).foregroundStyle(KotoBar.green) } }
                    } else { Text("Say it aloud. What does it mean?").font(.caption).foregroundStyle(.secondary) }
                }.padding(32).frame(maxWidth: .infinity, minHeight: 280).background(.white.opacity(0.7), in: RoundedRectangle(cornerRadius: 24))
                HStack {
                    Button(revealed ? "Hide reading" : "Flip card") { revealed.toggle(); if revealed { analyzePhrase(phrase) } }.buttonStyle(.borderedProminent)
                    Button("Next phrase →") { analysisID = UUID(); loading = false; practiceIndex += 1; revealed = false; words = [] }.buttonStyle(.bordered)
                }
            }
        }
    }
    private func empty(_ icon: String, _ title: String, _ subtitle: String) -> some View {
        VStack(spacing: 18) { Image(systemName: icon).font(.system(size: 44, weight: .ultraLight)).foregroundStyle(KotoBar.green); Text(title).font(.system(size: 23, design: .serif)); Text(subtitle).font(.caption).foregroundStyle(.secondary); Button("Explore a phrase") { navigate("Read") }.buttonStyle(.borderedProminent) }.multilineTextAlignment(.center).padding(30).frame(maxWidth: .infinity, minHeight: 280).background(.white.opacity(0.6), in: RoundedRectangle(cornerRadius: 24))
    }
    private func analyze() { analyzePhrase(text) }
    private func analyzePhrase(_ phrase: String) {
        let requestID = UUID()
        analysisID = requestID
        let destination = page
        loading = true
        words = []
        Task {
            let result = await readJapanese(phrase)
            guard analysisID == requestID, page == destination else { return }
            words = result
            loading = false
        }
    }
    private func navigate(_ destination: String) {
        guard page != destination else { return }
        analysisID = UUID()
        loading = false
        words = []
        revealed = false
        liveWords = []
        if listener.active { listener.stop() }
        page = destination
    }
    private func save(_ phrase: String) {
        let value = phrase.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !value.isEmpty, !saved.contains(value) else { return }
        updateSaved([value] + saved)
    }
    private func updateSaved(_ phrases: [String]) { if let data = try? JSONEncoder().encode(phrases), let value = String(data: data, encoding: .utf8) { savedJSON = value }; practiceIndex = 0 }
    private var credits: String { guard let url = Bundle.main.url(forResource: "credits", withExtension: "txt") else { return "KotoBar · Native Japanese companion" }; return (try? String(contentsOf: url, encoding: .utf8)) ?? "KotoBar" }
}

