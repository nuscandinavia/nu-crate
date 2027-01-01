import Foundation

struct TextRanks {
    private(set) var sorted: [String]
    private(set) var rank: [String: Int32]
    private let before: @Sendable (String, String) -> Bool

    static let natural: @Sendable (String, String) -> Bool = { $0.localizedStandardCompare($1) == .orderedAscending }

    static let literal: @Sendable (String, String) -> Bool = { $0 < $1 }

    init(_ values: [String], _ before: @escaping @Sendable (String, String) -> Bool) {
        self.before = before
        sorted = Self.sort(Array(Set(values)), before)
        rank = [:]
        number()
    }

    init(_ values: [String], near: [String], _ before: @escaping @Sendable (String, String) -> Bool) {
        var left = Set(values), kept = [String](), loose = [String]()
        let limit = min(256, values.count / 8)
        kept.reserveCapacity(left.count)
        for name in near where left.remove(name) != nil {
            guard let last = kept.last, before(name, last) else { kept.append(name); continue }
            if kept.count < 2 || !before(name, kept[kept.count - 2]) {
                loose.append(last)
                kept[kept.count - 1] = name
            } else { loose.append(name) }
            if loose.count > limit { break }
        }
        guard loose.count + left.count <= limit else { self = TextRanks(values, before); return }
        self.before = before
        sorted = kept
        rank = [:]
        number()
        if !loose.isEmpty || !left.isEmpty { insert(loose + left) }
    }

    private mutating func number() {
        rank.removeAll(keepingCapacity: true)
        rank.reserveCapacity(sorted.count)
        var next: Int32 = 0
        for i in sorted.indices {
            if i > 0, before(sorted[i - 1], sorted[i]) { next += 1 }
            rank[sorted[i]] = next
        }
    }

    mutating func insert(_ values: [String]) {
        for value in values where rank[value] == nil {
            var low = 0, high = sorted.count
            while low < high {
                let middle = (low + high) / 2
                if before(value, sorted[middle]) { high = middle } else { low = middle + 1 }
            }
            sorted.insert(value, at: low)
            rank[value] = 0
        }
        number()
    }

    private static func sort(_ values: [String], _ before: @escaping @Sendable (String, String) -> Bool) -> [String] {
        guard values.count >= 1024 else { return values.sorted(by: before) }
        let parts = 8, size = (values.count + parts - 1) / parts
        var runs = (0..<parts).map { Array(values[min(values.count, $0 * size)..<min(values.count, ($0 + 1) * size)]) }
        runs = parallel(runs.count) { [runs] in runs[$0].sorted(by: before) }
        while runs.count > 1 {
            runs = parallel(runs.count / 2) { [runs] in merge(runs[$0 * 2], runs[$0 * 2 + 1], before) }
        }
        return runs[0]
    }

    private static func parallel(_ count: Int, _ work: @escaping @Sendable (Int) -> [String]) -> [[String]] {
        var out = [[String]](repeating: [], count: count)
        out.withUnsafeMutableBufferPointer { buffer in
            nonisolated(unsafe) let slots = buffer
            DispatchQueue.concurrentPerform(iterations: count) { slots[$0] = work($0) }
        }
        return out
    }

    private static func merge(_ a: [String], _ b: [String], _ before: (String, String) -> Bool) -> [String] {
        var out = [String](), i = 0, j = 0
        out.reserveCapacity(a.count + b.count)
        while i < a.count, j < b.count {
            if before(b[j], a[i]) { out.append(b[j]); j += 1 } else { out.append(a[i]); i += 1 }
        }
        out.append(contentsOf: a[i...])
        out.append(contentsOf: b[j...])
        return out
    }
}

private struct OrderHints {
    private static let head = Data("NUORDER1".utf8)
    private let url: URL?
    private(set) var columns = [[UInt32]]()

