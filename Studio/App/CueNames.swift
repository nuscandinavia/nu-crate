import Foundation

@_silgen_name("nu_cue_names")
private func cueNames(_ input: UnsafePointer<UInt8>, _ length: Int, _ size: UnsafeMutablePointer<Int>) -> UnsafeMutablePointer<UInt8>?
@_silgen_name("nu_journal_release")
private func namesRelease(_ data: UnsafeMutablePointer<UInt8>, _ size: Int)

@_silgen_name("nu_cue_lost")
private func cueLost(_ input: UnsafePointer<UInt8>, _ length: Int, _ size: UnsafeMutablePointer<Int>) -> UnsafeMutablePointer<UInt8>?

struct CueLoss: Codable, Equatable {
    var names = 0, loops = 0
    var things: String? {
        let list = [(names, "named cue"), (loops, "loop")].filter { $0.0 > 0 }.map { "\($0.formatted()) \($1)\($0 == 1 ? "" : "s")" }
        return list.isEmpty ? nil : list.joined(separator: " and ")
    }
    var words: String? { things.map { "Replaces " + $0 } }
    static func + (a: CueLoss, b: CueLoss) -> CueLoss { CueLoss(names: a.names + b.names, loops: a.loops + b.loops) }
}

struct CueName: Codable, Equatable { let kind, ms: Int, name: String }

extension Song {
    fileprivate var named: Bool { rawCues?.contains { !$0.comment.isEmpty } == true }
}

extension Library {
    private struct Side: Encodable {
        let bpm, first: Double, hot: [String: Double], memory: [Double], cueLoops: CueLoops?, rawCues: [RawPoint]?
        init(_ song: Song) { (bpm, first, hot, memory, cueLoops, rawCues) = (song.bpm, song.first, song.hot, song.memory, song.cueLoops, song.rawCues) }
    }
    private struct Step: Encodable { let action: String, original, proposed: Side }

    func lost(_ now: Song, _ next: Song) -> CueLoss? {
        struct Asked: Encodable { let rows: [Step], base, now, next: Side }
        guard now.authored, let base = original[now.id] else { return nil }
        let own = history.filter { $0.original.id == now.id && $0.original.uuid == base.uuid }
        let asked = Asked(rows: own.map { Step(action: $0.action, original: Side($0.original), proposed: Side($0.proposed)) }, base: Side(base), now: Side(now), next: Side(next))
        guard let input = try? JSONEncoder().encode(asked) else { return nil }
        var size = 0
        guard let made = input.withUnsafeBytes({ cueLost($0.bindMemory(to: UInt8.self).baseAddress!, $0.count, &size) }) else { return nil }
        defer { namesRelease(made, size) }
        return try? JSONDecoder().decode(CueLoss.self, from: Data(bytes: made, count: size))
    }

    func named(_ songs: [Song]) -> [Song] {
        struct Asked: Encodable { let rows: [Step], base, now: Side }
        let changed = songs.filter { song in original[song.id].map { !EditGroup.cues.same($0, song) } == true }
        guard !changed.isEmpty else { return songs }
        let ids = Set(changed.map(\.id))
        let rows = Dictionary(grouping: history.lazy.filter { ids.contains($0.original.id) }, by: \.original.id)
        var asked = [String: Asked]()
        for song in changed {
            guard let base = original[song.id] else { continue }
            let own = (rows[song.id] ?? []).filter { $0.original.uuid == base.uuid }
            guard base.named || own.contains(where: { $0.original.named }) else { continue }
            asked[song.id] = Asked(rows: own.map { Step(action: $0.action, original: Side($0.original), proposed: Side($0.proposed)) }, base: Side(base), now: Side(song))
        }
        guard !asked.isEmpty, let input = try? JSONEncoder().encode(asked) else { return songs }
        var size = 0
        guard let made = input.withUnsafeBytes({ cueNames($0.bindMemory(to: UInt8.self).baseAddress!, $0.count, &size) }) else { return songs }
        defer { namesRelease(made, size) }
        guard let found = try? JSONDecoder().decode([String: [CueName]].self, from: Data(bytesNoCopy: made, count: size, deallocator: .none)) else { return songs }
        return songs.map { song in
            guard let names = found[song.id] else { return song }
            var song = song
            song.cueNames = names
            return song
        }
    }
}
