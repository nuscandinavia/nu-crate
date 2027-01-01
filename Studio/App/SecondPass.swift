import SwiftUI
import StudioKit

@MainActor final class SecondPass: ObservableObject {
    enum State: String, Decodable { case unknown, missing, found, old, away, canceled, signedOut = "signedout", ready, key, other }
    static let shared = SecondPass()
    static let paid = "studio.codex.paid"
    static let usage = URL(string: "https://chatgpt.com/settings/usage")!

    @Published private(set) var state = State.unknown
    @Published private(set) var costs = false
    @Published private(set) var signing = false
    private let tool: URL?
    private let pause, calm: Duration
    private let saved: UserDefaults
    private var lifeline: Pipe?
    private var asked = Date.distantPast, next = Date.distantPast
    private var still: ContinuousClock.Instant?
    private var seen = -1, following = false, resting = false

    nonisolated private static let helper = CommandLine.arguments.contains("--preview") ? nil : studioHelper("Kernel/target/release/studio_review")
    init(tool: URL? = helper,
         pause: Duration = .seconds(10), calm: Duration = .seconds(60), saved: UserDefaults = .standard) {
        (self.tool, self.pause, self.calm, self.saved) = (tool, pause, calm, saved)
    }

    var on: Bool { saved.bool(forKey: CodexLink.key) }
    var allowed: Bool { saved.bool(forKey: Self.paid) }
    var installed: Bool { state != .unknown && state != .missing }

    func show(_ state: State, costs: Bool = false, signing: Bool = false) { (self.state, self.costs, self.signing) = (state, costs, signing) }

    @discardableResult func turn(_ on: Bool) -> Bool {
        guard EditReviews.shared.shelve() || !on else { return false }
        saved.set(on, forKey: CodexLink.key)
        next = .distantPast
        if on { Task { await check() } } else {
            lifeline?.close()
            EditReviews.shared.cancel()
            NoteTalk.shared.stop()
            saved.removeObject(forKey: Self.paid)
        }
        return true
    }

    func again() {
        next = .distantPast
    }

    func allow() {
        saved.set(true, forKey: Self.paid)
        next = .distantPast
        objectWillChange.send()
    }

    func look(after pause: TimeInterval = 60) async {
        if on, state != .missing { return await check(after: pause) }
        guard !signing, Date().timeIntervalSince(asked) >= pause || state == .unknown else { return }
        await ask(["second", "look"])
    }

    func check(after pause: TimeInterval = 0) async {
        guard !signing, Date().timeIntervalSince(asked) >= pause else { return }
        await ask(["second", "state"])
    }

    func sign() {
        guard !signing, let tool else { return }
        let input = Pipe.sealed
        (lifeline, signing) = (input, true)
        Task {
            try? await ReviewTool.lines(tool, ["connect"], input) { _ in }
            (lifeline, signing) = (nil, false)
            next = .distantPast
            await check()
        }
    }
    func cancel() { lifeline?.close() }

    private struct Answer: Decodable {
        let state: State
        let costs: Bool?
        let told: CodexPlan?
    }

    private func ask(_ words: [String]) async {
        guard let tool else { return }
        asked = Date()
        let input = Pipe.sealed
        try? await ReviewTool.lines(tool, words, input) { [weak self] line in
            let answer = try JSONDecoder().decode(Answer.self, from: line)
            self?.take(answer.state, answer.costs)
            if answer.costs != nil || words.last == "state" { CodexMeter.shared.take(answer.told, absent: answer.told == nil) }
        }
        input.close()
    }

    private func take(_ found: State, _ costs: Bool?) {
        guard found != .away && found != .canceled else { return }
        if state != found { state = found }
        if let costs, self.costs != costs { self.costs = costs }
    }

    private struct Request: Encodable {
        struct Parts: Encodable { let grid, hot, memory, key: Bool }
        let profile: String
        let parts: Parts
        let paid, pending: Bool
        let loaded, recent: [String]
        let range: [Int]
        let level: String
    }
    struct Change: Decodable {
        struct Was: Decodable {
            let bpm, first: Double, hot: [String: Double], memory: [Double], key: String
            func fits(_ song: Song) -> Bool {
                func near(_ a: Double, _ b: Double) -> Bool { abs(a - b) < 1e-6 }
                return near(bpm, song.bpm) && near(first, song.first) && hot.count == song.hot.count && memory.count == song.memory.count
                    && hot.allSatisfy { slot, at in song.hot[slot].map { near($0, at) } == true } && zip(memory, song.memory).allSatisfy(near)
            }
        }
        let mark, id, uuid: String
        let was: Was
        let plan: CuePlan?
        let parts: AnalysisParts
        let personal: [String]
        let key, genre: String?
        let pending: Bool
    }
    private struct Event: Decodable {
        let event: String
        let state: String?
        let next: Double?
        let told: CodexPlan?
    }
    private struct Taken: Encodable { let taken: [String] }

