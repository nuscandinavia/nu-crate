import Foundation

struct TrackMatch: Equatable {
    var index: UInt32 = 0
    var pitch: Float = 0
    var relation: UInt8 = 0
    var steps: Int8 = 0
    var octave: Int8 = 0
    var shift: Int8 = 0
    var sets: UInt8 = 0
    var energy: UInt8 = 255
    var heard: UInt8 = 0
    var first: UInt8 = 0
    var second: UInt8 = 0
    var fits: UInt8 = 0

    var reasons: String {
        [first, second].compactMap { Self.words[$0] }.joined(separator: ", ")
    }
    private static let words: [UInt8: String] = [
        1: "close in tempo", 2: "fits the key", 3: "same energy", 4: "a step up in energy", 5: "similar sound", 6: "same style",
        7: "same artist", 8: "same label", 9: "from your sets", 10: "played lately", 11: "rated high",
    ]
}

private struct MatchTable {
    var text: UnsafePointer<UInt8>?
    var ends: UnsafePointer<UInt32>?
    var bpm: UnsafePointer<Double>?
    var marks: UnsafePointer<UInt8>?
    var count = 0
    var plays: UnsafePointer<UInt32>?
    var playCount = 0
    var setEnds: UnsafePointer<UInt32>?
    var setCount = 0
    var file: UnsafePointer<CChar>?
}

private struct MatchRequest {
    var song = 0
    var bpm = 0.0
    var heard: UnsafePointer<UInt32>?
    var heardCount = 0
    var key: UInt8 = 0
    var free = false
    var synced = false
}

@_silgen_name("nu_studio_kin_new")
private func kinNew(_ table: UnsafePointer<MatchTable>) -> OpaquePointer?
@_silgen_name("nu_studio_kin_free")
private func kinFree(_ pool: OpaquePointer)
@_silgen_name("nu_studio_kin_update")
private func kinUpdate(_ pool: OpaquePointer, _ table: UnsafePointer<MatchTable>, _ places: UnsafePointer<UInt32>) -> Bool
@_silgen_name("nu_studio_kin_covered")
private func kinCovered(_ pool: OpaquePointer) -> Int
@_silgen_name("nu_studio_kin_energy")
private func kinEnergy(_ pool: OpaquePointer, _ song: Int) -> UInt8
@_silgen_name("nu_studio_kin_rank")
private func kinRank(_ pool: OpaquePointer, _ request: UnsafePointer<MatchRequest>, _ out: UnsafeMutablePointer<TrackMatch>, _ capacity: Int, _ known: UnsafeMutablePointer<Int>) -> Int

private struct MatchColumns {
    var text = [UInt8](), ends = [UInt32](), bpm = [Double](), marks = [UInt8]()

    init(_ count: Int) {
        text.reserveCapacity(count * 280)
        ends.reserveCapacity(count * 11)
        bpm.reserveCapacity(count)
        marks.reserveCapacity(count * 2)
    }

    mutating func add(_ song: Song, _ tags: String?) {
        for part in [song.uuid, song.path, song.title, song.artist, song.album, song.genre, song.key, song.label ?? "", song.released,
                     song.comment ?? "", tags ?? ""] {
            text.append(contentsOf: part.utf8)
            ends.append(UInt32(text.count))
        }
        bpm.append(song.tempo)
        marks.append(UInt8(clamping: song.rating))
        marks.append(UInt8(clamping: song.color))
    }

    func table<Value>(_ read: (inout MatchTable) -> Value) -> Value {
        text.withUnsafeBufferPointer { text in ends.withUnsafeBufferPointer { ends in
            bpm.withUnsafeBufferPointer { bpm in marks.withUnsafeBufferPointer { marks in
                var table = MatchTable(text: text.baseAddress, ends: ends.baseAddress, bpm: bpm.baseAddress, marks: marks.baseAddress, count: bpm.count)
                return read(&table)
            } }
        } }
    }
}

final class MatchPool: @unchecked Sendable {
    let ids: [String]
    let covered: Int
    let place: [String: Int]
    let kernel: OpaquePointer

