import Foundation
import StudioKit

extension AddedStore.Plan {
    static func room() -> URL { FileManager.default.temporaryDirectory.appendingPathComponent("nu-added-\(UUID().uuidString)") }

    func ready(in room: URL) -> [String: Any]? {
        guard !isEmpty, var rows = raw["songs"] as? [[String: Any]] else { return nil }
        let wanted: [(Int, String, String)] = rows.enumerated().compactMap { at, row in
            guard let song = row["song"] as? [String: Any], (row["extra"] as? [String: Any])?["cover"] as? Bool == true,
                  let path = song["path"] as? String, let uuid = song["uuid"] as? String else { return nil }
            return (at, path, uuid + ".jpg")
        }
        if !wanted.isEmpty { try? FileManager.default.createDirectory(at: room, withIntermediateDirectories: true) }
        let lock = NSLock()
        nonisolated(unsafe) var done = [Int]()
        DispatchQueue.concurrentPerform(iterations: wanted.count) { n in
            let (at, path, name) = wanted[n], stem = String(name.dropLast(4))
            autoreleasepool {
                guard let picture = CueKernel.artwork(path).flatMap(Covers.convert) else { return }
                for (part, data) in [("", picture.full), ("_m", picture.medium), ("_s", picture.small)] {
                    guard (try? data.write(to: room.appendingPathComponent(stem + part + ".jpg"))) != nil else { return }
                }
                lock.withLock { done.append(at) }
            }
        }
        let found = Set(done)
        for (at, _, name) in wanted where found.contains(at) { rows[at]["cover"] = name }
        return raw.merging(["songs": rows, "folder": room.path]) { $1 }
    }
}

extension CoverSend {
    func without(_ out: Set<String>) -> CoverSend {
        guard !out.isEmpty else { return self }
        return CoverSend(folder: folder, ids: ids.filter { !out.contains($0) }, wishes: wishes.filter { !out.contains($0["id"] ?? "") }, songs: songs.filter { !out.contains($0["id"] as? String ?? "") })
    }
}

extension SetSend {
    func without(_ out: Set<String>) -> SetSend { out.isEmpty ? self : SetSend(sets: sets.filter { $0.tracks.allSatisfy { !out.contains($0) } }) }
}

extension Library {
    func placed(_ plan: AddedStore.Plan) -> LibrarySource {
        guard !plan.lists.isEmpty else { return plain }
        let now = Dictionary(plan.lists.map { ($0.id, $0.now) }, uniquingKeysWith: { a, _ in a })
        return LibrarySource(plain, lists: plain.lists.map { shelf in
            guard let ids = now[shelf.id] else { return shelf }
            var next = shelf
            next.ids = ids
            return next
        })
    }
    func local(_ id: String) -> Bool { plain.places[id] == nil && whole.places[id] != nil }
    var leaving: Int { cut.songs.count { !local($0) } }
    func unplanned(_ plan: AddedStore.Plan) -> Set<String> { Set(added.songs.map(\.id).filter(local)).subtracting(plan.songs) }
}

extension Publishing {
    func shifted(_ lib: Library) -> Set<String> { lib.cut.lists.union((chosen(AddedStore.songsRow) ? added : bare).lists.map(\.id)) }
    func besides(_ plan: PublishPlan) -> Int { Set(covers.ids).union(added.songs).subtracting(plan.tracks.map(\.id)).count }
    var idle: Bool { smart.isEmpty && covers.ids.isEmpty && sets.sets.isEmpty && added.isEmpty }
    var pause: [String] {
        [(added.left, "is not ready yet.", "are not ready yet."), (added.lost, "is missing its file.", "are missing their files.")].compactMap { count, one, many in
            count == 0 ? nil : count == 1 ? "1 added track " + one : "\(count.formatted()) added tracks " + many
        }
    }
}

enum PublishFiles {
    struct Bare: Sendable { let id, uuid, path: String, bpm: Double }
    private struct Found: Decodable { let id: String?, anlz: String? }

    static func bare(_ file: URL) -> [Bare]? {
        read(file).map { plan in
            (plan["tracks"] as? [[String: Any]] ?? []).compactMap { track in
                guard track["fresh"] as? Bool == true, let id = track["id"] as? String, let path = track["path"] as? String else { return nil }
                let bpm = ((track["write"] as? [String: Any])?["bpm"] as? [Double])?.last ?? 0
                return Bare(id: id, uuid: UUID().uuidString.lowercased(), path: path, bpm: bpm / 100)
            }
        }
    }

    @MainActor static func make(_ songs: [Bare], in room: URL, _ tool: URL, _ hands: Int, _ step: @escaping @MainActor (Double) -> Void) async -> [String: String] {
        let rows = songs.map { ["id": $0.id, "uuid": $0.uuid, "path": $0.path, "bpm": $0.bpm] as [String: Any] }
        guard let order = try? JSONSerialization.data(withJSONObject: ["folder": room.path, "songs": rows, "hands": hands]) else { return [:] }
        let input = Pipe.sealed
        _ = fcntl(input.fileHandleForWriting.fileDescriptor, F_SETNOSIGPIPE, 1)
        DispatchQueue.global(qos: .utility).async {
            try? input.fileHandleForWriting.write(contentsOf: order)
            try? input.fileHandleForWriting.close()
        }
        var made = [String: String](), count = 0
        try? await ReviewTool.lines(tool, ["--scan"], input) { line in
            guard let one = try? JSONDecoder().decode(Found.self, from: line), let id = one.id else { return }
            made[id] = one.anlz
            count += 1
            step(Double(count) / Double(songs.count))
        }
        return made
    }

    static func fill(_ file: URL, _ songs: [Bare], _ made: [String: String]) {
        guard var plan = read(file), let tracks = plan["tracks"] as? [[String: Any]] else { return }
        let ids = Set(songs.map(\.id))
        plan["tracks"] = tracks.map { track in
            guard let id = track["id"] as? String, ids.contains(id) else { return track }
            return track.merging(["made": made[id] ?? ""]) { $1 }
        }
        try? JSONSerialization.data(withJSONObject: plan).write(to: file, options: .atomic)
    }

    private static func read(_ file: URL) -> [String: Any]? { (try? Data(contentsOf: file)).flatMap { try? JSONSerialization.jsonObject(with: $0) as? [String: Any] } }
}

extension Library {
    func showTracks(_ ids: [String]) {
        panel = nil
        choose("all")
        query = ""
        playFilter = "All"
        selectTracks(ids)
    }
}
