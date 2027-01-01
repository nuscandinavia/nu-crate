import AppKit
import AVFoundation
import SwiftUI
import StudioKit

@_silgen_name("nu_studio_overall")
private func introOverall(_ path: UnsafePointer<CChar>?, _ duration: Double, _ bins: UnsafePointer<UInt8>?, _ count: Int, _ out: UnsafeMutablePointer<UInt8>) -> Double

@MainActor final class IntroGate: ObservableObject {
    static let shared = IntroGate(), key = "studio.intro.seen"

    struct Hooks {
        var move: @MainActor (Library) -> TakeOver = { TakeOver($0) }
        var found: ((Library) -> IntroFacts.Found?)?
        var progress: ((Library) -> (done: Int, of: Int)?)?
        var retry: ((Library) -> Void)?
        var model: @MainActor () -> IntroStems.Model = { !AnalysisEngine.included ? .absent : StemFetch.shared.here ? .here : StemFetch.shared.progress == nil ? .needed : .loading }
        var auto: @MainActor () -> Bool = { AnalysisSettings.on(AnalysisSettings.enabled) && StemModel.current.missing == nil }
        var offers: @MainActor () -> AnyView = { AnyView(StemOffer()) }
        var assist: @MainActor () -> IntroAssist = { IntroCodex.now }
        var turn: @MainActor (Bool) -> Void = { IntroCodex.turn($0) }
    }
    var hooks = Hooks()
    @Published private(set) var story: IntroStory?
    @Published private(set) var covered = false
    @Published private var loads = false
    private let saved: UserDefaults
    private var work: Task<Void, Never>?

    init(saved: UserDefaults = .standard) { self.saved = saved }
    var seen: Bool { saved.bool(forKey: Self.key) }

    nonisolated static let greets = true
    func first(_ lib: Library, greets: Bool = greets) {
        if greets, !seen, !lib.previews { open(lib, fresh: true) }
    }
    func open(_ lib: Library, fresh: Bool = false) {
        guard story == nil, lib.panel == nil else { return }
        let move = hooks.move(lib)
        var actions = IntroActions()
        actions.keys = { theirs in
            move.useKeys(theirs)
            return move.keysNote
        }
        actions.stems = { [weak self] on in self?.stems(on) ?? .here }
        actions.assist = { [weak self] on in
            self?.hooks.turn(on)
            return self?.hooks.assist() ?? IntroAssist()
        }
        actions.codex = { IntroCodex.act($0) }
        actions.look = { await IntroCodex.look(after: 5) }
        actions.auto = { [weak self] on in self?.auto(on) }
        actions.retry = { [retry = hooks.retry] in
            if let retry { retry(lib) } else { LibraryRefresh.shared?.check(asked: true) }
        }
        actions.open = { [weak self] in
            self?.covered = false
            if lib.tracks.isEmpty, self?.story?.facts.found == .reading { LibraryRefresh.shared?.welcome = true }
            else { Self.ready(lib) }
        }
        actions.finish = { [weak self] in self?.close() }
        loads = hooks.model().open
        Task { await IntroCodex.look() }
        guard let story = IntroStory(actions: actions) else {
            saved.set(true, forKey: Self.key)
            if fresh { Task { await move.look(); move.take() } }
            return
        }
        NSApp.mainWindow?.makeFirstResponder(nil)
        (self.story, covered) = (story, true)
        work = Task { [weak self] in await self?.follow(lib, story, move, fresh) }
    }
    private func close() {
        saved.set(true, forKey: Self.key)
        FirstGuides.arm(saved)
        if let story, story.facts.auto.ask, Int(story.state.step) == IntroStory.last { saved.set(true, forKey: AutoOffer.key) }
        work?.cancel()
        (work, story, covered) = (nil, nil, false)
    }
    func offers() -> AnyView? { loads ? hooks.offers() : nil }
    private func stems(_ on: Bool) -> IntroStems.Model {
        guard hooks.model() != .absent else { return .absent }
        if saved.bool(forKey: Stems.key) != on { saved.set(on, forKey: Stems.key) }
        return hooks.model()
    }
    private func auto(_ on: Bool) {
        saved.set(true, forKey: AutoOffer.key)
        if saved.bool(forKey: AnalysisSettings.auto) != on { saved.set(on, forKey: AnalysisSettings.auto) }
    }
    func back() -> Bool {
        guard let story, !story.state.over else { return false }
        story.back()
        return true
    }

