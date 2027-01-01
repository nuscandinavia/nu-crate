import Foundation
import StudioKit
import SwiftUI

struct QuickSpec: Equatable {
    var low: UInt16 = 0, high: UInt16 = 0
    var keys: UInt32 = 0
    var colors: UInt16 = 0
    var ratings: UInt8 = 0, halves: UInt8 = 0
}

struct QuickCell { var bpm: UInt32 = 0, from: Float = 0, to: Float = 0 }

private struct QuickColumns {
    var bpm: UnsafePointer<UInt16>?, key, rating, color: UnsafePointer<UInt8>?
    var genre: UnsafePointer<UInt16>?
    var count = 0
}

@_silgen_name("nu_studio_camelot")
private func quickKey(_ text: UnsafePointer<UInt8>?, _ size: Int, _ shift: Int) -> UInt8
@_silgen_name("nu_quick_sift")
private func quickSift(_ columns: UnsafePointer<QuickColumns>, _ rows: UnsafePointer<UInt32>?, _ count: Int, _ quick: UnsafePointer<QuickSpec>,
                       _ genres: UnsafePointer<UInt8>?, _ kinds: Int, _ hits: UnsafeMutablePointer<UInt32>?, _ counts: UnsafeMutablePointer<UInt32>, _ size: Int) -> Int
@_silgen_name("nu_quick_axis")
private func quickAxis(_ bpms: UnsafePointer<UInt32>, _ cells: UnsafeMutablePointer<QuickCell>) -> Int
@_silgen_name("nu_quick_press")
private func quickPress(_ quick: UnsafeMutablePointer<QuickSpec>, _ part: UInt8, _ value: UInt16, _ add: Bool, _ bpms: UnsafePointer<UInt32>)
@_silgen_name("nu_quick_span")
private func quickSpan(_ quick: UnsafeMutablePointer<QuickSpec>, _ part: UInt8, _ from: UInt16, _ to: UInt16)
@_silgen_name("nu_quick_fit")
private func quickFit(_ bpm: Double, _ percent: Double, _ key: UInt8, _ quick: UnsafeMutablePointer<QuickSpec>)
@_silgen_name("nu_quick_center")
private func quickCenter(_ keys: UInt32) -> UInt8
@_silgen_name("nu_quick_read")
private func quickRead(_ text: UnsafePointer<UInt8>, _ size: Int, _ enter: Bool, _ names: UnsafePointer<UInt8>, _ length: Int, _ quick: UnsafeMutablePointer<QuickSpec>,
                       _ chosen: UnsafeMutablePointer<UInt8>, _ kinds: Int, _ rest: UnsafeMutablePointer<UInt8>) -> Int
@_silgen_name("nu_quick_draft")
private func quickDraft(_ ask: UnsafePointer<UInt8>, _ size: Int, _ out: UnsafeMutablePointer<UInt8>?, _ room: Int) -> Int

enum QuickPart: UInt8, CaseIterable {
    case bpm, key, rating, color, genre
    var name: String { ["BPM", "key", "rating", "color", "genre"][Int(rawValue)] }
}

struct QuickFilter: Equatable {
    var spec = QuickSpec()
    var genres = Set<String>()

    var parts: [QuickPart] { QuickPart.allCases.filter(has) }
    var on: Bool { self != QuickFilter() }

    func has(_ part: QuickPart) -> Bool {
        switch part {
        case .bpm: return spec.low > 0
        case .key: return spec.keys != 0
        case .rating: return spec.ratings != 0
        case .color: return spec.colors != 0
        case .genre: return !genres.isEmpty
        }
    }
    mutating func take(_ part: QuickPart, from other: QuickFilter = QuickFilter()) {
        switch part {
        case .bpm: (spec.low, spec.high) = (other.spec.low, other.spec.high)
        case .key: spec.keys = other.spec.keys
        case .rating: spec.ratings = other.spec.ratings
        case .color: spec.colors = other.spec.colors
        case .genre: genres = other.genres
        }
    }
    func over(_ other: QuickFilter) -> QuickFilter {
        parts.reduce(into: other) { $0.take($1, from: self) }
    }
}

struct QuickCounts: Equatable {
    static let tempos = 512, keys = 25, ratings = 6, colors = 9, places = tempos + keys + ratings + colors
    var all = [UInt32](repeating: 0, count: places)
    var rows = 0, left = 0

