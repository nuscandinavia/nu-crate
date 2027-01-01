import Combine
import Foundation

@_silgen_name("nu_resume_open")
private func resumeOpen(_ input: UnsafePointer<UInt8>?, _ length: Int, _ size: UnsafeMutablePointer<Int>) -> UnsafeMutablePointer<UInt8>?
@_silgen_name("nu_resume_save")
private func resumeSave(_ path: UnsafePointer<UInt8>?, _ count: Int, _ input: UnsafePointer<UInt8>?, _ length: Int) -> Bool

struct DeckState: Codable, Equatable {
    let id: String
    let seconds, bpm, at, cue, rate, shift: Double
    let keyLock, keySynced, formants, quantize: Bool
    let beats: Double
    let loop: [Double]?
    let master, synced, follows: Bool
    let trim, high, mid, low, filter, volume: Double
    let phones: Bool

    @MainActor init(_ deck: Deck) {
        (id, seconds, bpm) = (deck.id, deck.duration, deck.bpm)
        (at, cue) = (deck.held == nil ? deck.bounded(deck.current()) : deck.cueTimes.value, deck.cueTimes.value)
        (rate, shift) = (deck.rate, deck.keyShift)
        (keyLock, keySynced, formants, quantize) = (deck.keyLock, deck.keySynced, deck.formants, deck.quantize)
        beats = deck.loopBeats
        loop = deck.runningLoop.map { [$0.at, $0.end, $0.beats] }
        (master, synced, follows) = (deck.isMaster, deck.synced, deck.autoSync)
        (trim, high, mid, low) = (deck.trim, deck.eq.high, deck.eq.mid, deck.eq.low)
        (filter, volume) = (deck.filter, deck.volume)
        phones = Headphones.shared.cued.contains(deck.number)
    }
}

extension Deck {
    fileprivate func fits(_ state: DeckState) -> Bool { loaded && error == nil && abs(duration - state.seconds) < 0.5 }

    fileprivate func mix(_ state: DeckState) {
        let bands = StudioEQ(high: state.high, mid: state.mid, low: state.low)
        if trim != state.trim { trim = state.trim }
        if eq != bands { eq = bands }
        if filter != state.filter { filter = state.filter }
        if volume != state.volume { volume = state.volume }
        if Headphones.shared.cued.contains(number) != state.phones { Headphones.shared.toggle(number) }
    }
    fileprivate func resume(_ state: DeckState) {
        if keyLock != state.keyLock { toggleKeyLock() }
        if formants != state.formants { setFormants(state.formants) }
        if quantize != state.quantize { toggleQuantize() }
        setTempo(state.rate)
        if state.beats != loopBeats { resizeLoop(state.beats / loopBeats) }
        if let loop = state.loop, loop.count == 3, !missingMap, abs(bpm - state.bpm) < 0.001,
           !varies || loop[2] <= 0 || abs(after(loop[0], loop[2]) - loop[1]) <= 0.002 {
            let mark = CueLoops.Mark(at: loop[0], end: loop[1], beats: loop[2])
            enter((Self.letters.first { self.loop(of: .pad($0))?.matches(mark) == true }.map { .pad($0) }, mark))
        }
        cueTimes.send(bounded(state.cue))
        player?.pin(cuePoints)
        seek(state.at)
    }
}

@MainActor final class Resume {
    struct Found: Decodable {
        let ids: [String]
        let crossfader: Double
        let decks: [DeckState?]
    }
    private struct Saved: Encodable {
        let at, crossfader: Double
        let decks: [DeckState]
    }
    nonisolated static let file = "resume.json"
    static var pace = (playing: 4.0, still: 1.5)
    private let path: String
    private unowned let lib: Library
    private let queue = DispatchQueue(label: "local.nu.studio.resume", qos: .utility)
    private var watches = Set<AnyCancellable>()
    private var last: (crossfader: Double, decks: [DeckState])
    private var signs: [String]
    private var looking = false, job: DispatchWorkItem?

