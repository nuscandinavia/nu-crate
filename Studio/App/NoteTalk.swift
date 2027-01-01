import Foundation
import StudioKit

@_silgen_name("nu_studio_correction")
private func correctionAsk(_ input: UnsafePointer<UInt8>?, _ length: Int, _ size: UnsafeMutablePointer<Int>) -> UnsafeMutablePointer<UInt8>?

typealias NoteStep = EditReviewReport.Step

struct NoteCorrection: Decodable {
    struct Track: Encodable { let bpm, first: Double; let key, genre: String; let hot: [String: Double]; let protected, changing: Bool }
    struct Sound: Encodable { let tempo, loops, key: Bool }
    private struct Ask: Encodable { let steps: [NoteStep]; let track: Track; let grid: [Double]?; let sound: Sound }

    let now, later: [NoteStep]
    let line: String?

    @MainActor static func judge(_ steps: [NoteStep], _ song: Song, _ decks: [Deck], grid: [Double]? = nil) -> NoteCorrection? {
        let track = Track(bpm: song.bpm, first: song.first, key: song.key, genre: song.genre, hot: song.hot, protected: song.protected, changing: song.changing)
        let sound = Sound(tempo: decks.contains(where: \.tempoHeard), loops: decks.contains { $0.playing && $0.loopRange != nil }, key: decks.contains(where: \.keyHeard))
        guard let input = try? JSONEncoder().encode(Ask(steps: steps, track: track, grid: grid, sound: sound)),
              let found = input.withUnsafeBytes({ bytes in kernelAnswer { correctionAsk(bytes.bindMemory(to: UInt8.self).baseAddress, bytes.count, $0) } }) else { return nil }
        return try? JSONDecoder().decode(NoteCorrection.self, from: found)
    }
}

@MainActor final class NoteTalk: ObservableObject {
    static var shared = NoteTalk()

    private struct Answer: Decodable { let id, uuid, reply: String; let steps: [NoteStep]; let grid: [Double] }
    private struct Told: Decodable { let stage: String; let answers: [Answer]; let issue: EditReviewReport.Issue? }
    private final class Round {
        let ids: Set<String>, input = Pipe.sealed
        var asking = false, dropped = false
        init(_ ids: Set<String>) { self.ids = ids }
        func drop() {
            dropped = true
            try? input.fileHandleForWriting.close()
        }
    }

    @Published private var rounds = [Round]()
    @Published private var issues = [String: String]()
    private let tool: URL?
    private let queue: ReviewQueue
    private var watching = false

    init(tool: URL? = CommandLine.arguments.contains("--preview") ? nil : studioHelper("Kernel/target/release/studio_review"), queue: ReviewQueue? = nil) {
        (self.tool, self.queue) = (tool, queue ?? .shared)
    }

    var busy: Bool { !rounds.isEmpty }
    func asking(_ id: String) -> Bool { rounds.contains { $0.asking && $0.ids.contains(id) } }
    func issue(_ id: String) -> String? { issues[id] }

    func send(_ ids: [String], in lib: Library) {
        queue.withdraw(in: lib)
        tidy()
        guard CodexLink.on, tool != nil else { return }
        var open = Set(ids.filter { queue.open($0) && lib.tracks[$0]?.protected == false })
        guard !open.isEmpty else { return }
        for round in rounds where !round.ids.isDisjoint(with: open) {
            open.formUnion(round.ids.filter(queue.open))
            round.drop()
        }
        rounds.removeAll(where: \.dropped)
        ask(open, in: lib)
    }
    func wake(in lib: Library) {
        watch(lib)
        send(queue.waiting.filter { id in issues[id] == nil && !rounds.contains { $0.ids.contains(id) } }, in: lib)
    }
    func tidy() {
        for round in rounds where !round.ids.contains(where: queue.open) { round.drop() }
        if rounds.contains(where: \.dropped) { rounds.removeAll(where: \.dropped) }
        let gone = issues.keys.filter { !queue.open($0) }
        if !gone.isEmpty { gone.forEach { issues[$0] = nil } }
    }
    func stop() {
        guard busy else { return }
        rounds.forEach { $0.drop() }
        rounds = []
    }

    private func ask(_ ids: Set<String>, in lib: Library) {
        guard let tool else { return }
        let round = Round(ids)
        rounds.append(round)
        ids.forEach { issues[$0] = nil }
        var words = ["note", ids.sorted().joined(separator: ","), CueProfile.current?.file.path ?? ""]
        words.append(SecondPass.shared.allowed ? "paid" : "")
        Task { [weak lib] in
            var issue: EditReviewReport.Issue?
            do {
                try await ReviewTool.lines(tool, words, round.input) { [weak self] line in
                    let told = try JSONDecoder().decode(Told.self, from: line)
                    guard let self, let lib, !round.dropped else { return }
                    issue = told.issue
                    if round.asking != (told.stage == "astra") {
                        round.asking = told.stage == "astra"
                        objectWillChange.send()
                    }
                    take(told.answers, in: lib)
                }
            } catch { issue = EditReviewReport.Issue(kind: "tool", text: "The review could not finish. Your note is saved. Retry.") }
            guard !round.dropped else { return }
            rounds.removeAll { $0 === round }
            for id in ids where queue.open(id) { issues[id] = issue?.text ?? "Codex left a note unanswered. Retry sends it again." }
            if issue?.kind == "signin" { await CodexLink.shared.refresh() }
        }
    }