    func of(_ part: QuickPart, _ value: Int) -> Int {
        let at = [0, Self.tempos, Self.tempos + Self.keys, Self.tempos + Self.keys + Self.ratings, Self.places][Int(part.rawValue)] + value
        return all.indices.contains(at) ? Int(all[at]) : 0
    }
}

@MainActor final class QuickGlance: ObservableObject {
    struct Shown: Equatable { let words: String, count: Int }
    @Published fileprivate(set) var shown: Shown?
}

@MainActor final class QuickBar: ObservableObject {
    static let openKey = "studio.filterBar", halvesKey = "studio.filterHalves", rangeKey = "studio.match.range"

    @Published var open: Bool {
        didSet {
            guard open != oldValue else { return }
            if !lib.previews { UserDefaults.standard.set(open, forKey: Self.openKey) }
            glance.shown = nil
            if open { lib.refilter() }
        }
    }
    @Published private(set) var filter = QuickFilter()
    @Published private(set) var follows = Set<QuickPart>()
    @Published private(set) var counts = QuickCounts()
    @Published private(set) var cells = [QuickCell]()
    @Published private(set) var halves: Bool
    let glance = QuickGlance()
    private(set) var songs = [UInt32]()
    private(set) var last: QuickFilter?
    private(set) var held: (filter: QuickFilter, follows: Set<QuickPart>)?
    private var typed = QuickFilter()
    private unowned let lib: Library

    private var bpm = [UInt16](), key = [UInt8](), rating = [UInt8](), color = [UInt8](), genre = [UInt16]()
    private(set) var genres = [""]
    var spellings: [String: UInt8] { keyCodes }
    private var genreCodes = ["": UInt16(0)], keyCodes = [String: UInt8](), places = [String: UInt32]()
    private var whole = [BrowserEntry](), rows = [UInt32](), hits = [UInt32](), stale = true, forced = false

    init(_ lib: Library) {
        self.lib = lib
        let saved = UserDefaults.standard
        open = !lib.previews && saved.bool(forKey: Self.openKey)
        halves = lib.previews || saved.object(forKey: Self.halvesKey) as? Bool ?? true
    }

    var now: QuickFilter { typed.over(filter) }
    var active: Bool { filter.on || typed.on }
    var own: QuickFilter { follows.reduce(into: filter) { $0.take($1) } }

    private func code(_ name: String) -> UInt8 {
        if let code = keyCodes[name] { return code }
        var text = name
        let code = text.withUTF8 { quickKey($0.baseAddress, $0.count, 0) }
        keyCodes[name] = code
        return code
    }
    private func kind(_ name: String) -> UInt16 {
        if let code = genreCodes[name] { return code }
        let code = UInt16(clamping: genres.count)
        genres.append(name)
        genreCodes[name] = code
        return code
    }
    private func hundredths(_ bpm: Double) -> UInt16 { bpm.isFinite ? UInt16(clamping: Int((min(max(bpm, 0), 655) * 100).rounded())) : 0 }

    private func add(_ song: borrowing Song) -> UInt32 {
        let slot = UInt32(bpm.count)
        bpm.append(hundredths(song.tempo))
        key.append(code(song.key))
        rating.append(UInt8(clamping: song.rating))
        color.append(UInt8(clamping: song.color))
        genre.append(kind(song.genre))
        return slot
    }
    private func fill() {
        let tracks = lib.tracks
        places.reserveCapacity(tracks.count)
        for list in [\QuickBar.key, \.rating, \.color] { self[keyPath: list].reserveCapacity(tracks.count) }
        bpm.reserveCapacity(tracks.count)
        genre.reserveCapacity(tracks.count)
        tracks.values.withUnsafeBufferPointer { songs in
            for i in songs.indices { places[songs[i].id] = add(songs[i]) }
        }
    }
    private func slot(_ id: String) -> UInt32 {
        if let slot = places[id] { return slot }
        guard let song = lib.past.song(id) else { return .max }
        let slot = add(song)
        places[id] = slot
        return slot
    }

    func drop() {
        (bpm, key, rating, color, genre) = ([], [], [], [], [])
        (genres, genreCodes, places) = ([""], ["": 0], [:])
        stale = true
    }

    func renew(_ songs: [Song]) -> Bool {
        guard !places.isEmpty else { return false }
        var moved = false
        for song in songs {
            guard let slot = places[song.id].map(Int.init) else { continue }
            let next = (hundredths(song.tempo), code(song.key), UInt8(clamping: song.rating), UInt8(clamping: song.color), kind(song.genre))
            guard next != (bpm[slot], key[slot], rating[slot], color[slot], genre[slot]) else { continue }
            (bpm[slot], key[slot], rating[slot], color[slot], genre[slot]) = next
            moved = true
        }
        if moved { stale = true }
        return moved && (open || active)
    }