    func found(_ lib: Library, _ place: TakeOver.Place?) -> IntroFacts.Found {
        if let own = hooks.found?(lib) { return own }
        if !lib.tracks.isEmpty { return .ready }
        guard let place else { return .reading }
        guard place.state == .ready else { return .missing }
        switch FirstNews.shared.phase {
        case .idle, .reading: return .reading
        case .failed: return .failed
        case .ready: return .empty
        }
    }
    private func follow(_ lib: Library, _ story: IntroStory, _ move: TakeOver, _ fresh: Bool) async {
        var pick = [Song](), next = 0, facts = IntroFacts(), stamp = -1, turn = 0
        while !Task.isCancelled {
            if turn == 0 || turn % 8 == 0 && move.found?.library.state != .ready {
                await move.look()
                if fresh { move.take() }
            }
            turn += 1
            if story.state.step > 0, !seen { saved.set(true, forKey: Self.key) }
            let songs = lib.tracks.count
            if songs != stamp, pick.count < 96 {
                let all = lib.tracks.values
                pick = await Task.detached(priority: .userInitiated) { Self.sleeves(all) }.value
                stamp = songs
            }
            facts.songs = songs
            facts.playlists = lib.lists.count { $0.kind == 0 }
            let place = move.found?.library
            facts.found = found(lib, place)
            (facts.title, facts.help) = place.map { $0.state == .ready ? ("", "") : $0.brief } ?? ("", "")
            facts.progress = facts.found == .reading ? hooks.progress?(lib) ?? FirstNews.shared.progress : nil
            facts.settings = move.taken ? (move.found?.lines ?? []).map { ($0.name, $0.text) } : []
            let on = saved.bool(forKey: Stems.key)
            let model = hooks.model()
            let ask = fresh && !story.answered && model != .absent && !on
            facts.stems = IntroStems(on: on && model != .absent, ask: ask, theirs: move.found?.stems == true, model: model)
            facts.assist = hooks.assist()
            let auto = saved.bool(forKey: AnalysisSettings.auto), told = story.facts.auto.told
            facts.auto = IntroAuto(on: auto, ask: model != .absent && fresh && !told && !auto && !saved.bool(forKey: AutoOffer.key) && hooks.auto(), told: told)
            story.rules = Self.rules(lib)
            story.show(facts)
            var added = 0
            while next < pick.count, facts.covers.count < IntroRenderer.layers, added < 4, !Task.isCancelled {
                let song = pick[next]
                next += 1
                guard let art = await TrackArt.load(song.path, song.artwork, width: IntroRenderer.side, override: song.artOverride) else { continue }
                let (cover, wave) = await Task.detached(priority: .userInitiated) { (IntroCover(art), Self.wave(song.anlz, song.duration)) }.value
                facts.covers.append(cover)
                facts.waveforms.append(wave)
                added += 1
            }
            if added == 0 { try? await Task.sleep(for: .milliseconds(250)) }
        }
    }

    nonisolated static func sleeves(_ songs: [Song]) -> [Song] {
        let newest = songs.lazy.filter { !$0.path.isEmpty }.map { ($0, Int($0.id) ?? 0) }.sorted { $0.1 > $1.1 }.prefix(4_000).map(\.0)
        var seen = Set<String>(), out = [Song]()
        let ranked = newest.filter { !$0.anlz.isEmpty } + newest.filter { $0.anlz.isEmpty }
        for song in ranked where seen.insert(song.album.isEmpty ? song.artwork ?? song.id : song.album).inserted { out.append(song) }
        let step = max(out.count / 96, 1)
        return stride(from: 0, to: min(out.count, 96 * step), by: step).map { out[$0] }
    }
    nonisolated static func wave(_ path: String, _ duration: Double) -> [Float] {
        guard !path.isEmpty, duration > 0 else { return [] }
        var bytes = [UInt8](repeating: 0, count: 3_600)
        return introOverall(path, duration, nil, 0, &bytes) > 0 ? bytes.map(Float.init) : []
    }
    static func rules(_ lib: Library) -> [[Double]] {
        let shape = WaveShape(rawValue: UserDefaults.standard.string(forKey: WaveShape.key) ?? "") ?? .standard
        let top = lib.showDecks ? 62 + Double(DeckSizes(lib.visible.count, shape).height) : 61
        return [[0, 60, 9_999, 1], [0, top - 1, 9_999, 1], [212, top, 1, 9_999], [213, top + 54, 9_999, 1]]
    }
    static func ready(_ lib: Library) {
        guard let id = lib.rows.first else { return }
        if lib.selected == nil { lib.selected = id }
        if lib.units.allSatisfy({ $0.id.isEmpty }) { lib.load(id, to: 1) }
    }
    static func afterRead(_ lib: Library) {
        guard !lib.rows.isEmpty, lib.units.allSatisfy({ $0.id.isEmpty }) else { return }
        let rows = lib.rows, tracks = lib.tracks, selection = lib.selection.state
        Task {
            let first = await Task.detached(priority: .userInitiated) {
                rows.first { id in
                    guard let path = tracks[id]?.path, !path.isEmpty, !Deck.clouded(path),
                          let audio = try? AVAudioFile(forReading: URL(fileURLWithPath: path)) else { return false }
                    return audio.length > 0 && audio.processingFormat.sampleRate > 0
                }
            }.value
            guard let id = first, lib.selection.state == selection, lib.rows == rows, lib.units.allSatisfy({ $0.id.isEmpty }) else { return }
            lib.selected = id
            lib.load(id, to: 1)
        }
    }
}

private extension TakeOver.Place {
    var brief: (String, String) {
        switch state {
        case .ready: ("", "")
        case .away: ("Drive not connected", "The Rekordbox library is on \(drive).")
        case .lost: ("Library moved", "Open Rekordbox once.")
        case .old: ("Rekordbox 5 library", "Open once in Rekordbox 6 or 7.")
        case .none: ("No Rekordbox library", "Drop in music files or folders.")
        }
    }
}

struct IntroOver: ViewModifier {
    let lib: Library
    @ObservedObject var gate = IntroGate.shared
    @ObservedObject private var about = AboutGate.shared
    func body(content: Content) -> some View {
        content.disabled(gate.covered).accessibilityHidden(gate.covered || about.hides)
            .overlay { if let story = gate.story { IntroView(story: story, offers: gate.offers()).accessibilityHidden(about.hides) } }
            .onAppear { gate.first(lib) }
            .modifier(AboutOver())
    }
}