    func follow(_ lib: Library) async {
        guard tool != nil, !following else { return }
        following = true
        defer { following = false }
        while !Task.isCancelled {
            do { try await Task.sleep(for: pause) } catch { return }
            if free(lib), wanted(lib) { await pass(lib) }
        }
    }

    private func free(_ lib: Library) -> Bool {
        let now = ContinuousClock.now
        guard !lib.units.contains(where: \.playing) else { still = nil; return false }
        let since = still ?? now
        still = since
        return now - since >= calm && !Analyses.shared.running && !AddedScans.shared.running && !Publishing.shared.phase.busy && !Publishing.shared.settling
    }

    private func wanted(_ lib: Library) -> Bool {
        on && CodexAsk.saved != .manual && AnalysisSettings.on(AnalysisSettings.enabled) && (Date() >= next || !resting && seen != lib.history.count)
    }

    func pass(_ lib: Library) async {
        guard let tool, lifeline == nil, let profile = CueProfile.current else { return }
        let parts = AnalysisParts.chosen, level = CodexAsk.saved
        let request = Request(profile: profile.file.path, parts: .init(grid: parts.grid, hot: parts.hot, memory: parts.memory, key: AnalysisSettings.on(AnalysisSettings.key)),
                              paid: allowed, pending: !AnalysisSettings.on(AnalysisSettings.ask), loaded: lib.units.map(\.id).filter { !$0.isEmpty },
                              recent: lib.entries.prefix(500).map(\.track), range: TempoRange.pair, level: level.rawValue)
        guard let line = try? JSONEncoder().encode(request) else { return }
        let input = Pipe.sealed, writer = input.fileHandleForWriting
        _ = fcntl(writer.fileDescriptor, F_SETNOSIGPIPE, 1)
        (lifeline, seen, next, resting) = (input, lib.history.count, Date().addingTimeInterval(1800), true)
        try? writer.write(contentsOf: line + [10])
        let guardian = Task { [weak self, weak lib] in
            while !Task.isCancelled {
                try? await Task.sleep(for: .milliseconds(300))
                guard let self, let lib, on, CodexAsk.saved == level, !lib.units.contains(where: \.playing) else { return input.close() }
            }
        }
        var found = [Change]()
        try? await ReviewTool.lines(tool, ["second", "run"], input) { [weak self, weak lib] data in
            guard let self, let event = try? JSONDecoder().decode(Event.self, from: data) else { return }
            if event.event == "change", let change = try? JSONDecoder().decode(Change.self, from: data) { found.append(change) }
            if let told = event.told { CodexMeter.shared.take(told) }
            guard event.event == "done" else { return }
            next = CodexAsk.saved == level ? Date().addingTimeInterval(event.next ?? 1800) : .distantPast
            resting = event.state != "idle"
            if let state = event.state.flatMap(State.init) { take(state, state == .key ? true : nil) } else if event.state == "signin" { take(.signedOut, nil) }
            if let lib, on, !lib.units.contains(where: \.playing) {
                let marks = apply(found, lib)
                if !marks.isEmpty, let line = try? JSONEncoder().encode(Taken(taken: marks)) { try? writer.write(contentsOf: line + [10]) }
                seen = lib.history.count
            }
            input.close()
        }
        guardian.cancel()
        input.close()
        lifeline = nil
    }

    func apply(_ changes: [Change], _ lib: Library) -> [String] {
        let now = Date()
        var marks = [String](), songs = [[Revision]](), used = [String](), cues = false
        for change in changes {
            guard let song = lib.tracks[change.id], song.uuid == change.uuid, !song.guarded else { marks.append(change.mark); continue }
            guard !lib.units.contains(where: { $0.id == song.id && $0.playing }) else { continue }
            var list = [Revision](), last = song
            func step(_ action: String, _ update: (inout Song) -> Void) {
                var next = last
                update(&next)
                if next != last { list.append(Revision(date: now, action: action, original: last, proposed: next)) }
                last = next
            }
            if let plan = change.plan, change.was.fits(song), song.manualColors?.isEmpty != false, (plan.memory + plan.hot.values).allSatisfy({ $0 >= 0 && $0 < song.reach }) {
                step("Analyze") { $0 = Analyses.shared.proposal(plan, change.parts, change.personal, for: song) }
                cues = cues || !list.isEmpty
                if change.pending { used.append(song.id) }
            }
            if let key = change.key, song.key == change.was.key { step(FoundKey.action) { $0.key = key } }
            if let genre = change.genre, song.genre.isEmpty { step("Genre analyzed") { $0.genre = genre } }
            marks.append(change.mark)
            if !list.isEmpty { songs.append(list) }
        }
        guard lib.improve(songs) else { return [] }
        if !used.isEmpty { Analyses.shared.discard(used) }
        if let first = songs.first?.last?.proposed {
            lib.hint("\(cues ? "New cues" : "New key or genre") on \(songs.count == 1 ? first.title : trackCount(songs.count)). ⌘Z undoes it.")
        }
        return marks
    }
}

private extension Pipe {
    func close() { try? fileHandleForWriting.close() }
}