    private func run(_ rows: [UInt32], _ filter: QuickFilter, _ counts: inout [UInt32], _ hits: UnsafeMutablePointer<UInt32>?) -> Int {
        var spec = filter.spec
        spec.halves = halves ? 1 : 0
        let chosen = genres.map { filter.genres.contains($0) ? UInt8(1) : 0 }
        if counts.count != QuickCounts.places + genres.count { counts = [UInt32](repeating: 0, count: QuickCounts.places + genres.count) }
        return bpm.withUnsafeBufferPointer { bpm in
            key.withUnsafeBufferPointer { key in rating.withUnsafeBufferPointer { rating in color.withUnsafeBufferPointer { color in genre.withUnsafeBufferPointer { genre in
                var columns = QuickColumns(bpm: bpm.baseAddress, key: key.baseAddress, rating: rating.baseAddress, color: color.baseAddress, genre: genre.baseAddress, count: bpm.count)
                return quickSift(&columns, rows, rows.count, &spec, chosen, chosen.count, hits, &counts, counts.count)
            } } } }
        }
    }

    func list(_ entries: [BrowserEntry]) {
        whole = entries
        stale = true
    }

    func sift(_ all: [BrowserEntry], fresh: Bool = true) -> [BrowserEntry] {
        guard open || active || forced else {
            rows = []
            return all
        }
        if places.isEmpty { fill() }
        if stale {
            var found = [UInt32]()
            _ = run(whole.map { slot($0.track) }, QuickFilter(), &found, nil)
            songs = Array(found.prefix(QuickCounts.tempos))
            var next = [QuickCell](repeating: QuickCell(), count: QuickCounts.tempos)
            let size = quickAxis(songs, &next)
            cells = Array(next.prefix(size))
            stale = false
        }
        if fresh || rows.count != all.count { rows = all.map { slot($0.track) } }
        if hits.count < rows.count { hits = [UInt32](repeating: 0, count: rows.count) }
        var next = counts
        let filter = now
        let found = hits.withUnsafeMutableBufferPointer { run(rows, filter, &next.all, $0.baseAddress) }
        (next.rows, next.left) = (rows.count, max(0, found))
        if next != counts { counts = next }
        guard active, found >= 0 else { return all }
        return hits.withUnsafeBufferPointer { hits in (0..<found).map { all[Int(hits[$0])] } }
    }

    func near(_ place: Int) -> Int? {
        guard active, counts.left > 0 else { return nil }
        var low = 0, high = counts.left
        while low < high {
            let mid = (low + high) / 2
            if Int(hits[mid]) < place { low = mid + 1 } else { high = mid }
        }
        return min(low, counts.left - 1)
    }

    private func put(_ next: QuickFilter, _ stays: Set<QuickPart>) {
        guard next != filter || stays != follows else { return }
        filter = next
        follows = stays
        glance.shown = nil
        lib.refilter()
    }
    private func change(_ part: QuickPart, _ next: QuickFilter) { put(next, follows.subtracting([part])) }

    private func ready() {
        guard rows.isEmpty else { return }
        forced = true
        lib.refilter()
        forced = false
    }
    func result(_ part: QuickPart, _ value: Int, add: Bool = false) -> QuickFilter {
        var next = now
        quickPress(&next.spec, part.rawValue, UInt16(clamping: value), add, Array(counts.all.prefix(QuickCounts.tempos)))
        return next
    }
    func reach(_ part: QuickPart, _ from: Int, _ to: Int, over start: QuickFilter) -> QuickFilter {
        var next = start
        quickSpan(&next.spec, part.rawValue, UInt16(clamping: from), UInt16(clamping: to))
        return next
    }
    func press(_ part: QuickPart, _ value: Int, add: Bool = false) {
        settleWords()
        ready()
        change(part, result(part, value, add: add))
    }
    func begin() {
        settleWords()
        held = (filter, follows)
        glance.shown = nil
    }
    func drag(_ part: QuickPart, _ from: Int, _ to: Int) {
        guard let held else { return }
        change(part, reach(part, from, to, over: held.filter))
    }
    func finish() { held = nil }
    func toggle(_ genre: String) {
        var next = now
        if next.genres.remove(genre) == nil { next.genres.insert(genre) }
        settleWords()
        change(.genre, next)
    }
    func clear(_ part: QuickPart) {
        settleWords()
        var next = filter
        next.take(part)
        change(part, next)
    }
    func flipHalves() {
        halves.toggle()
        if !lib.previews { UserDefaults.standard.set(halves, forKey: Self.halvesKey) }
        lib.refilter()
    }

