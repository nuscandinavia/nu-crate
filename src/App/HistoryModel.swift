import SwiftUI
import StudioKit

@_silgen_name("nu_history_read")
private func historyRead(_ input: UnsafePointer<UInt8>?, _ length: Int, _ size: UnsafeMutablePointer<Int>) -> UnsafeMutablePointer<UInt8>?
@_silgen_name("nu_history_rename")
private func historyRename(_ path: UnsafePointer<UInt8>?, _ length: Int, _ id: UnsafePointer<UInt8>?, _ count: Int, _ name: UnsafePointer<UInt8>?, _ size: Int) -> Int32
@_silgen_name("nu_journal_release")
private func kernelRelease(_ data: UnsafeMutablePointer<UInt8>, _ size: Int)

func kernelAnswer(_ call: (UnsafeMutablePointer<Int>) -> UnsafeMutablePointer<UInt8>?) -> Data? {
    var size = 0
    guard let found = call(&size) else { return nil }
    defer { kernelRelease(found, size) }
    return Data(bytes: found, count: size)
}

struct PlayedSet: Decodable, Identifiable, Equatable {
    let id, name: String
    let at: Int
    let timed, own, exact: Bool
    let seconds: Double
    let tracks: [String]
    let times: [Int?]
    let lost, sent: Int
    let tapes: [SetTape]
    let stick: SetStick?
    let gone: [GoneSong]?

    var date: Date { Date(timeIntervalSince1970: Double(at)) }
    var folder: String { PlayHistory.folder + "/" + id }
    private var dated: Substring? {
        if let stick, timed, stick.label.hasPrefix(name + " (USB ") { return "" }
        if name.isEmpty { return "" }
        guard name.hasPrefix("HISTORY "), let mark = name.dropFirst(8).firstIndex(of: "-"), name.distance(from: name.startIndex, to: mark) == 12 else { return nil }
        return name.dropFirst(18)
    }
    var title: String { dated.map { date.formatted(.dateTime.weekday(.wide).day().month(.wide)) + $0 } ?? name }
    var brief: String { [dated == nil ? date.formatted(.dateTime.day().month(.abbreviated)) : nil, timed ? clock(at) : nil].compactMap { $0 }.joined(separator: ", ") }
    var when: String { date.formatted(.dateTime.day().month(.abbreviated).year()) + (timed ? ", " + clock(at) : "") }
    var long: String {
        let minutes = Int((seconds / 60).rounded()), text = minutes < 60 ? "\(minutes) min" : "\(minutes / 60) h \(minutes % 60) min"
        return exact || tracks.count == 1 ? text : "up to " + text
    }
    var source: String { stick.map { "from " + $0.name } ?? (own ? "NU CRATE" : "Rekordbox") }
    func clock(_ at: Int) -> String { Date(timeIntervalSince1970: Double(at)).formatted(date: .omitted, time: .shortened) }
}

@MainActor final class PlayHistory: ObservableObject {
    nonisolated static let folder = "history", name = "History"
    static let filters = ["Played before", "Never played", "Not played in 3 months"]
    private struct Answer: Decodable {
        struct Seen: Decodable {
            let last, plays: Int
            init(from decoder: Decoder) throws {
                var row = try decoder.unkeyedContainer()
                (last, plays) = (try row.decode(Int.self), try row.decode(Int.self))
            }
        }
        let sets: [PlayedSet]
        let tracks: [String: Seen]
        let extra: [String: Int]
    }

    @Published private(set) var sets = [PlayedSet]()
    @Published var renaming: String?
    private(set) var ready = false
    private(set) var column = 76.0
    private var places = [String: Int](), seen = [String: Answer.Seen]()
    private var words = [String: String]()
    private var asked = 0, extra = [String: Int](), next: String?
    private(set) weak var lib: Library?
    let tape = TapePlayer()
    private(set) lazy var send = HistorySend(self, lib!)
    private(set) lazy var sticks = HistorySticks(self)
    private(set) lazy var instant = InstantImport(self)
    let near = PlayNeighbors()
    private var steps = [(depth: Int, order: Int, wide: Bool, trip: String?, back: (PlayHistory) -> Bool)]()
    var undoOrder: Int { steps.last?.order ?? 0 }
    var wide: Bool { steps.last?.wide == true }
    private let queue = DispatchQueue(label: "local.nu.studio.history", qos: .utility)
    fileprivate(set) var back = [String: String]()

    init(_ lib: Library) {
        self.lib = lib
        tape.follow(lib.units)
        Recorder.shared.kept = { [weak self] in self?.keep($0, $1) }
        Recorder.shared.renamed = { [weak self] in self?.renamed($0, $1) }
        Recorder.shared.deleted = { [weak self] in self?.deleted($0, $1) }
    }

