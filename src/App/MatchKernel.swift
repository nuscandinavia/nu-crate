import Combine
import Foundation

@_silgen_name("nu_studio_sets_read")
private func studioSetsRead(_ history: UnsafePointer<CChar>, _ log: UnsafePointer<CChar>, _ out: UnsafeMutablePointer<UInt8>?, _ capacity: Int) -> Int
@_silgen_name("nu_studio_sets_add")
private func studioSetsAdd(_ log: UnsafePointer<CChar>, _ seconds: Double, _ id: UnsafePointer<CChar>) -> Bool
@_silgen_name("nu_resume_plays")
private func resumePlays(_ path: UnsafePointer<UInt8>?, _ count: Int, _ now: Double, _ size: UnsafeMutablePointer<Int>) -> UnsafeMutablePointer<UInt8>?

private struct PlayClock {
    var elapsed = 0.0, since = 0.0
}
@_silgen_name("nu_play_clock")
private func playClock(_ clock: UnsafeMutablePointer<PlayClock>, _ now: Double, _ playing: Bool, _ gain: Double, _ faderOnly: Bool, _ delay: Double) -> Double

struct PlayRule: Equatable {
    static let delay = "studio.playDelay", fader = "studio.playFaderOnly", standard = 20
    static let range = 1...60
    let seconds: Int, faderOnly: Bool
    static var saved: Self {
        let values = UserDefaults.standard, seconds = values.integer(forKey: delay)
        return Self(seconds: range.contains(seconds) ? seconds : standard, faderOnly: values.object(forKey: fader) as? Bool ?? true)
    }
}

@MainActor final class PlayTiming {
    private struct Start {
        let id: String, at: Double
    }
    private final class Run {
        let id: String
        var clock = PlayClock()
        var start: Start?, partner: Start?
        var counted = false
        init(_ id: String) { self.id = id }
    }
    private weak var lib: Library?
    private let sets: EarlierSets
    private var rules = PlayRule.saved
    private var runs = [Int: Run]()
    private var next: DispatchWorkItem?
    private var watches = Set<AnyCancellable>()

    init(_ library: Library, sets: EarlierSets) {
        (lib, self.sets) = (library, sets)
        for deck in library.units {
            Publishers.CombineLatest3(deck.$playing, deck.$held, deck.inMix)
                .receive(on: RunLoop.main).sink { [weak self] _ in self?.update() }.store(in: &watches)
        }
        NotificationCenter.default.publisher(for: UserDefaults.didChangeNotification)
            .receive(on: RunLoop.main).map { _ in PlayRule.saved }.removeDuplicates()
            .sink { [weak self] rule in
                guard let self, self.rules != rule else { return }
                self.rules = rule
                self.update()
            }.store(in: &watches)
    }

    func clear(_ number: Int) { runs[number] = nil }
    func reset() { runs.removeAll(); update() }

    private func update() {
        next?.cancel()
        next = nil
        guard let lib else { return }
        let now = ProcessInfo.processInfo.systemUptime
        var wait = Double.infinity
        for deck in lib.units {
            let n = deck.number, id = deck.id
            guard deck.loaded, deck.playing, deck.held == nil else { clear(n); continue }
            if runs[n]?.id != id { runs[n] = Run(id) }
            guard let run = runs[n] else { continue }
            let left = playClock(&run.clock, now, true, deck.mixGain, rules.faderOnly, Double(rules.seconds))
            if run.clock.since > 0, run.start == nil { run.start = Start(id: id, at: Date().timeIntervalSince1970) }
            if !run.counted {
                if left == 0 {
                    run.counted = true
                    lib.markPlayed(id)
                } else if left > 0 { wait = min(wait, left) }
            }
        }
        if sets.saves {
            let active = runs.values.filter { $0.clock.since > 0 }
            let mixed = active.filter(\.counted).compactMap(\.start).sorted { $0.at < $1.at }
            for run in active {
                if let other = mixed.first(where: { $0.id != run.id }) { run.partner = other }
            }
            let pairs = runs.values.flatMap { run -> [Start] in
                guard run.counted, let start = run.start, let other = run.partner else { return [] }
                run.partner = nil
                return [other, start]
            }
            for song in pairs.sorted(by: { $0.at < $1.at }) { sets.add(song.id, song.at) }
        }
        if wait.isFinite {
            let job = DispatchWorkItem { [weak self] in self?.update() }
            next = job
            DispatchQueue.main.asyncAfter(deadline: .now() + max(0.001, wait), execute: job)
        }
    }
}

@MainActor final class EarlierSets: ObservableObject {
    static let shared = EarlierSets()
    @Published private(set) var sets = [[String]]()
    private(set) var folder: URL?
    private var log: URL?
    var saves: Bool { log != nil }
    private var recent = [String](), latest = 0.0