    func look(_ next: QuickFilter?, _ part: QuickPart = .bpm) {
        guard let next, next != now else {
            if glance.shown != nil { glance.shown = nil }
            return
        }
        var counts = [UInt32]()
        let shown = QuickGlance.Shown(words: words(part, next) ?? "Any \(part.name)", count: max(0, run(rows, next, &counts, nil)))
        if glance.shown != shown { glance.shown = shown }
    }

    var fitted: Bool { !follows.isEmpty }
    var deck: Deck? { lib.visible.first { $0.isMaster && $0.loaded } }
    private func fit(_ parts: Set<QuickPart>, over start: QuickFilter) -> QuickFilter {
        guard let deck, !parts.isEmpty else { return start }
        var found = QuickFilter()
        let percent = UserDefaults.standard.object(forKey: Self.rangeKey) as? Int ?? 6
        quickFit(deck.bpm * deck.rate, Double(percent), code(lib.masterKey), &found.spec)
        return parts.reduce(into: start) { $0.take($1, from: found) }
    }
    func toggleFit() {
        settleWords()
        if fitted { put(own, []) } else { put(fit([.bpm, .key], over: filter), [.bpm, .key]) }
    }
    func follow() {
        guard fitted, held == nil else { return }
        put(fit(follows, over: filter), follows)
    }

    func show(_ next: QuickFilter) {
        filter = fit(follows, over: follows.reduce(into: next) { $0.take($1, from: filter) })
        glance.shown = nil
    }
    func reset() {
        (filter, follows, typed, held) = (QuickFilter(), [], QuickFilter(), nil)
        glance.shown = nil
    }
    func clear() {
        settleWords()
        if filter.on { last = filter }
        reset()
        lib.unfilter()
    }
    func recall() {
        guard let last else { return }
        put(last, [])
    }
    func cancel() -> Bool {
        guard let was = held else { return false }
        held = nil
        put(was.filter, was.follows)
        return true
    }

    private func read(_ query: String, enter: Bool) -> (filter: QuickFilter, rest: String)? {
        guard query.contains(where: \.isNumber) else { return nil }
        if places.isEmpty { fill() }
        let text = Array(query.utf8), names = Array(genres.joined(separator: "\0").utf8)
        var found = QuickFilter(), chosen = [UInt8](repeating: 0, count: genres.count), rest = [UInt8](repeating: 0, count: text.count)
        let size = quickRead(text, text.count, enter, names, names.count, &found.spec, &chosen, chosen.count, &rest)
        guard size >= 0 else { return nil }
        found.genres = Set(chosen.indices.filter { chosen[$0] == 1 }.map { genres[$0] })
        return (found, String(decoding: rest.prefix(size), as: UTF8.self))
    }
    func words(typed query: String) -> String {
        let found = read(query, enter: false)
        typed = found?.filter ?? QuickFilter()
        return found?.rest ?? query
    }
    @discardableResult func enter() -> Bool {
        guard let found = read(lib.query, enter: true) else { return false }
        typed = QuickFilter()
        filter = found.filter.over(filter)
        follows.subtract(found.filter.parts)
        lib.query = found.rest
        lib.applyQuery()
        return true
    }
    private func settleWords() { if typed.on { enter() } }

