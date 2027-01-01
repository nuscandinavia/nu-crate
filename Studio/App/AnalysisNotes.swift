import AppKit
import StudioKit
import SwiftUI

@_silgen_name("nu_studio_note_stage")
private func noteStage(_ flags: UInt32) -> UInt8

extension Song {
    static let noteBreak = "\n\n"
    static func notes(_ text: String) -> [String] { text.components(separatedBy: noteBreak).filter { !$0.isEmpty } }
    var notes: [String] { Self.notes(analysisNote ?? "") }
}

@MainActor enum NoteDrafts {
    private static let key = "studio.note.drafts", preview = CommandLine.arguments.contains("--preview")
    private static var texts = preview ? [:] : UserDefaults.standard.dictionary(forKey: key) as? [String: String] ?? [:]

    static func name(_ ids: [String]) -> String { ids.count == 1 ? ids[0] : "+\(ids.sorted().joined(separator: ",").hashValue)" }
    static func text(_ ids: [String]) -> String { texts[name(ids)] ?? "" }
    static func keep(_ text: String, _ name: String) {
        texts[name] = text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? nil : String(text.prefix(2000))
    }
    static func save() { if !preview { UserDefaults.standard.set(texts.filter { !$0.key.hasPrefix("+") }, forKey: key) } }
}

struct AnalysisNotes: View {
    enum Stage: Equatable { case sending, reviewing, off, missing, open, kept, locked, failed(String) }

    @ObservedObject var lib: Library
    let ids: [String]
    let mixed: Bool
    let messages: [String]
    var lesson = false
    @ObservedObject var reviews = EditReviews.shared
    @ObservedObject var talk = NoteTalk.shared
    @ObservedObject var queue = ReviewQueue.shared
    @ObservedObject var pass = SecondPass.shared
    @ObservedObject var link = CodexLink.shared
    @ObservedObject private var teaching = NoteLesson.shared
    @AppStorage(CodexLink.key) private var codex = CodexLink.used

    private var items: [ReviewQueue.Item] { ids.prefix(400).compactMap { queue.letter($0) }.filter { $0.note == messages.last } }
    private var reply: String? {
        let replies = Set(items.map { $0.reply ?? "" })
        return replies.count == 1 && items.count == min(ids.count, 400) ? replies.first.flatMap { $0.isEmpty ? nil : $0 } : nil
    }
    private var stage: Stage? {
        guard let item = items.first(where: { $0.reply == nil }) else { return nil }
        if ids.allSatisfy({ lib.tracks[$0]?.protected == true }) { return .locked }
        let gone = CodexLink.missing
        switch noteStage((codex ? 1 : 0) | (gone ? 2 : 0) | (item.hold == "open" ? 4 : 0) | (item.hold == "kept" ? 8 : 0)) {
        case 1: return .off
        case 2: return .missing
        case 3: return .open
        case 4: return .kept
        default: break
        }
        return talk.issue(item.id).map(Stage.failed) ?? (talk.asking(item.id) ? .reviewing : .sending)
    }
    private var told: String? {
        let lines = Set(items.map { $0.told ?? "" })
        return reply != nil && lines.count == 1 ? lines.first.flatMap { $0.isEmpty ? nil : $0 } : nil
    }
    private func before(_ message: String) -> String? {
        guard ids.count == 1, message != messages.last, let past = items.first?.past, past.count == 2, past[0] == message else { return nil }
        return past[1]
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("Analysis notes").font(Theme.text(12, .medium)).foregroundStyle(Theme.secondary)
            if mixed {
                Text("These tracks have different notes.").font(Theme.text(12)).foregroundStyle(Theme.tertiary)
            } else if !messages.isEmpty {
                VStack(alignment: .trailing, spacing: 6) {
                    ForEach(Array(messages.enumerated()), id: \.offset) { n, message in
                        NoteBubble(text: message, own: true) { remove(n) }
                            .transition(.asymmetric(insertion: .offset(y: 34).combined(with: .opacity), removal: .opacity))
                        if let earlier = before(message) { NoteBubble(text: earlier, own: false).frame(maxWidth: .infinity, alignment: .leading) }
                    }
                    if let stage { NoteStage(stage: stage, codex: codex) { act(stage) }.transition(.opacity) }
                    if let reply {
                        NoteBubble(text: reply, own: false).frame(maxWidth: .infinity, alignment: .leading)
                            .transition(.asymmetric(insertion: .offset(y: 10).combined(with: .opacity), removal: .opacity))
                    }
                    if let told {
                        Text(told).font(Theme.text(12)).foregroundStyle(Theme.tertiary).fixedSize(horizontal: false, vertical: true)
                            .frame(maxWidth: .infinity, alignment: .leading).transition(.opacity)
                    }
                }.frame(maxWidth: .infinity, alignment: .trailing)
            }
            VStack(alignment: .leading, spacing: 10) {
                let asks = codex && !CodexLink.missing
                if lesson { NoteLine() }
                NoteBox(ids: ids, codex: asks, lesson: lesson, send: send).id("\(teaching.on ? 0 : teaching.round) \(NoteDrafts.name(ids))")
                    .anchorPreference(key: NoteSpot.self, value: .bounds) { NoteSpot.Place(box: lesson ? $0 : nil) }
            }
            .transformAnchorPreference(key: NoteSpot.self, value: .bounds) { if lesson { $0.card = $1 } }
            .background { if lesson { InspectorBoundary { NoteLesson.shared.end(away: true) } } }
            .id(NoteLesson.spot)
        }
        .task(id: stage == .off) {
            guard stage == .off else { return }
            await pass.look()
        }
        .animation(.easeOut(duration: 0.24), value: messages)
        .animation(.easeOut(duration: 0.2), value: stage)
        .animation(.easeOut(duration: 0.24), value: reply)
        .animation(.easeOut(duration: 0.2), value: told)
    }

    private func send(_ words: String) -> Bool {
        let songs = lib.addNote(words, ids)
        guard !songs.isEmpty, queue.send(songs, in: lib) else { return false }
        reviews.send(ids, in: lib)
        return true
    }
    private func act(_ stage: Stage) {
        switch stage {
        case .off, .missing:
            CodexSpot.open()
            if lib.panel == nil { lib.settings() } else { lib.panel = .settings }
        case .open, .kept: reviews.decide(true, ids.filter { queue.noted($0) })
        default: reviews.send(ids, in: lib)
        }
    }
    private func remove(_ n: Int) {
        lib.dropNote(n, ids)
        queue.withdraw(in: lib)
        talk.tidy()
    }
}