    func remember(wide: Bool = false, trip: String? = nil, _ back: @escaping (PlayHistory) -> Bool) {
        let depth = lib?.undoDepth ?? 0, order = lib?.editOrder.record() ?? 0
        if let trip, let last = steps.last, last.trip == trip, last.depth == depth {
            steps[steps.count - 1].order = order
            steps[steps.count - 1].back = { past in
                let done = back(past)
                return last.back(past) || done
            }
            return
        }
        steps = (wide ? steps.filter(\.wide) : []) + [(depth, order, wide, trip, back)]
    }
    func undo(_ depth: Int) -> Bool {
        guard let step = steps.last, depth <= step.depth, send.stage == nil else { return false }
        steps.removeLast()
        return step.back(self)
    }

    func refresh() { refresh(then: nil) }
    func refresh(then folder: String?) {
        guard lib != nil else { return }
        asked += 1
        let turn = asked
        sticks.start()
        if let folder { next = folder }
        gather { [weak self] request in
            guard let input = try? JSONSerialization.data(withJSONObject: request),
                  let found = input.withUnsafeBytes({ bytes in kernelAnswer { historyRead(bytes.bindMemory(to: UInt8.self).baseAddress, bytes.count, $0) } }),
                  let answer = try? JSONDecoder().decode(Answer.self, from: found) else { return }
            self?.near.read(found)
            DispatchQueue.main.async { self?.show(answer, turn) }
        }
    }

    func request(_ done: @escaping @MainActor ([String: Any]) -> Void) {
        gather { request in
            nonisolated(unsafe) let request = request
            DispatchQueue.main.async { done(request) }
        }
    }

    private func gather(_ done: @escaping @Sendable ([String: Any]) -> Void) {
        guard let lib else { return }
        nonisolated(unsafe) let scans = Array(sticks.scans.values)
        let data = lib.data, songs = lib.catalog.tracks, facts = lib.catalog.facts
        let folder = !lib.saves || Recorder.shared.running || lib.previews && Recorder.folder == Recorder.home ? nil : Recorder.folder.path
        queue.async {
            var counts = [String: Int]()
            for song in songs { if let plays = facts[song.id]?.plays { counts[song.id] = plays } }
            var request: [String: Any] = [
                "history": data.appendingPathComponent("history.json").path, "plays": data.appendingPathComponent("plays.log").path,
                "names": data.appendingPathComponent("history-names.json").path, "book": data.appendingPathComponent(Upkeep.book).path,
                "sent": data.appendingPathComponent(Self.sent).path, "recordings": data.appendingPathComponent(Self.recordings).path,
                "catalog": data.appendingPathComponent("catalog.json").path,
                "sticks": data.appendingPathComponent(HistorySticks.shelf).path, "scans": scans,
                "lengths": Dictionary(songs.map { ($0.id, $0.duration) }, uniquingKeysWith: { a, _ in a }), "counts": counts]
            request["folder"] = folder
            done(request)
        }
    }

    private func show(_ answer: Answer, _ turn: Int) {
        guard turn == asked, let lib else { return }
        ready = true
        if answer.extra != extra || !answer.extra.isEmpty {
            extra = answer.extra
            if (try? lib.smart.ask(["do": "heard", "plays": extra]) as Int) ?? 0 > 0 { lib.showSmart() }
        }
        defer { sticks.bringAlone(waiting) }
        guard answer.sets != sets || seen.count != answer.tracks.count || !answer.tracks.allSatisfy({ seen[$0.key]?.last == $0.value.last && seen[$0.key]?.plays == $0.value.plays }) else { return }
        (sets, seen) = (answer.sets, answer.tracks)
        places = Dictionary(sets.enumerated().map { ($1.folder, $0) }, uniquingKeysWith: { a, _ in a })
        words = [:]
        column = max(76, sets.map(\.source).reduce(into: Set()) { $0.insert($1) }.map { ceil(($0 as NSString).size(withAttributes: [.font: NSFont.systemFont(ofSize: 13)]).width) + 2 }.max() ?? 0)
        if owns(lib.folder), lib.folder != Self.folder, set(lib.folder) == nil { lib.choose(next.flatMap { places[$0] == nil ? nil : $0 } ?? Self.folder) }
        next = nil
        lib.replay()
        lib.objectWillChange.send()
    }

    nonisolated func owns(_ folder: String) -> Bool { folder == Self.folder || folder.hasPrefix(Self.folder + "/") }
    func set(_ folder: String) -> PlayedSet? { places[folder].map { sets[$0] } }
    func plays(_ id: String) -> Int? { seen[id]?.plays }
    func last(_ id: String) -> Int? { seen[id].flatMap { $0.last > 0 ? $0.last : nil } }