    init?(_ list: [String], _ tracks: TrackTable<Song>, sets: [[String]] = [], file: URL? = nil, tags: (String) -> String? = { _ in nil }) {
        var ids = [String](), place = [String: Int](minimumCapacity: list.count), columns = MatchColumns(list.count)
        ids.reserveCapacity(list.count)
        for id in list where place[id] == nil {
            guard let song = tracks[id] else { continue }
            place[id] = ids.count
            ids.append(id)
            columns.add(song, tags(id))
        }
        var plays = [UInt32](), ends = [UInt32]()
        for set in sets {
            plays.append(contentsOf: set.compactMap { place[$0].map(UInt32.init) })
            ends.append(UInt32(plays.count))
        }
        let made = columns.table { table in
            plays.withUnsafeBufferPointer { plays in ends.withUnsafeBufferPointer { ends in
                (table.plays, table.playCount, table.setEnds, table.setCount) = (plays.baseAddress, plays.count, ends.baseAddress, ends.count)
                guard let file else { return kinNew(&table) }
                return file.path.withCString { path in
                    table.file = path
                    return kinNew(&table)
                }
            } }
        }
        guard let made else { return nil }
        (self.ids, self.place, kernel, covered) = (ids, place, made, kinCovered(made))
    }
    deinit { kinFree(kernel) }

    func update(_ songs: [Song], _ tags: (String) -> String?) {
        var columns = MatchColumns(songs.count), places = [UInt32]()
        for song in songs {
            guard let at = place[song.id] else { continue }
            places.append(UInt32(at))
            columns.add(song, tags(song.id))
        }
        if !places.isEmpty { _ = columns.table { kinUpdate(kernel, &$0, places) } }
    }

    func energy(_ id: String) -> Int? {
        let value = place[id].map { kinEnergy(kernel, $0) } ?? 255
        return value == 255 ? nil : Int(value)
    }

    func rank(id: String, bpm: Double, key: String, free: Bool = false, synced: Bool = false, heard: Set<String> = []) -> (rows: [TrackMatch], known: Int) {
        let played = heard.compactMap { place[$0].map(UInt32.init) }
        var known = 0
        let rows = [TrackMatch](unsafeUninitializedCapacity: ids.count) { out, count in
            guard let start = out.baseAddress else { return }
            count = played.withUnsafeBufferPointer { played in
                var request = MatchRequest(song: place[id] ?? ids.count, bpm: bpm, heard: played.baseAddress, heardCount: played.count,
                                           key: Self.code(key), free: free, synced: synced)
                return kinRank(kernel, &request, start, ids.count, &known)
            }
        }
        return (rows, known)
    }

    func arrange(_ found: [TrackMatch], like shown: MatchModel.Result) -> (rows: [TrackMatch], known: Int) {
        var at = [Int32](repeating: -1, count: ids.count)
        for (n, row) in found.enumerated() { at[Int(row.index)] = Int32(n) }
        var out = [TrackMatch](), known = 0
        out.reserveCapacity(found.count)
        for (n, row) in shown.rows.enumerated() {
            guard let now = shown.pool === self ? Int(row.index) : shown.id(row).flatMap({ place[$0] }), at[now] >= 0 else { continue }
            out.append(found[Int(at[now])])
            at[now] = -1
            if n < shown.known { known += 1 }
        }
        if out.count < found.count { out.append(contentsOf: found.filter { at[Int($0.index)] >= 0 }) }
        return (out, known)
    }

    static func code(_ key: String) -> UInt8 {
        guard let name = CueKernel.camelot(key), let number = UInt8(name.dropLast()) else { return 0 }
        return name.hasSuffix("A") ? number : number + 12
    }
}

@MainActor final class SoundProfiles: ObservableObject {
    static let shared = SoundProfiles()
    @Published private(set) var turn = 0
    private var asked = false
    private var folder: URL? { EarlierSets.shared.folder }
    var file: URL? { folder?.appendingPathComponent("kin.bin") }

    func fill() {
    }
}