    func words(_ part: QuickPart, _ filter: QuickFilter) -> String? {
        guard filter.has(part) else { return nil }
        let spec = filter.spec
        func bits(_ mask: UInt32) -> [Int] { (0..<32).filter { mask >> $0 & 1 == 1 } }
        switch part {
        case .bpm: return spec.low == spec.high ? "\(spec.low)" : "\(spec.low)–\(spec.high)"
        case .key:
            let center = quickCenter(spec.keys), keys = bits(spec.keys)
            if center > 0 { return Self.key(Int(center)) + "+" }
            if let whole = [(1, "Minor"), (13, "Major")].first(where: { keys == Array($0.0..<$0.0 + 12) }) { return whole.1 }
            return keys.count > 3 ? "\(keys.count) keys" : keys.map(Self.key).joined(separator: ", ")
        case .rating:
            let stars = bits(UInt32(spec.ratings)), low = stars[0], high = stars.last!
            return high == 0 ? "Not rated" : low == high ? "\(low)★" : high == 5 ? "\(low)★+" : "\(low)–\(high)★"
        case .color:
            let colors = TrackPalette.order.filter { spec.colors >> $0 & 1 == 1 }
            return colors.count > 2 ? "\(colors.count) colors" : colors.map { $0 == 0 ? "No color" : TrackPalette.names[$0] }.joined(separator: ", ")
        case .genre:
            let names = filter.genres.sorted()
            return names.count > 2 ? "\(names.count) genres" : names.map { $0.isEmpty ? "No genre" : $0 }.joined(separator: ", ")
        }
    }
    func words(_ filter: QuickFilter, _ follows: Set<QuickPart>) -> [String] {
        (follows.isEmpty ? [] : [follows.count == 2 ? "Fits deck" : "\(follows.contains(.key) ? "Key" : "BPM") fits deck"])
            + filter.parts.filter { !follows.contains($0) }.compactMap { words($0, filter) }
    }
    static func key(_ code: Int) -> String { CueKernel.label("\((code - 1) % 12 + 1)\(code > 12 ? "B" : "A")") }
    static func center(_ keys: UInt32) -> Int { Int(quickCenter(keys)) }

    nonisolated static func takes(_ column: BrowserColumn?) -> Bool {
        return [.bpm, .key, .rating, .color, .genre].contains(column)
    }
    func like(_ column: BrowserColumn?, _ song: Song) {
        switch column {
        case .bpm: if song.tempo > 0 { press(.bpm, Int(song.tempo.rounded())) }
        case .key: if code(song.key) > 0 { press(.key, Int(code(song.key))) }
        case .rating: press(.rating, song.rating)
        case .color: press(.color, song.color)
        case .genre: toggle(song.genre)
        default: break
        }
    }
}

extension Library {
    var sifted: Bool { quick.active || playFilter != "All" || !tagFilter.isEmpty }
    var sieve: [String] { quick.words(quick.now, quick.follows) + (filtered.isEmpty ? [] : [filtered]) }

    func siftBack() -> Bool {
        guard !paged else { return false }
        if quick.cancel() { return true }
        if sifted { quick.clear() } else if quick.open { quick.open = false } else { return false }
        return true
    }

    func smartFromFilter() {
        struct Reply: Decodable { let draft: SmartDraft, left: Bool, spelled: [String] }
        struct Ask: Encodable {
            let low, high: UInt16, keys: UInt32, colors: UInt16, ratings: UInt8, names: [String], codes: [UInt8], genres, others, tags: [String], every: Bool
        }
        let now = quick.now, spec = now.spec
        let keys = quick.spellings.sorted { $0.key < $1.key }
        let ask = Ask(low: spec.low, high: spec.high, keys: spec.keys, colors: spec.colors, ratings: spec.ratings, names: keys.map(\.key), codes: keys.map(\.value), genres: now.genres.sorted(),
                      others: quick.genres.filter { !now.genres.contains($0) }.sorted(), tags: tagFilter.ids.map(String.init), every: tagFilter.all)
        guard let text = try? JSONEncoder().encode(ask) else { return }
        let bytes = Array(text), size = quickDraft(bytes, bytes.count, nil, 0)
        var out = [UInt8](repeating: 0, count: size)
        guard size > 0, quickDraft(bytes, bytes.count, &out, size) == size, let reply = try? JSONDecoder().decode(Reply.self, from: Data(out)) else { return }
        let halved = spec.low > 0 && quick.halves
        let left = (halved ? ["half and double time"] : []) + (reply.spelled.isEmpty ? [] : ["tracks with the key written as \(reply.spelled.formatted(.list(type: .or)))"]) + (reply.left ? ["My Tag"] : []) + (playFilter == "All" ? [] : ["“\(playFilter)”"]) + (query.isEmpty ? [] : ["the search text"])
        let said = (left.isEmpty ? [] : ["The rules leave out \(left.formatted(.list(type: .and)))."])
            + (reply.draft.all && spec.keys.nonzeroBitCount > 1 ? ["Rekordbox has no rule for several keys, so these name the keys to leave out."] : [])
        SmartSheet.note = said.joined(separator: " ")
        SmartSheet.left[""] = nil
        smartEdit(nil, from: reply.draft)
    }

    func playlistFromFilter() {
        var seen = Set<String>()
        PlaylistDraft.ids = rows.filter { tracks[$0] != nil && seen.insert($0).inserted }
        panel = .create
    }
}
