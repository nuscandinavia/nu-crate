import Foundation

@_silgen_name("nu_catalog_read")
private func catalogRead(_ input: UnsafePointer<UInt8>, _ count: Int) -> OpaquePointer?
@_silgen_name("nu_catalog_tables")
private func catalogTables(_ catalog: OpaquePointer, _ text: UnsafeMutablePointer<UnsafePointer<UInt8>?>,
                           _ ends: UnsafeMutablePointer<UnsafePointer<UInt64>?>, _ words: UnsafeMutablePointer<Int>,
                           _ data: UnsafeMutablePointer<UnsafePointer<UInt64>?>, _ size: UnsafeMutablePointer<Int>)
@_silgen_name("nu_catalog_release")
private func catalogRelease(_ catalog: OpaquePointer)

struct TrackTable<Row>: Sequence {
    private let places: [String: Int]
    private(set) var values: [Row]

    init(_ places: [String: Int], _ values: [Row]) {
        self.places = places
        self.values = values
    }
    init(_ rows: [String: Row] = [:]) {
        self.init(Dictionary(uniqueKeysWithValues: zip(rows.keys, 0...)), Array(rows.values))
    }

    var count: Int { values.count }
    var isEmpty: Bool { values.isEmpty }
    var keys: Dictionary<String, Int>.Keys { places.keys }
    subscript(id: String) -> Row? {
        get { places[id].map { values[$0] } }
        set { if let at = places[id], let newValue { values[at] = newValue } }
    }
    func joined(_ rows: [(String, Row)]) -> TrackTable {
        var places = places, values = values
        for (id, row) in rows {
            if let at = places[id] { values[at] = row } else {
                places[id] = values.count
                values.append(row)
            }
        }
        return TrackTable(places, values)
    }
    func makeIterator() -> AnyIterator<(key: String, value: Row)> {
        var rest = places.makeIterator()
        return AnyIterator { rest.next().map { ($0.key, values[$0.value]) } }
    }
}

extension TrackTable: Equatable where Row: Equatable {
    static func == (a: Self, b: Self) -> Bool { a.count == b.count && a.places.allSatisfy { a.values[$0.value] == b[$0.key] } }
}

private struct LibraryCursor {
    let words: [String]
    let data: UnsafeBufferPointer<UInt64>
    var at = 0

    mutating func raw() -> UInt64 {
        defer { at += 1 }
        return data[at]
    }
    mutating func int() -> Int { Int(Int64(bitPattern: raw())) }
    mutating func real() -> Double { Double(bitPattern: raw()) }
    mutating func flag() -> Bool { raw() != 0 }
    mutating func text() -> String { words[int()] }
    mutating func maybe() -> String? {
        let n = raw()
        return n == .max ? nil : words[Int(n)]
    }
    mutating func number() -> Int? {
        let known = flag(), value = int()
        return known ? value : nil
    }
    mutating func reals() -> [Double] { (0..<int()).map { _ in real() } }
    mutating func texts() -> [String] { (0..<int()).map { _ in text() } }