    func open(_ folder: URL, saves: Bool) {
        self.folder = folder
        log = saves ? folder.appendingPathComponent("plays.log") : nil
        (recent, latest) = ([], 0)
        if let log {
            DispatchQueue.global(qos: .utility).async {
                let found = Self.running(log)
                DispatchQueue.main.async { if let found, self.log == log, self.recent.isEmpty { (self.recent, self.latest) = (found.ids, found.last) } }
            }
        }
        reload()
    }
    nonisolated static func running(_ log: URL) -> (ids: [String], last: Double)? {
        struct Tail: Decodable {
            let ids: [String], last: Double
            init(from decoder: Decoder) throws {
                var row = try decoder.unkeyedContainer()
                (ids, last) = (try row.decode([String].self), try row.decode(Double.self))
            }
        }
        var path = log.path
        guard let found = kernelAnswer({ size in path.withUTF8 { resumePlays($0.baseAddress, $0.count, Date().timeIntervalSince1970, size) } }) else { return nil }
        return (try? JSONDecoder().decode(Tail.self, from: found)).map { ($0.ids, $0.last) }
    }
    func reload() {
        guard let folder else { return }
        let history = folder.appendingPathComponent("sets.json"), plays = folder.appendingPathComponent("plays.log")
        DispatchQueue.global(qos: .utility).async {
            let found = Self.read(history, plays)
            DispatchQueue.main.async { self.sets = found }
        }
    }
    nonisolated static func read(_ history: URL, _ log: URL) -> [[String]] {
        var bytes = [UInt8](repeating: 0, count: 1 << 18)
        var need = studioSetsRead(history.path, log.path, &bytes, bytes.count)
        if need > bytes.count {
            bytes = [UInt8](repeating: 0, count: need)
            need = min(need, studioSetsRead(history.path, log.path, &bytes, bytes.count))
        }
        return bytes.prefix(need).split(separator: 10).map { $0.split(separator: 9).map { String(decoding: $0, as: UTF8.self) } }
    }
    fileprivate func add(_ id: String, _ start: Double) {
        guard let log, !recent.contains(id) else { return }
        let now = Date().timeIntervalSince1970
        let at = min(now, max(latest, now - 3600, start))
        if studioSetsAdd(log.path, at, id) {
            recent = recent.suffix(7) + [id]
            latest = at
        }
    }
}

@MainActor final class MatchFocus: ObservableObject {
    static let shared = MatchFocus()
    @Published var track: String?
}

@MainActor final class MatchModel: ObservableObject {
    struct Reference: Equatable {
        let deck: Int
        let master: Bool
        let id, title, artist, key, path: String
        let artwork, artOverride: String?
        let bpm: Double
    }
    struct Result: Equatable {
        var reference: Reference?
        var energy: Int?
        var rows = [TrackMatch]()
        var known = 0
        var pool: MatchPool?
        var edits = 0
        var ids: [String] { rows.compactMap(id) }
        func id(_ row: TrackMatch) -> String? { pool?.ids[Int(row.index)] }
        static func == (a: Self, b: Self) -> Bool { a.pool === b.pool && a.reference == b.reference && a.energy == b.energy && a.edits == b.edits && a.known == b.known && a.rows == b.rows }
    }
    private struct Question: Equatable {
        let reference: Reference
        let free, synced: Bool
        let heard: Int
    }

    @Published private(set) var result = Result()
    @Published private(set) var ready = false
    private(set) static var rankings = 0
    private(set) var deck = 0
    private var open = false
    private let lib: Library
    private let changes = PassthroughSubject<Void, Never>()
    private var watches = Set<AnyCancellable>()
    private var pool: MatchPool?
    private var source: (edits: Int, sets: Int, refresh: Int, tracks: Int, stamp: Date?)?
    private var making = 0
    private var asked: Question?
    private var next: (rows: [TrackMatch], known: Int)?
    private var settling: DispatchWorkItem?
    private var moved = Date.distantPast, spot = 0.0, away = false, over = false
    private let rest: Double

    init(_ lib: Library, rest: Double = 0.6) {
        self.lib = lib
        self.rest = rest
        func watch<P: Publisher>(_ values: P) where P.Failure == Never {
            values.map { _ in () }.sink { [changes] in changes.send() }.store(in: &watches)
        }
        for deck in lib.units {
            watch(deck.$isMaster)
            watch(deck.$rate)
            watch(deck.$keyLock)
            watch(deck.$keyShift)
            watch(deck.$keySynced)
            watch(deck.$revision)
        }
        watch(MatchFocus.shared.$track)
        watch(lib.$count)
        watch(lib.$history)
        watch(lib.$played)
        watch(lib.$refresh)
        watch(EarlierSets.shared.$sets)
        watch(SoundProfiles.shared.$turn)
        changes.receive(on: RunLoop.main).throttle(for: .milliseconds(80), scheduler: RunLoop.main, latest: true)
            .sink { [weak self] in self?.refresh() }.store(in: &watches)
    }

    func follow(_ number: Int) {
        deck = number
        moved = .distantPast
        open = true
        refresh()
    }

    func close() {
        open = false
        making += 1
        settling?.cancel()
        (pool, source, asked, next, settling) = (nil, nil, nil, nil, nil)
        result = Result()
        ready = false
    }

