import Combine
import StudioKit
import SwiftUI

@MainActor final class NoteLesson: ObservableObject {
    enum Stage { case off, opening, shown, handed }
    static let shared = NoteLesson()
    static let key = "studio.guide.note", spot = "note.lesson", pause = 0.35
    static let examples = ["Second drop is 8 bars later", "The BPM is 174, not 87", "The key is 8A"]
    static let line = "Tell the analyzer what is wrong."

    @Published private(set) var stage = Stage.off
    private(set) var song: String?
    private(set) var round = 0
    var locked: (String) -> Bool = { _ in false }
    private weak var deck: Deck?
    private var watch: AnyCancellable?

    var on: Bool { stage != .off }
    var taught: String? { stage == .shown || stage == .handed ? song : nil }

    static func wanted(_ deck: Deck) -> Bool {
        deck.gridded && !deck.varies && !shared.locked(deck.id) && CodexLink.usable && !UserDefaults.standard.bool(forKey: key)
    }
    func follow(_ deck: Deck) {
        CodexLink.learn()
        if Self.wanted(deck), !GridStage.wanted(deck) { begin(deck) }
    }
    func begin(_ deck: Deck) {
        guard Self.wanted(deck) else { return }
        end(away: true)
        UserDefaults.standard.set(true, forKey: Self.key)
        (self.deck, song, stage) = (deck, deck.id, .opening)
        deck.teaching = true
        round += 1
        watch = deck.$revision.sink { [weak self, weak deck] _ in
            MainActor.assumeIsolated { if let self, deck?.id != self.song { self.end(away: true) } }
        }
        Task { [weak self, round] in
            try? await Task.sleep(for: .seconds(Self.pause))
            guard let self, self.round == round, stage == .opening else { return }
            stage = .shown
        }
    }
    func hand() {
        guard stage == .shown else { return }
        stage = .handed
        leave(true)
    }
    func end(away: Bool = false) {
        guard on else { return }
        leave(away)
        (stage, song, deck, watch) = (.off, nil, nil, nil)
        round += 1
    }
    func back() -> Bool {
        guard on else { return false }
        end()
        return true
    }
    private func leave(_ away: Bool) {
        guard let deck, deck.teaching else { return }
        if away { deck.editingPad = nil }
        deck.teaching = false
    }
}

struct NoteSpot: PreferenceKey {
    struct Place { var card, box, tab: Anchor<CGRect>? }
    static let defaultValue = Place()
    static func reduce(value: inout Place, nextValue: () -> Place) {
        let next = nextValue()
        value = Place(card: value.card ?? next.card, box: value.box ?? next.box, tab: value.tab ?? next.tab)
    }
}

struct NoteTeaching: ViewModifier {
    @ObservedObject var lib: Library
    @ObservedObject private var lesson = NoteLesson.shared
    private var shaded: Bool { lesson.stage == .opening || lesson.stage == .shown }

    func body(content: Content) -> some View {
        content
            .overlayPreferenceValue(NoteSpot.self) { place in
                GeometryReader { area in
                    if shaded { NoteShade(open: [place.card, place.tab].compactMap { $0.map { area[$0].insetBy(dx: -8, dy: -8) } }, box: place.box.map { area[$0] }).transition(.opacity) }
                }
                .allowsHitTesting(false).accessibilityHidden(true)
            }
            .animation(.easeOut(duration: 0.22), value: shaded)
            .onAppear { lesson.locked = { [weak lib] in lib?.tracks[$0]?.protected == true } }
            .onChange(of: lib.panel) { if lib.panel != nil { lesson.end(away: true) } }
            .onChange(of: lib.folder) { lesson.end(away: true) }
            .onChange(of: lib.showDecks) { lesson.end(away: true) }
            .onChange(of: lib.inspector) { lesson.end(away: true) }
            .onChange(of: lib.selected) { if lesson.stage == .handed { lesson.end(away: true) } }
    }
}

private struct NoteShade: View {
    let open: [CGRect]
    let box: CGRect?
    @State private var near = false

    var body: some View {
        ZStack {
            Path { path in
                path.addRect(CGRect(x: 0, y: 0, width: 8000, height: 8000))
                for area in open { path.addRoundedRect(in: area, cornerSize: CGSize(width: 14, height: 14), style: .continuous) }
            }
            .fill(.black.opacity(0.58), style: FillStyle(eoFill: true))
            if let box {
                let wide: CGFloat = near ? 2 : 22
                RoundedRectangle(cornerRadius: 12 + wide, style: .continuous).strokeBorder(.white, lineWidth: 1.5)
                    .frame(width: box.width + wide * 2, height: box.height + wide * 2).position(x: box.midX, y: box.midY)
                    .opacity(near ? 1 : 0)
                    .task {
                        try? await Task.sleep(for: .milliseconds(160))
                        withAnimation(.spring(duration: 0.42, bounce: 0.12)) { near = true }
                    }
            }
        }
        .clipped()
    }
}

struct NoteLine: View {
    var body: some View {
        HStack(alignment: .center, spacing: 10) {
            Text(NoteLesson.line).font(Theme.text(13, .medium)).foregroundStyle(Theme.ink).fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 0)
            Button("Got it") { NoteLesson.shared.end() }.buttonStyle(PanelButton(inset: 13, filled: true)).font(Theme.text(13, .medium)).fixedSize()
        }
    }
}

struct NoteExample: View {
    @State private var shown = ""
    var body: some View {
        Text(shown.isEmpty ? " " : shown).foregroundStyle(Theme.secondary).lineLimit(1).allowsHitTesting(false).accessibilityHidden(true)
            .task {
                try? await Task.sleep(for: .milliseconds(700))
                while !Task.isCancelled {
                    for words in NoteLesson.examples {
                        for n in 1...words.count {
                            shown = String(words.prefix(n))
                            try? await Task.sleep(for: .milliseconds(34))
                            if Task.isCancelled { return }
                        }
                        try? await Task.sleep(for: .seconds(2.4))
                        if Task.isCancelled { return }
                    }
                }
            }
    }
}