    mutating func song() -> Song {
        let id = text(), uuid = text(), title = text(), path = text(), stamp = text(), anlz = text()
        let artist = text(), album = text(), genre = text(), key = text(), released = text()
        let comment = maybe(), label = maybe(), note = maybe(), style = maybe(), artwork = maybe(), chosen = maybe()
        let albumArtist = maybe(), remixer = maybe(), originalArtist = maybe(), composer = maybe(), lyricist = maybe(), subtitle = maybe(), isrc = maybe()
        let year = number(), track = number(), disc = number()
        let rating = int(), color = int(), duration = real(), bpm = real(), first = real(), protected = flag(), untitled = flag(), gridless = flag(), gridLocked = flag(), varies = raw()
        var hot = [String: Double]()
        for _ in 0..<int() { let slot = text(); hot[slot] = real() }
        let memory = reals(), pinkHot = texts(), pinkMemory = reals(), points = raw()
        let cues: [RawPoint]? = points == .max ? nil : (0..<Int(points)).map { _ in point() }
        return Song(id: id, uuid: uuid, title: title, artist: artist, album: album, genre: genre, key: key, path: path, stamp: stamp,
                    anlz: anlz, released: released, rating: rating, color: color, comment: comment, label: label, analysisNote: note,
                    style: style, duration: duration, bpm: bpm, first: first, hot: hot, memory: memory, pinkHot: pinkHot,
                    pinkMemory: pinkMemory, protected: protected, rawCues: cues, manualColors: nil, artwork: artwork, artOverride: chosen,
                    albumArtist: albumArtist, remixer: remixer, originalArtist: originalArtist, composer: composer, lyricist: lyricist,
                    subtitle: subtitle, isrc: isrc, year: year, track: track, disc: disc, untitled: untitled ? true : nil,
                    gridless: gridless ? true : nil, gridLocked: gridLocked ? true : nil,
                    varies: varies == .max ? nil : Double(bitPattern: varies))
    }
    private mutating func point() -> RawPoint {
        RawPoint(kind: int(), time_ms: int(), color_id: int(), color_code: int(), loop_numerator: int(), loop_denominator: int(),
                 loop_time_ms: number(), active_loop: flag(), comment: text())
    }
    mutating func shelf() -> Shelf {
        let id = text(), name = text(), parent = text(), order = int(), kind = int(), unavailable = flag()
        return Shelf(id: id, name: name, parent: parent, order: order, kind: kind, ids: texts(), unavailable: unavailable)
    }
    mutating func facts() -> TrackFacts {
        TrackFacts(added: maybe(), created: maybe(), tags: maybe(), composer: maybe(), plays: number(), track: number(), disc: number(),
                   bitrate: number(), rate: number(), depth: number(), size: number())
    }
}

extension LibrarySource {
    static func read(_ bytes: Data) -> LibrarySource? {
        let catalog = bytes.withUnsafeBytes { raw in
            raw.bindMemory(to: UInt8.self).baseAddress.flatMap { catalogRead($0, raw.count) }
        }
        guard let catalog else { return nil }
        defer { catalogRelease(catalog) }
        var text: UnsafePointer<UInt8>?, ends: UnsafePointer<UInt64>?, data: UnsafePointer<UInt64>?
        var count = 0, size = 0
        catalogTables(catalog, &text, &ends, &count, &data, &size)
        guard let text, let ends, let data else { return nil }
        nonisolated(unsafe) let letters = text, stops = ends
        let total = count, part = (total + 7) / 8
        let words = [String](unsafeUninitializedCapacity: total) { buffer, filled in
            nonisolated(unsafe) let out = buffer.baseAddress!
            DispatchQueue.concurrentPerform(iterations: 8) { slice in
                for i in slice * part..<max(slice * part, min(total, (slice + 1) * part)) {
                    let start = i == 0 ? 0 : Int(stops[i - 1])
                    let piece = UnsafeBufferPointer(start: letters + start, count: Int(stops[i]) - start)
                    (out + i).initialize(to: String(decoding: piece, as: UTF8.self))
                }
            }
            filled = total
        }
        var cursor = LibraryCursor(words: words, data: UnsafeBufferPointer(start: data, count: size))
        let tracks = cursor.int(), lists = cursor.int(), known = cursor.int()
        let songs = (0..<tracks).map { _ in cursor.song() }, shelves = (0..<lists).map { _ in cursor.shelf() }
        var places = [String: Int](minimumCapacity: known), facts = [TrackFacts]()
        facts.reserveCapacity(known)
        for _ in 0..<known {
            let id = cursor.text(), row = cursor.facts()
            if let at = places[id] { facts[at] = row } else {
                places[id] = facts.count
                facts.append(row)
            }
        }
        return LibrarySource(tracks: songs, lists: shelves, facts: TrackTable(places, facts))
    }
}
