import AppKit
import StudioKit

@MainActor final class AddedScans {
    private struct Found: Decodable { let id: String?, anlz: String?, bpm, first: Double?, sure, failed: Bool? }
    static let shared = AddedScans()
    private(set) var finished = 0, total = 0
    private(set) var waiting = [String]()
    private weak var lib: Library?
    private var busy = [String](), found = [[String: Any]](), run = 0, flush: DispatchWorkItem?
    var tool = studioHelper("Export/target/release/nu-studio-export")
    var hands = max(1, min(3, ProcessInfo.processInfo.activeProcessorCount / 4))

    var running: Bool { !waiting.isEmpty || !busy.isEmpty }
    var current: String? { busy.first }
    var progress: Double { total == 0 ? 0 : Double(finished) / Double(total) }
    func reads(_ id: String) -> Bool { busy.contains(id) || waiting.contains(id) }

    func start(_ lib: Library) {
        guard lib.added.saves else { return }
        self.lib = lib
        let known = Set(busy + waiting), wanted = lib.added.songs.filter { $0.scan == "waiting" && !$0.sent && !known.contains($0.id) && lib.tracks[$0.id] != nil }.map(\.id)
        guard !wanted.isEmpty else { return }
        if !running { (finished, total) = (0, 0) }
        total += wanted.count
        waiting += wanted
        changed()
        if busy.isEmpty { next() }
    }

    func cancel() {
        run += 1
        (busy, waiting, finished, total) = ([], [], 0, 0)
        settle()
        changed()
    }

    private func changed() { Analyses.shared.objectWillChange.send() }

    private func next() {
        guard let lib else { return }
        let loaded = Set(lib.units.map(\.id)), marks = Dictionary(lib.added.songs.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
        waiting.sort { loaded.contains($0) && !loaded.contains($1) }
        busy = Array(waiting.prefix(24))
        waiting.removeFirst(busy.count)
        guard !busy.isEmpty else {
            settle()
            changed()
            return
        }
        let range = TempoRange.pair
        let songs = busy.compactMap { id in marks[id].map {
            var song: [String: Any] = ["id": id, "uuid": $0.uuid, "path": $0.path, "bpm": lib.tracks[id]?.bpm ?? 0]
            if lib.tracks[id]?.bpm == lib.original[id]?.bpm { song["range"] = range }
            return song
        } }
        let order: [String: Any] = ["folder": lib.added.room.path, "songs": songs, "hands": hands]
        guard let data = try? JSONSerialization.data(withJSONObject: order) else { return }
        let input = Pipe.sealed, number = run
        _ = fcntl(input.fileHandleForWriting.fileDescriptor, F_SETNOSIGPIPE, 1)
        DispatchQueue.global(qos: .utility).async {
            try? input.fileHandleForWriting.write(contentsOf: data)
            try? input.fileHandleForWriting.close()
        }
        Task { [tool] in
            try? await ReviewTool.lines(tool, ["--scan"], input) { [weak self] line in
                guard let self, number == run else { throw CancellationError() }
                guard let one = try? JSONDecoder().decode(Found.self, from: line), let id = one.id else { return }
                take(id, one)
            }
            guard number == run else { return }
            for id in busy { take(id, nil) }
            next()
        }
    }

    private func take(_ id: String, _ one: Found?) {
        busy.removeAll { $0 == id }
        finished += 1
        var row: [String: Any] = ["id": id, "failed": one?.anlz == nil]
        (row["bpm"], row["first"], row["sure"], row["anlz"]) = (one?.bpm, one?.first, one?.sure, one?.anlz)
        found.append(row)
        changed()
        guard flush == nil else { return }
        let job = DispatchWorkItem { [weak self] in self?.settle() }
        flush = job
        DispatchQueue.main.asyncAfter(deadline: .now() + (total == 1 ? 0 : 1.5), execute: job)
    }

    private func settle() {
        flush?.cancel()
        flush = nil
        guard let lib, !found.isEmpty else { return }
        let list = found
        found = []
        lib.scanned(list)
    }
}

extension Library {
    func guessed(_ song: Song) -> Bool { song.hot.isEmpty && added.songs.contains { $0.id == song.id && $0.doubt == song.bpm } }
    func scanned(_ list: [[String: Any]]) {
        let rows: [AddedRow]
        do { rows = try added.ask(["do": "scans", "found": list]) } catch { return message = error.localizedDescription }
        guard !rows.isEmpty else { return }
        settleScan(rows)
        let ready = list.filter { $0["failed"] as? Bool != true }.compactMap { $0["id"] as? String }.filter { tracks[$0] != nil && !cut.songs.contains($0) }
        AddedSongs.findKeys(ready, in: self)
        if AnalysisSettings.on(AnalysisSettings.auto), !ready.isEmpty, Analyses.shared.blocked(ready, in: self) == nil { Analyses.shared.start(ready, in: self) }
        let arrived = Arrivals.shared.cues(ready)
        if !AnalysisSettings.on(AnalysisSettings.auto), !arrived.isEmpty, Analyses.shared.blocked(arrived, in: self) == nil { Analyses.shared.start(arrived, in: self) }
    }
}

extension Library {
    @discardableResult func movedSong(_ id: String, to path: String, force: Bool = false) -> Bool {
        do {
            let rows: [AddedRow] = try added.ask(["do": "path", "id": id, "path": path, "force": force])
            settleScan(rows)
        } catch {
            message = "This file cannot be read as music."
            return false
        }
        AddedScans.shared.start(self)
        return true
    }
}
