import AppKit
import StudioKit

enum BrowserColumn: String, CaseIterable {
    case position, preview, art, title, artist, composer, album, trackNumber, disc, label, genre
    case color, comments, myTag
    case rating, plays, last, key, bpm, hotCues, release, year, added, created, time
    case fileType, size, bitrate, sampleRate, bitDepth, fileName, location, tag

    static let menu = shown
    private static let shown: [BrowserColumn] = [.preview, .art, .title, .release, .artist, .genre, .comments, .size, .disc, .trackNumber, .bpm, .rating,
                                        .composer, .time, .fileType, .year, .label, .key, .sampleRate, .bitrate, .bitDepth, .fileName, .location,
                                        .added, .created, .hotCues, .color, .plays, .last, .myTag, .album, .tag]

    var name: String {
        switch self {
        case .position: return "#"
        case .preview: return "Preview"
        case .art: return "Cover"
        case .title: return "Track title"
        case .artist: return "Artist"
        case .album: return "Album"
        case .label: return "Label"
        case .genre: return "Genre"
        case .color: return "Color"
        case .comments: return "Comments"
        case .rating: return "Rating"
        case .key: return "Key"
        case .bpm: return "BPM"
        case .hotCues: return "Hot cues"
        case .release: return "Release date"
        case .year: return "Year"
        case .time: return "Time"
        case .fileType: return "File type"
        case .fileName: return "File name"
        case .location: return "Location"
        case .tag: return "Tag List"
        case .added: return "Date added"
        case .created: return "Date created"
        case .plays: return "Play count"
        case .last: return "Last played"
        case .myTag: return "My Tag"
        case .trackNumber: return "Track number"
        case .disc: return "Disc"
        case .bitrate: return "Bitrate"
        case .sampleRate: return "Sample rate"
        case .bitDepth: return "Bit depth"
        case .size: return "Size"
        case .composer: return "Composer"
        }
    }

    var heading: String {
        switch self {
        case .art: return "Cover"
        case .tag: return ""
        case .added: return "Added"
        case .created: return "Created"
        case .trackNumber: return "Track"
        default: return name
        }
    }

    var sort: String? {
        switch self {
        case .position: return "Order"
        case .title: return "Title"
        case .preview, .hotCues, .tag: return nil
        case .release: return "Release"
        default: return name
        }
    }

    var field: BrowserField? {
        switch self {
        case .title: return .title
        case .artist: return .artist
        case .genre: return .genre
        case .comments: return .comments
        case .key: return .key
        case .bpm: return .bpm
        case .release: return .release
        default: return nil
        }
    }

    var factual: Bool {
        switch self {
        case .added, .created, .plays, .last, .myTag, .trackNumber, .disc, .bitrate, .sampleRate, .bitDepth, .size, .composer: return true
        default: return false
        }
    }

    var fixed: Bool { [.position, .art, .tag].contains(self) }

    var share: CGFloat {
        switch self {
        case .title: return 0.32
        case .artist, .album, .composer: return 0.22
        case .comments, .fileName: return 0.25
        case .location: return 0.21
        case .label: return 0.16
        default: return 0
        }
    }

    func width(_ available: CGFloat, fill: Bool) -> CGFloat {
        switch self {
        case .position: return 36
        case .preview: return available >= 1800 ? 248 : available >= 1450 ? 208 : available >= 1220 ? 176 : 136
        case .art: return fill ? 56 : 35
        case .genre: return 72
        case .myTag, .sampleRate: return 84
        case .color: return 72
        case .rating: return 85
        case .key: return 52
        case .bpm: return 58
        case .hotCues: return 104
        case .release: return 90
        case .plays: return 76
        case .added, .created, .last: return 82
        case .year, .time, .trackNumber, .disc: return 44
        case .fileType, .size: return 64
        case .bitDepth: return 68
        case .bitrate: return 76
        default: return 14
        }
    }

    var range: ClosedRange<CGFloat> {
        switch self {
        case .preview: return 96...480
        case .title: return 72...1200
        case .artist, .composer, .album, .label, .comments, .fileName, .location: return 48...1200
        case .rating: return 85...400
        case .genre, .color, .release, .added, .created, .last, .myTag, .hotCues: return 40...400
        default: return 32...400
        }
    }
}

struct BrowserArrangement: Equatable {
    static let key = "studio.columns"
    static let standard: [BrowserColumn] = [.position, .preview, .art, .title, .artist, .genre, .comments, .rating, .key, .bpm,
                                            .release, .time, .location, .tag]
    private(set) var columns = standard
    private(set) var widths = [BrowserColumn: CGFloat]()

    private struct Saved: Codable {
        let columns: [String]
        let widths: [String: Double]?
    }

    init() {}