    func moment(_ folder: String, _ place: Int, _ id: String) -> Double? {
        let set = set(folder)
        return (set.flatMap { $0.times.indices.contains(place) ? $0.times[place] : nil } ?? (set == nil ? last(id) : nil)).map(Double.init)
    }

    func facts(_ entry: BrowserEntry, _ folder: String, _ known: TrackFacts?) -> TrackFacts? {
        var facts = known ?? TrackFacts(added: nil, created: nil, tags: nil, composer: nil, plays: nil, track: nil, disc: nil, bitrate: nil, rate: nil, depth: nil, size: nil)
        facts.plays = plays(entry.track) ?? facts.plays
        facts.tags = lib?.mytags.texts[entry.track] ?? facts.tags
        let at = moment(folder, entry.position, entry.track)
        if let set = set(folder) { facts.last = at.map { set.clock(Int($0)) } } else {
            facts.last = at.map { Date(timeIntervalSince1970: $0).formatted(.iso8601.year().month().day().dateSeparator(.dash)) }
        }
        return facts
    }

    func shape(_ shape: BrowserArrangement, _ folder: String) -> BrowserArrangement {
        guard set(folder)?.timed == true, !shape.columns.contains(.last) else { return shape }
        var next = shape
        next.lend(.last)
        return next
    }

    func fits(_ id: String, _ filter: String) -> Bool {
        guard !id.hasPrefix(PlayedSet.line) else { return false }
        let count = plays(id) ?? 0
        switch filter {
        case Self.filters[0]: return count > 0
        case Self.filters[1]: return count == 0
        case Self.filters[2]: return last(id).map { Double($0) < Date().timeIntervalSince1970 - 92 * 86_400 } ?? false
        default: return lib?.playedSet.contains(id) == (filter == "Played")
        }
    }

    func leave(_ folder: String, to next: String) {
        renaming = nil
        tape.close()
        if owns(next) { refresh() }
        for page in [Self.folder, Upkeep.folder] where next == page && folder != page && !folder.hasPrefix(page + "/") {
            back[page] = [Self.folder, Upkeep.folder].contains(folder) || owns(folder) ? "all" : folder
        }
    }

    func found(_ query: String) -> [PlayedSet] {
        let terms = Self.folded(query).split(whereSeparator: \.isWhitespace)
        guard !terms.isEmpty else { return sets }
        return sets.filter { set in
            let own = Self.folded([set.title, set.name, set.when, set.source, set.date.formatted(.dateTime.month(.wide).year())].joined(separator: " "))
            return terms.allSatisfy(own.contains) || set.songs.contains { id in terms.allSatisfy(word(id).contains) }
                || set.stick?.lines.contains { line in terms.allSatisfy(Self.folded(line.title + " " + line.artist).contains) } == true
        }
    }

    private func word(_ id: String) -> String {
        if let known = words[id] { return known }
        let made = (lib?.tracks[id]).map { Self.folded($0.title + " " + $0.artist) } ?? ""
        words[id] = made
        return made
    }

    private static func folded(_ text: String) -> String { text.folding(options: [.caseInsensitive, .diacriticInsensitive, .widthInsensitive], locale: nil) }

    func rename(_ set: PlayedSet, _ name: String) {
        renaming = nil
        guard let lib, set.own || set.stick != nil, name.trimmingCharacters(in: .whitespaces) != set.name else { return }
        var path = lib.data.appendingPathComponent("history-names.json").path, id = set.id, name = name
        let done = path.withUTF8 { path in
            id.withUTF8 { id in name.withUTF8 { historyRename(path.baseAddress, path.count, id.baseAddress, id.count, $0.baseAddress, $0.count) } }
        }
        if done == 1 { refresh() } else { lib.hint("The name could not be saved.") }
    }
}

extension Library {
    var paged: Bool { folder == PlayHistory.folder || folder == Upkeep.folder }

    func retreat() -> Bool {
        if playingOrder.cancel(self) { return true }
        if folder == Upkeep.folder, upkeep.retreat() { return true }
        if past.renaming != nil { past.renaming = nil; return true }
        if inspector, mytags.retreat() { return true }
        if siftBack() { return true }
        if folder == CompareLists.folder { compare.leave(); return true }
        guard paged || past.owns(folder) else { return false }
        choose(paged ? past.back[folder] ?? "all" : PlayHistory.folder)
        return true
    }

    func playlist(from set: PlayedSet) {
        var seen = Set<String>()
        PlaylistDraft.ids = set.songs.filter { seen.insert($0).inserted }
        panel = .create
    }
}