    static func open(_ data: URL, _ loaded: [String]?) -> Found? {
        var ask: [String: Any] = ["path": data.appendingPathComponent(file).path, "now": Date().timeIntervalSince1970]
        ask["loaded"] = loaded
        guard let input = try? JSONSerialization.data(withJSONObject: ask),
              let found = input.withUnsafeBytes({ bytes in kernelAnswer { resumeOpen(bytes.bindMemory(to: UInt8.self).baseAddress, bytes.count, $0) } }) else { return nil }
        return try? JSONDecoder().decode(Found.self, from: found)
    }

    static func bring(_ found: Found, to decks: [Deck]) {
        let known = zip(decks, found.decks).compactMap { deck, state in state.flatMap { $0.id == deck.id ? (deck: deck, state: $0) : nil } }
        guard !known.isEmpty else { return }
        for (deck, state) in known { deck.mix(state) }
        let back = known.filter { $0.deck.fits($0.state) }
        for (deck, state) in back {
            deck.resume(state)
            deck.autoSync = false
        }
        for deck in decks { deck.connect(decks) }
        decks[0].setCrossfader(found.crossfader)
        if let master = back.first(where: \.state.master)?.deck {
            master.setMaster()
            for (deck, state) in back where state.synced && deck !== master {
                deck.sync(to: master)
                guard abs(deck.rate - state.rate) > 0.0005 else { continue }
                if deck.synced { deck.toggleSync() }
                deck.setTempo(state.rate)
            }
        }
        for (deck, state) in back {
            if deck.autoSync != state.follows { deck.autoSync = state.follows }
            if deck.keyShift != state.shift { deck.tune(state.shift) }
            if deck.keySynced != state.keySynced { deck.keySynced = state.keySynced }
        }
    }

    init(_ lib: Library) {
        self.lib = lib
        path = lib.data.appendingPathComponent(Self.file).path
        last = (lib.units[0].crossfader, lib.visible.map(DeckState.init))
        signs = Self.signs(lib)
        for deck in lib.units {
            deck.objectWillChange.sink { [weak self] _ in self?.stir() }.store(in: &watches)
            deck.cueTimes.dropFirst().sink { [weak self] _ in self?.stir() }.store(in: &watches)
            deck.clock.times.dropFirst().sink { [weak self, weak deck] _ in if deck?.moving == false { self?.stir() } }.store(in: &watches)
        }
        Headphones.shared.$cued.dropFirst().sink { [weak self] _ in self?.stir() }.store(in: &watches)
    }
    deinit { job?.cancel() }

    private static func signs(_ lib: Library) -> [String] { lib.visible.map { $0.playing ? $0.id + " plays" : $0.id } }

    func stir() {
        guard !looking else { return }
        looking = true
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            looking = false
            let now = Self.signs(lib)
            if now != signs { save() } else if job == nil { wait(Self.pace.still) }
        }
    }
    private func wait(_ seconds: Double) {
        let next = DispatchWorkItem { [weak self] in self?.save() }
        job = next
        DispatchQueue.main.asyncAfter(deadline: .now() + seconds, execute: next)
    }
    private func save(_ always: Bool = false) {
        job?.cancel()
        job = nil
        let decks = lib.visible.map(DeckState.init), crossfader = lib.units[0].crossfader
        signs = Self.signs(lib)
        if always || last.decks != decks || last.crossfader != crossfader {
            last = (crossfader, decks)
            let saved = Saved(at: Date().timeIntervalSince1970, crossfader: crossfader, decks: decks), path = path
            queue.async {
                var path = path
                guard let data = try? JSONEncoder().encode(saved) else { return }
                _ = path.withUTF8 { path in data.withUnsafeBytes { resumeSave(path.baseAddress, path.count, $0.bindMemory(to: UInt8.self).baseAddress, $0.count) } }
            }
        }
        if lib.visible.contains(where: \.playing) { wait(Self.pace.playing) }
    }
    func finish() {
        save(true)
        job?.cancel()
        queue.sync {}
    }
}