    private func take(_ answers: [Answer], in lib: Library) {
        var changed = [Song]()
        for answer in answers {
            guard let item = queue.letter(answer.id), queue.open(answer.id), item.uuid == answer.uuid, let song = lib.tracks[answer.id], song.uuid == answer.uuid,
                  let told = NoteCorrection.judge(answer.steps, song, lib.units.filter { $0.id == song.id }, grid: answer.grid) else { continue }
            let list = lib.corrections(told.now, of: song), newer = Set(answer.steps.map(\.action))
            let later = (item.later ?? []).filter { !newer.contains($0.action) } + told.later
            guard queue.close(answer.id, answer.reply, done: list.first?.date, later: later, told: told.line, in: lib) else { return }
            if lib.land(list) { changed.append(song) }
        }
        if let first = changed.first { lib.hint("\(changed.count == 1 ? first.title : trackCount(changed.count)) changed as you wrote. ⌘Z undoes it.") }
        watch(lib)
    }
    private func watch(_ lib: Library) {
        guard !watching, queue.items.contains(where: { $0.later != nil }) else { return }
        watching = true
        Task { [weak self, weak lib] in
            while let self, let lib, settle(lib) { try? await Task.sleep(for: .milliseconds(400)) }
            self?.watching = false
        }
    }
    private func settle(_ lib: Library) -> Bool {
        for item in queue.items {
            guard let later = item.later, item.reply != nil else { continue }
            guard let song = lib.tracks[item.id], song.uuid == item.uuid, let told = NoteCorrection.judge(later, song, lib.units.filter { $0.id == item.id }) else {
                _ = queue.settle(item.id, done: nil, later: [], told: nil, in: lib)
                continue
            }
            guard told.later != later else { continue }
            let list = lib.corrections(told.now, of: song)
            guard queue.settle(item.id, done: list.first?.date, later: told.later, told: told.line, in: lib) else { return false }
            lib.land(list)
        }
        return queue.items.contains { $0.later != nil }
    }
    func undone(_ step: [Revision]) -> Bool { queue.undone(Set(step.map(\.date.timeIntervalSinceReferenceDate))) }
}

extension Library {
    func corrections(_ steps: [NoteStep], of start: Song) -> [Revision] {
        let date = Date()
        var song = start, list = [Revision](), set = settled(start.id)
        for step in steps {
            let next = switch step.action {
            case "Change BPM": step.at.flatMap { bpm in revision(of: song, date) { $0.bpm = bpm } }
            case "Key": step.text.flatMap { key in revision(of: song, date) { $0.key = key } }
            case "Genre": step.text.flatMap { genre in revision(of: song, date) { TrackPalette.setGenre(genre, on: &$0) } }
            default: moved(song, step, set).map { Revision(date: date, action: step.action, original: song, proposed: $0) }
            }
            guard let next, next.proposed != song else { continue }
            list.append(next)
            song = next.proposed
            if step.action.hasPrefix("Set ") { set.append(String(step.action.suffix(1))) }
        }
        return list
    }
    private func moved(_ song: Song, _ step: NoteStep, _ set: [String]) -> Song? {
        guard !song.protected, !song.changing else { return nil }
        let slot = String(step.action.suffix(1)), fixed = keeps(song)
        func plan(slot: String? = nil, grid: Double? = nil) -> CuePlan? {
            CueKernel.plan(bpm: song.bpm, first: song.first, duration: song.duration, hot: song.hot, memory: song.memory, slot: slot, at: slot == nil ? nil : step.at,
                           grid: grid, locks: grid == nil ? set.filter { $0 != slot } : [], vocals: voices(song), genre: song.genre, settled: slot == nil ? [] : set)
        }
        func use(_ plan: CuePlan) -> Song? {
            guard (20...400).contains(plan.bpm), plan.first.isFinite, plan.memory.count <= 10, (plan.memory + plan.hot.values).allSatisfy({ $0 >= 0 && $0 < song.reach }) else { return nil }
            let next = laid(song, plan, action: step.action, own: true)
            return next.sameLayout(song) && next.gridless == song.gridless ? nil : next
        }
        var next = song
        func take(_ plan: CuePlan) {
            (next.first, next.hot, next.memory) = (plan.first, plan.hot, plan.memory)
            if voices(song).isEmpty { next.pinkHot = song.pinkHot.filter { plan.hot[$0] != nil } } else { (next.pinkHot, next.pinkMemory) = (plan.pinkHot, plan.pinkMemory) }
        }
        if step.action == "Align bar" {
            guard let at = step.at, let found = fixed ? song.layout.moved(to: song.bpm, from: song.bpm, grid: at, duration: song.reach) : plan(grid: at) else { return nil }
            take(found)
        } else if step.action.hasPrefix("Clear ") {
            next.hot[slot] = nil
            next.pinkHot.removeAll { $0 == slot }
        } else if let at = step.at {
            if slot != "G", !fixed, let found = plan(slot: slot), found.hot[slot] != nil { take(found) } else { next.hot[slot] = at }
        }
        return use(next.layout)
    }
    @discardableResult func land(_ list: [Revision]) -> Bool {
        guard let first = list.first, let last = list.last, correct(list) else { return false }
        let (old, new) = (first.original.hot, last.proposed.hot)
        let letters = Set(old.keys).union(new.keys).filter { slot in old[slot].map { was in new[slot].map { abs($0 - was) >= 0.002 } ?? true } ?? true }
        if !letters.isEmpty { for deck in units where deck.id == last.proposed.id { deck.flash(letters) } }
        return true
    }
}