    init(_ data: Data?) {
        guard let data, let saved = try? JSONDecoder().decode(Saved.self, from: data) else { return }
        var found = [BrowserColumn]()
        for name in saved.columns {
            if let column = BrowserColumn(rawValue: name), !found.contains(column) { found.append(column) }
        }
        guard !found.isEmpty else { return }
        columns = [.position] + found.filter { $0 != .position }
        if !columns.contains(.title) { insert(.title) }
        for (name, width) in saved.widths ?? [:] {
            if let column = BrowserColumn(rawValue: name) { resize(column, to: width) }
        }
    }

    var data: Data? {
        try? JSONEncoder().encode(Saved(columns: columns.map(\.rawValue),
                                        widths: Dictionary(uniqueKeysWithValues: widths.map { ($0.key.rawValue, Double($0.value)) })))
    }

    private mutating func insert(_ column: BrowserColumn) {
        let all = BrowserColumn.allCases, rank = all.firstIndex(of: column)!
        columns.insert(column, at: columns.firstIndex { all.firstIndex(of: $0)! > rank } ?? columns.count)
    }

    mutating func lend(_ column: BrowserColumn) { columns.insert(column, at: 1) }

    mutating func toggle(_ column: BrowserColumn) {
        guard column != .position, column != .title else { return }
        if let i = columns.firstIndex(of: column) { columns.remove(at: i) } else { insert(column) }
    }

    mutating func move(_ column: BrowserColumn, to gap: Int) {
        guard column != .position, let from = columns.firstIndex(of: column) else { return }
        let to = min(max(gap, 1), columns.count)
        columns.remove(at: from)
        columns.insert(column, at: to > from ? to - 1 : to)
    }

    mutating func resize(_ column: BrowserColumn, to width: CGFloat) {
        guard !column.fixed, width.isFinite else { return }
        widths[column] = min(max(width.rounded(), column.range.lowerBound), column.range.upperBound)
    }

    mutating func release() { widths = [:] }
}

struct BrowserSpans: Equatable {
    static let gap: CGFloat = 7, inset: CGFloat = 12
    let columns: [BrowserColumn]
    let x, width: [CGFloat]
    let total: CGFloat
    let fill, factual: Bool

    init(_ shape: BrowserArrangement, available: CGFloat, fill: Bool) {
        let list = shape.columns
        columns = list
        self.fill = fill
        factual = list.contains { $0.factual }
        var sizes = list.map { column -> CGFloat? in
            column.fixed ? column.width(available, fill: fill)
                : shape.widths[column] ?? (column.share > 0 ? nil : column.width(available, fill: fill))
        }
        let open = sizes.indices.filter { sizes[$0] == nil }
        let shares = open.reduce(0) { $0 + list[$1].share }
        let taken = Self.inset * 2 + Self.gap * CGFloat(list.count - 1) + sizes.reduce(0) { $0 + ($1 ?? 0) }
        let room = max((360 * shares).rounded(), available - taken)
        var left = room
        for i in open {
            let size = i == open.last ? left : floor(room * list[i].share / shares)
            sizes[i] = size
            left -= size
        }
        let known = sizes.map { $0! }
        var edge = Self.inset
        width = known
        x = known.map { value in
            defer { edge += value + Self.gap }
            return edge
        }
        total = edge - Self.gap + Self.inset
    }

    func rect(_ column: BrowserColumn, height: CGFloat) -> CGRect? {
        columns.firstIndex(of: column).map { CGRect(x: x[$0], y: 0, width: width[$0], height: height) }
    }

    func column(_ at: CGFloat) -> BrowserColumn? {
        x.indices.first { at >= x[$0] && at < x[$0] + width[$0] }.map { columns[$0] }
    }

    func edge(_ i: Int) -> CGFloat { x[i] + width[i] + Self.gap / 2 }
}

extension TrackFacts {
    func text(_ column: BrowserColumn) -> String {
        switch column {
        case .added: return added ?? ""
        case .created: return created ?? ""
        case .myTag: return tags ?? ""
        case .composer: return composer ?? ""
        case .plays: return plays.map { "\($0)" } ?? ""
        case .last: return last ?? ""
        case .trackNumber: return track.map { "\($0)" } ?? ""
        case .disc: return disc.map { "\($0)" } ?? ""
        case .bitrate: return bitrate.map { "\($0) kbps" } ?? ""
        case .sampleRate: return rate.map { (Double($0) / 1000).formatted(.number.precision(.fractionLength(0...2))) + " kHz" } ?? ""
        case .bitDepth: return depth.map { "\($0) bit" } ?? ""
        case .size: return size.map { Region.spaced(String(format: "%.1f", Double($0) / 1_000_000)) + " MB" } ?? ""
        default: return ""
        }
    }
}