private struct NoteBox: View {
    let ids: [String]
    let codex: Bool
    let lesson: Bool
    let send: (String) -> Bool
    @FocusState private var editing: Bool
    @State private var text = ""
    @State private var name = ""

    private var words: String { text.trimmingCharacters(in: .whitespacesAndNewlines) }

    var body: some View {
        HStack(alignment: .bottom, spacing: 8) {
            TextField("Analysis notes", text: Binding(get: { text }, set: { text = $0; NoteDrafts.keep($0, name) }), prompt: Text(verbatim: ""), axis: .vertical)
                .focused($editing).defaultFocus($editing, false).textFieldStyle(.plain).lineLimit(2...8)
                .studioPrompt(ids.count > 1 ? "Write about these \(ids.count.formatted()) tracks" : "Add a note about this track", shown: text.isEmpty && !editing && !lesson)
                .background(alignment: .leading) { if lesson, text.isEmpty, !editing { NoteExample() } }
                .accessibilityLabel(ids.count > 1 ? "Note about \(trackCount(ids.count))" : "Note about this track")
                .padding(.vertical, 4)
                .onKeyPress(.return, phases: .down) { key in
                    if key.modifiers.isDisjoint(with: [.shift, .option]) { go() } else { (NSApp.keyWindow?.firstResponder as? NSTextView)?.insertNewlineIgnoringFieldEditor(nil) }
                    return .handled
                }
                .onExitCommand { editing = false }
            Button(action: go) {
                Image(systemName: "arrow.up").font(.system(size: 13, weight: .bold)).foregroundStyle(words.isEmpty ? Theme.tertiary : .black)
                    .frame(width: 26, height: 26).background(Circle().fill(words.isEmpty ? Theme.fill : Theme.ink))
                    .frame(width: 30, height: 30).contentShape(Rectangle())
            }.disabled(words.isEmpty).accessibilityLabel(codex ? "Send to review" : "Save note").animation(.easeOut(duration: 0.12), value: words.isEmpty)
        }
        .padding(.leading, 12).padding(.trailing, 5).padding(.vertical, 5)
        .overlay(RoundedRectangle(cornerRadius: 12, style: .continuous).strokeBorder(editing ? StudioInk.second : StudioInk.edge).allowsHitTesting(false))
        .contentShape(Rectangle()).onTapGesture { editing = true }
        .background { if editing { InspectorBoundary { editing = false } } }
        .onAppear { (name, text) = (NoteDrafts.name(ids), NoteDrafts.text(ids)) }
        .onChange(of: editing) { if editing { NoteLesson.shared.hand() } else { NoteDrafts.save() } }
        .onDisappear { NoteDrafts.save() }
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.willTerminateNotification)) { _ in NoteDrafts.save() }
    }

    private func go() {
        guard !words.isEmpty, send(words) else { return }
        text = ""
        NoteDrafts.keep("", name)
        NoteDrafts.save()
        editing = false
    }
}

private struct NoteBubble: View {
    let text: String
    let own: Bool
    var remove: (() -> Void)?
    @State private var hovering = false