    var reference: Reference? {
        let loaded = lib.visible.filter(\.loaded), focus = MatchFocus.shared.track, focused = loaded.first { $0.id == focus }
        if focused == nil, let song = focus.flatMap({ lib.tracks[$0] }) {
            return Reference(deck: 0, master: false, id: song.id, title: song.title, artist: song.artist, key: CueKernel.camelot(song.key) ?? "",
                             path: song.path, artwork: song.artwork, artOverride: song.artOverride, bpm: song.tempo)
        }
        guard let deck = focused ?? loaded.first(where: { deck == 0 ? $0.isMaster : $0.number == deck })
                ?? loaded.first(where: \.isMaster) ?? loaded.first else { return nil }
        return Reference(deck: deck.number, master: deck.isMaster, id: deck.id, title: deck.title, artist: deck.artist,
                         key: CueKernel.camelot(deck.key, shift: deck.semitones) ?? "", path: deck.path,
                         artwork: deck.artwork, artOverride: deck.artOverride, bpm: (deck.bpm * deck.rate * 100).rounded() / 100)
    }

    private func gather() {
        let file = SoundProfiles.shared.file
        let stamp = file.flatMap { try? FileManager.default.attributesOfItem(atPath: $0.path)[.modificationDate] as? Date }
        let now = (edits: lib.history.count, sets: EarlierSets.shared.sets.count, refresh: lib.refresh.count, tracks: lib.allIDs.count, stamp: stamp)
        if let source, source.sets == now.sets, source.refresh == now.refresh, source.tracks == now.tracks,
           source.stamp == now.stamp, source.edits <= now.edits {
            guard let pool, source.edits < now.edits else { return }
            pool.update(Set(lib.history[source.edits...].map(\.proposed.id)).compactMap { lib.tracks[$0] }, lib.tagText)
            self.source = now
            asked = nil
            return
        }
        source = now
        making += 1
        let turn = making, ids = lib.allIDs, tracks = lib.tracks, facts = lib.catalog.facts, texts = lib.mytags.texts, sets = EarlierSets.shared.sets
        DispatchQueue.global(qos: .userInitiated).async { [weak self] in
            let made = MatchPool(ids, tracks, sets: sets, file: file) { texts[$0] ?? facts[$0]?.tags }
            DispatchQueue.main.async {
                guard let self, self.making == turn else { return }
                self.pool = made
                self.asked = nil
                if let made, made.covered < made.ids.count { SoundProfiles.shared.fill() }
                self.refresh()
            }
        }
    }

    func refresh() {
        guard open else { return }
        gather()
        guard let pool else { return }
        guard let now = reference else {
            (asked, next) = (nil, nil)
            return show(Result(pool: pool))
        }
        let target = lib.units[target(from: now.deck) - 1], heard = lib.playedSet
        let question = Question(reference: now, free: !target.keyLock, synced: target.keySynced, heard: heard.count)
        if question == asked { return }
        let same = now.id == result.reference?.id && !result.rows.isEmpty
        if !same, result.reference != nil, -moved.timeIntervalSinceNow < rest * 2 { return settle(after: rest * 2) }
        asked = question
        Self.rankings += 1
        let found = pool.rank(id: now.id, bpm: now.bpm, key: now.key, free: question.free, synced: question.synced, heard: heard)
        var value = Result(reference: now, energy: pool.energy(now.id), rows: found.rows, known: found.known, pool: pool, edits: source?.edits ?? 0)
        if same, value.known != result.known || value.rows != result.rows {
            (value.rows, value.known) = pool.arrange(found.rows, like: result)
            next = found
            settle(after: rest)
        } else { next = nil }
        show(value)
    }

    private func show(_ value: Result) {
        if value != result { result = value }
        if !ready { ready = true }
    }

    private func settle(after delay: Double) {
        settling?.cancel()
        let job = DispatchWorkItem { [weak self] in self?.settle() }
        settling = job
        DispatchQueue.main.asyncAfter(deadline: .now() + delay, execute: job)
    }

    private func settle() {
        settling = nil
        if asked == nil || reference?.id != result.reference?.id { return refresh() }
        guard let next, !away, !over else { return }
        self.next = nil
        var value = result
        (value.rows, value.known) = next
        show(value)
    }

    func scrolled(to top: Double) {
        if top > 1, abs(top - spot) > 0.5 { moved = Date() }
        spot = top
        away = top > 8
        if !away, next != nil { settle(after: rest) }
    }

    func hovers(_ inside: Bool) {
        over = inside
        if inside { moved = Date() } else if next != nil { settle(after: rest) }
    }

    func target(from deck: Int) -> Int {
        guard deck > 0 else { return lib.visible.first { !$0.playing }?.number ?? 1 }
        let across = deck.isMultiple(of: 2) ? deck - 1 : deck + 1
        let order = [across, across > 2 ? across - 2 : across + 2, deck > 2 ? deck - 2 : deck + 2].filter { $0 <= lib.count }
        return order.first { !lib.units[$0 - 1].playing } ?? across
    }
}
