import SwiftUI
import StudioKit

@_silgen_name("nu_studio_key_find")
private func keyFind(_ path: UnsafePointer<UInt8>?, _ length: Int, _ size: UnsafeMutablePointer<Int>) -> UnsafeMutablePointer<UInt8>?
@_silgen_name("nu_studio_key_release")
private func keyRelease(_ data: UnsafeMutablePointer<UInt8>, _ size: Int)

struct FoundKey: Decodable, Sendable {
    static let action = "Key analyzed", doubtful = "Key analyzed, unsure"
    let key, name: String
    let sure: Double
    let unsure: Bool

    static func find(_ path: String) -> FoundKey? {
        var path = path, size = 0
        guard let found = path.withUTF8({ keyFind($0.baseAddress, $0.count, &size) }) else { return nil }
        defer { keyRelease(found, size) }
        return try? JSONDecoder().decode(FoundKey.self, from: Data(bytes: found, count: size))
    }
}

@MainActor final class KeyFinder {
    struct Tally { var changed = 0, same = 0, none = 0, unread = 0 }
    private(set) var waiting = ArraySlice<String>()
    private(set) var current: String?
    private(set) var finished = 0, total = 0
    private(set) var shown = false
    private(set) var running = false
    var changed: () -> Void = {}
    private let find: @Sendable (String) -> FoundKey?
    private let absent: String?
    private var flying = Set<String>()
    private var ready = [(song: Song, found: FoundKey)]()
    private var tally = Tally()
    private var number = 0, date = Date(), saved = Date(), told = false
    private var doubts = [String: (uuid: String, key: String)](), read = 0
    private var fresh = Set<String>()

    init(find: (@Sendable (String) -> FoundKey?)? = nil) {
        self.find = find ?? { FoundKey.find($0) }
        absent = find == nil ? AnalysisEngine.absent : nil
    }

    func start(_ ids: [String], in lib: Library) {
        if let absent { return lib.hint(absent) }
        told = true
        enqueue(ids, lib)
    }

    func fill(_ ids: [String], in lib: Library, added: Bool = false) {
        guard absent == nil, AnalysisSettings.on(AnalysisSettings.key) else { return }
        if added { fresh.formUnion(ids) }
        lib.keySteps.forget(ids)
        enqueue(ids.filter { lib.tracks[$0]?.key.isEmpty == true }, lib)
    }

    func cancel() {
        guard running else { return }
        number += 1
        waiting = []
        finish(nil)
    }

    func place(_ state: inout AnalysisState) {
        guard shown else { return }
        (state.current, state.finished, state.total) = (current, finished, total)
        state.progress = total > 0 ? Double(finished) / Double(total) : 0
    }

    func unsure(_ song: Song, in lib: Library) -> Bool {
        if read > lib.history.count { (doubts, read) = ([:], 0) }
        for change in lib.history[read...] {
            let song = change.proposed
            if change.action.hasPrefix(FoundKey.action) {
                doubts[song.id] = change.action == FoundKey.doubtful ? (song.uuid, song.key) : nil
            } else if change.action == "Key", change.original.key == song.key { doubts[song.id] = nil }
        }
        read = lib.history.count
        guard let doubt = doubts[song.id] else { return false }
        return doubt == (song.uuid, song.key)
    }

    private func enqueue(_ ids: [String], _ lib: Library) {
        var seen = flying.union(waiting)
        let new = ids.filter { lib.tracks[$0] != nil && seen.insert($0).inserted }
        guard !new.isEmpty else { return }
        waiting += new
        total += new.count
        if !running { run(lib) }
    }

    private func run(_ lib: Library) {
        number += 1
        running = true
        (date, saved, finished, tally) = (Date(), Date(), 0, Tally())
        let mine = number, find = find
        Task { [weak self] in
            await withTaskGroup(of: (Song, FoundKey?).self) { group in
                while let self, mine == self.number {
                    while let song = self.next(lib) { group.addTask(priority: .utility) { (song, find(song.path)) } }
                    guard let (song, found) = await group.next(), mine == self.number else { break }
                    self.take(song, found, lib)
                }
            }
            if let self, mine == self.number { self.finish(lib) }
        }
    }

    private func next(_ lib: Library) -> Song? {
        guard flying.count < 2 else { return nil }
        while let id = waiting.popFirst() {
            if let song = lib.tracks[id] {
                flying.insert(id)
                current = id
                return song
            }
            total -= 1
        }
        return nil
    }

    private func take(_ song: Song, _ found: FoundKey?, _ lib: Library) {
        flying.remove(song.id)
        finished += 1
        if let found, !found.key.isEmpty { ready.append((song, found)) } else if found == nil { tally.unread += 1 } else { tally.none += 1 }
        let now = Date()
        if now.timeIntervalSince(date) > 0.5 { shown = true }
        if now.timeIntervalSince(saved) > 1 { write(lib) }
        if shown { changed() }
    }

    private func write(_ lib: Library) {
        saved = Date()
        let fits = ready.filter { lib.tracks[$0.song.id]?.uuid == $0.song.uuid && lib.tracks[$0.song.id]?.key == $0.song.key }
        ready = []
        let new = fits.filter { CueKernel.camelot($0.song.key) != $0.found.key }.sorted { $0.found.unsure && !$1.found.unsure }
        let kept = lib.setKeys(new.map { ($0.song.id, $0.found.key, $0.found.unsure ? FoundKey.doubtful : FoundKey.action) }, date: date, filled: !told, beside: fresh)
        tally.same += fits.count - new.count
        if kept { tally.changed += new.count }
    }

    private func finish(_ lib: Library?) {
        if let lib {
            write(lib)
            if told, let line { lib.hint(line) }
        }
        (running, shown, told, current) = (false, false, false, nil)
        (finished, total, flying, ready, fresh) = (0, 0, [], [], [])
        changed()
    }

    private var line: String? {
        let all = tally.changed + tally.same + tally.none + tally.unread
        guard all > 0 else { return nil }
        if all == 1 {
            return tally.changed == 1 ? "New key. ⌘Z undoes it." : tally.same == 1 ? "The key stays the same."
                : tally.none == 1 ? "This track has no clear key." : "The audio file could not be read."
        }
        let missed = tally.none + tally.unread
        return (tally.changed > 0 ? "\(tally.changed.formatted()) of \(all.formatted()) keys changed. ⌘Z undoes it." : "The keys stay the same.")
            + (missed > 0 ? " \(trackCount(missed)) without a key." : "")
    }
}