    init(_ url: URL?) {
        self.url = url
        guard let url, let data = try? Data(contentsOf: url), data.starts(with: Self.head), data.count % 4 == 0 else { return }
        let words = data.dropFirst(Self.head.count).withUnsafeBytes { raw in
            (0..<raw.count / 4).map { UInt32(littleEndian: raw.loadUnaligned(fromByteOffset: $0 * 4, as: UInt32.self)) }
        }
        var at = 0
        while at < words.count {
            let end = at + 1 + Int(words[at])
            guard end <= words.count else { columns = []; return }
            columns.append(Array(words[at + 1..<end]))
            at = end
        }
    }

    mutating func save(_ next: [[UInt32]]) {
        guard let url, next != columns else { return }
        let words = next.flatMap { [UInt32($0.count)] + $0 }.map(\.littleEndian)
        try? (Self.head + words.withUnsafeBytes { Data($0) }).write(to: url, options: .atomic)
    }
}

@MainActor final class BrowserOrdering {
    private var cache = [String: TextRanks]()
    private var locale = Locale.current.identifier
    private nonisolated static let warmed: [(String, @Sendable (Song) -> String)] = [
        ("Title", { $0.title }), ("Artist", { $0.artist }), ("Album", { $0.album }),
        ("Label", { $0.label ?? "" }), ("Comments", { $0.comment ?? "" }), ("Location", { $0.path })]

    func warm(_ tracks: [Song], saved: URL? = nil) {
        DispatchQueue.global(qos: .utility).async { [weak self] in
            var hints = OrderHints(saved), next = [[UInt32]](), found = [UInt32: Int](minimumCapacity: tracks.count)
            if saved != nil { for (n, song) in tracks.enumerated() { if let id = UInt32(song.id) { found[id] = n } } }
            for (n, (column, text)) in Self.warmed.enumerated() {
                let near = hints.columns.indices.contains(n) ? hints.columns[n].compactMap { found[$0].map { text(tracks[$0]) } } : []
                let ranks = TextRanks(tracks.map(text), near: near, TextRanks.natural)
                DispatchQueue.main.async {
                    guard let self, self.cache[column] == nil else { return }
                    self.cache[column] = ranks
                }
                guard saved != nil else { continue }
                var owner = [String: UInt32](minimumCapacity: ranks.sorted.count)
                for song in tracks { if let id = UInt32(song.id), owner[text(song)] == nil { owner[text(song)] = id } }
                next.append(ranks.sorted.compactMap { owner[$0] })
            }
            hints.save(next)
        }
    }

    func text(_ values: [String], _ column: String) -> [Double] {
        let current = Locale.current.identifier
        if current != locale { locale = current; cache.removeAll() }
        let plain = column == "Genre" || column == "Release"
        if plain || column == "Key" { return keys(values, TextRanks(values, plain ? TextRanks.literal : TextRanks.natural)) }
        guard var ranks = cache.removeValue(forKey: column) else {
            let ranks = TextRanks(values, TextRanks.natural)
            if values.count >= 1024 { cache[column] = ranks }
            return keys(values, ranks)
        }
        let missing = values.filter { ranks.rank[$0] == nil }
        if missing.count > 256 { ranks = TextRanks(ranks.sorted + missing, TextRanks.natural) }
        else if !missing.isEmpty { ranks.insert(missing) }
        cache[column] = ranks
        return keys(values, ranks)
    }

    private func keys(_ values: [String], _ ranks: TextRanks) -> [Double] { values.map { Double(ranks.rank[$0] ?? 0) } }

    static func arrange(_ entries: [BrowserEntry], _ keys: [Double], descending: Bool) -> [BrowserEntry] {
        let order = Array(entries.indices).sorted { (l: Int, r: Int) -> Bool in
            if keys[l] != keys[r] { return descending ? keys[l] > keys[r] : keys[l] < keys[r] }
            return l < r
        }
        return order.map { entries[$0] }
    }
}