    var body: some View {
        let shape = UnevenRoundedRectangle(topLeadingRadius: 12, bottomLeadingRadius: own ? 12 : 4, bottomTrailingRadius: own ? 4 : 12, topTrailingRadius: 12, style: .continuous)
        HStack(alignment: own ? .center : .top, spacing: own ? 4 : 8) {
            if !own { CodexMark().fill(Theme.secondary).frame(width: 16, height: 16).padding(.top, 7).accessibilityHidden(true) }
            if let remove {
                Spacer(minLength: 0)
                Button(action: remove) {
                    Image(systemName: "xmark").font(.system(size: 9, weight: .bold)).foregroundStyle(Theme.secondary)
                        .frame(width: 24, height: 24).contentShape(Rectangle())
                }.opacity(hovering ? 1 : 0).accessibilityLabel("Remove this note")
            }
            Text(text).font(Theme.text(13)).foregroundStyle(own ? Theme.ink : Theme.secondary).textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
                .padding(.horizontal, 11).padding(.vertical, 7)
                .background(shape.fill(own ? Color(white: 0.16) : .clear))
                .overlay(shape.strokeBorder(own ? .clear : StudioInk.edge).allowsHitTesting(false))
            if !own { Spacer(minLength: 24) }
        }
        .contentShape(Rectangle()).onHover { hovering = $0 }
        .accessibilityElement(children: .contain).accessibilityLabel(own ? "Your note" : "Answer")
    }
}

private struct NoteStage: View {
    let stage: AnalysisNotes.Stage
    let codex: Bool
    let act: () -> Void

    private var words: String {
        switch stage {
        case .sending: "Sending to review"
        case .reviewing: "In review"
        case .off: "Saved on this Mac. Codex can answer if you turn it on and send this note."
        case .missing: "Saved on this Mac. Codex is not installed."
        case .open: "Not sent yet."
        case .kept: "Kept on this Mac."
        case .locked: "Protected. This note stays on this Mac."
        case .failed(let why): why
        }
    }
    private var button: (title: String, label: String)? {
        switch stage {
        case .off: ("Turn on Codex", "Turn on Codex")
        case .missing: ("Set up Codex", "Set up Codex")
        case .open, .kept: codex && !CodexLink.missing ? ("Send", "Send this note to review") : nil
        case .failed: ("Retry", "Send the note again")
        default: nil
        }
    }
    private var moves: Bool { stage == .sending || stage == .reviewing }

    var body: some View {
        HStack(spacing: 6) {
            if moves { NoteDots() }
            Text(words).fixedSize(horizontal: false, vertical: true).multilineTextAlignment(.trailing)
            if let button {
                Button(action: act) { Text(button.title).fontWeight(.medium).foregroundStyle(Theme.ink).underline().fixedSize() }.accessibilityLabel(button.label)
            }
        }
        .font(Theme.text(12)).foregroundStyle(Theme.tertiary)
    }
}

private struct NoteDots: View {
    var body: some View {
        TimelineView(.animation(minimumInterval: 1 / 20)) { time in
            HStack(spacing: 2.5) {
                ForEach(0..<3, id: \.self) { n in
                    let turn = (time.date.timeIntervalSinceReferenceDate * 1.1 - Double(n) * 0.18).truncatingRemainder(dividingBy: 1)
                    Circle().fill(Theme.secondary).frame(width: 3.5, height: 3.5).opacity(0.3 + 0.7 * max(0, sin(turn * .pi)))
                }
            }
        }.accessibilityHidden(true)
    }
}

/// AppKit buttons need not resign a field editor. Compare the live clipped
/// bounds on click so scrolling or resizing cannot turn an inside click into a save.
struct InspectorBoundary: NSViewRepresentable {
    let outside: () -> Void
    final class Boundary: NSView {
        var outside: (() -> Void)?
        private var monitor: Any?
        override func hitTest(_ point: NSPoint) -> NSView? { nil }
        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            if let monitor { NSEvent.removeMonitor(monitor) }
            monitor = nil
            guard window != nil else { return }
            monitor = NSEvent.addLocalMonitorForEvents(matching: [.leftMouseDown,.rightMouseDown]) { [weak self] event in
                guard let self, let window = self.window, event.window === window,
                      !bounds.intersection(visibleRect).contains(convert(event.locationInWindow, from: nil)) else { return event }
                window.makeFirstResponder(nil)
                outside?()
                return event
            }
        }
        deinit { if let monitor { NSEvent.removeMonitor(monitor) } }
    }
    func makeNSView(context: Context) -> Boundary { Boundary() }
    func updateNSView(_ view: Boundary, context: Context) { view.outside = outside }
}

extension Library {
    func addNote(_ text: String, _ ids: [String]) -> [Song] {
        let line = text.components(separatedBy: Song.noteBreak).map { $0.trimmingCharacters(in: .newlines) }.filter { !$0.isEmpty }.joined(separator: "\n")
        patchInfo(ids: ids) { $0.analysisNote = ($0.notes + [String(line.prefix(2000))]).joined(separator: Song.noteBreak) }
        return ids.compactMap { tracks[$0] }.filter { $0.notes.last == String(line.prefix(2000)) }
    }
    func dropNote(_ n: Int, _ ids: [String]) {
        patchInfo(ids: ids) { song in
            var notes = song.notes
            guard notes.indices.contains(n) else { return }
            notes.remove(at: n)
            song.analysisNote = notes.isEmpty ? nil : notes.joined(separator: Song.noteBreak)
        }
    }
}
