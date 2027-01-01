import Foundation

@_silgen_name("nu_journal_settle")
private func journalSettle(_ journal: UnsafePointer<UInt8>, _ length: Int, _ bases: UnsafePointer<UInt8>, _ count: Int,
                           _ size: UnsafeMutablePointer<Int>) -> UnsafeMutablePointer<UInt8>?
@_silgen_name("nu_journal_rows")
private func journalRows(_ input: UnsafePointer<UInt8>, _ length: Int, _ size: UnsafeMutablePointer<Int>) -> UnsafeMutablePointer<UInt8>?
@_silgen_name("nu_journal_append")
private func journalAppend(_ path: UnsafePointer<UInt8>?, _ length: Int, _ rows: UnsafePointer<UInt8>?, _ count: Int,
                           _ size: UnsafeMutablePointer<UInt64>) -> Int32
@_silgen_name("nu_journal_keep")
private func journalKeep(_ path: UnsafePointer<UInt8>?, _ length: Int)
@_silgen_name("nu_journal_end")
private func journalEnd(_ input: UnsafePointer<UInt8>, _ length: Int) -> Int
@_silgen_name("nu_journal_release")
private func journalRelease(_ data: UnsafeMutablePointer<UInt8>, _ size: Int)

enum EditGroup: String, CaseIterable {
    case cues, genre, color, title, artist, key, released, rating, comment, analysisNote, artOverride
    case album, albumArtist, remixer, label, year, track, disc, originalArtist, composer, lyricist, subtitle, isrc

    func same(_ a: Song, _ b: Song) -> Bool {
        switch self {
        case .cues: return a.sameCues(b) && (a.manualColors ?? [:]) == (b.manualColors ?? [:]) && (a.gridless == true) == (b.gridless == true)
        case .genre: return a.genre == b.genre
        case .color: return a.color == b.color && a.style == b.style
        case .title: return a.title == b.title
        case .artist: return a.artist == b.artist
        case .key: return a.key == b.key
        case .released: return a.released == b.released
        case .rating: return a.rating == b.rating
        case .comment: return a.comment == b.comment
        case .analysisNote: return a.analysisNote == b.analysisNote
        case .artOverride: return a.artOverride == b.artOverride
        case .album: return a.album == b.album
        case .year, .track, .disc: return number.map { a[keyPath: $0] == b[keyPath: $0] } ?? true
        default: return text.map { a[keyPath: $0] ?? "" == b[keyPath: $0] ?? "" } ?? true
        }
    }

    func bare(_ a: Song) -> Bool {
        switch self {
        case .cues: a.hot.isEmpty && a.memory.isEmpty
        case .genre: a.genre.isEmpty
        case .color: a.color == 0
        case .title: a.title.isEmpty || a.unnamed
        case .artist: a.artist.isEmpty
        case .key: a.key.isEmpty
        case .released: a.released.isEmpty
        case .rating: a.rating == 0
        case .comment: a.comment?.isEmpty ?? true
        case .analysisNote: a.analysisNote?.isEmpty ?? true
        case .artOverride: a.artOverride == nil
        case .album: a.album.isEmpty
        case .year, .track, .disc: number.map { a[keyPath: $0] ?? 0 == 0 } ?? true
        default: text.map { a[keyPath: $0]?.isEmpty ?? true } ?? true
        }
    }

    func copy(_ from: Song, to song: inout Song) {
        switch self {
        case .cues:
            if song.gridless != nil || from.gridless != true {
                (song.bpm, song.first) = (from.bpm, from.first)
                if song.gridless != nil { song.gridless = from.gridless ?? false }
            }
            song.hot = from.hot; song.memory = from.memory
            song.pinkHot = from.pinkHot; song.pinkMemory = from.pinkMemory; song.manualColors = from.manualColors
            song.cueColors = from.cueColors; song.setLoops(from.loops); song.beats = from.beats
        case .genre: song.genre = from.genre
        case .color: song.color = from.color; song.style = from.style
        case .title: song.title = from.title; song.untitled = from.untitled
        case .artist: song.artist = from.artist
        case .key: song.key = from.key
        case .released: song.released = from.released
        case .rating: song.rating = from.rating
        case .comment: song.comment = from.comment
        case .analysisNote: song.analysisNote = from.analysisNote
        case .artOverride: song.artOverride = from.artOverride
        case .album: song.album = from.album
        case .year, .track, .disc: if let number { song[keyPath: number] = from[keyPath: number] }
        default: if let text { song[keyPath: text] = from[keyPath: text] }
        }
    }
}

extension Song {
    var recording: (String, String, String) { (id, uuid, path) }

    func sameLayout(_ other: Song) -> Bool {
        bpm == other.bpm && first == other.first && hot == other.hot && memory == other.memory
            && Set(pinkHot) == Set(other.pinkHot) && pinkMemory == other.pinkMemory && beats == other.beats
    }
    func sameCues(_ other: Song) -> Bool { sameLayout(other) && cueColors == other.cueColors && loops == other.loops }
}

/// A library snapshot with the saved edits placed on it, ready to show.
struct LibraryUpdate: @unchecked Sendable {
    var plain, whole: LibrarySource
    var moves = [AddedMove](), turn: UInt64 = 0, live = Set<String>()
    var source: LibrarySource
    var original, tracks: TrackTable<Song>
    var cut = RemovalCut(), aside = [String: Song]()
    let held: [String: [String]]
    let edits: Int
    var changed = Set<String>()
    var added = 0
    var smart: SmartStore?
    var mytags: MyTagStore?

    init(_ source: LibrarySource, _ history: [Revision], journal: Data? = nil) throws {
        (plain, whole) = (source, source)
        self.source = source
        edits = history.count
        let base = TrackTable(source.places, source.tracks)
        var tracks = base, held = [String: [String]]()
        let touched = Set(history.map(\.original.id)).compactMap { base[$0] }
        if !touched.isEmpty {
            let encoder = JSONEncoder(), rows = try journal ?? encoder.encode(history), bases = try encoder.encode(touched)
            var size = 0
            let found = rows.withUnsafeBytes { rows in
                bases.withUnsafeBytes { bases in
                    journalSettle(rows.bindMemory(to: UInt8.self).baseAddress!, rows.count,
                                  bases.bindMemory(to: UInt8.self).baseAddress!, bases.count, &size)
                }
            }
            guard let found else { throw CocoaError(.fileReadCorruptFile) }
            struct Outcome: Decodable { let id: String, take: [String: Int], held: [String], loops: CueLoops? }
            let report = Data(bytesNoCopy: found, count: size, deallocator: .custom { _, _ in journalRelease(found, size) })
            for outcome in try JSONDecoder().decode([Outcome].self, from: report) {
                for (name, row) in outcome.take {
                    guard let group = EditGroup(rawValue: name), history.indices.contains(row) else { continue }
                    group.copy(history[row].proposed, to: &tracks[outcome.id]!)
                    if group == .cues {
                        tracks[outcome.id]!.cueLoops = outcome.loops ?? history[row].proposed.cueLoops
                        if let own = base[outcome.id], let now = tracks[outcome.id], now.bpm != own.bpm || now.first != own.first || now.beats != nil { tracks[outcome.id]!.varies = nil }
                        tracks[outcome.id]!.follow()
                    }
                }
                if !outcome.held.isEmpty { held[outcome.id] = outcome.held }
            }
        }
        original = base
        self.tracks = tracks
        self.held = held
    }

    mutating func compare(_ old: TrackTable<Song>) {
        for (id, song) in tracks where old[id] != song {
            changed.insert(id)
            if old[id] == nil { added += 1 }
        }
        for id in old.keys where tracks[id] == nil { changed.insert(id) }
    }
}

private struct Loose<T: Decodable>: Decodable {
    let value: T?
    init(from decoder: Decoder) { value = try? T(from: decoder) }
}

/// One array in one file. Another copy of the app may have written to it in the meantime.
struct SharedFile {
    private struct Mark: Equatable {
        let inode: UInt64, size: Int64, seconds, nanos: Int
        init?(_ url: URL) {
            var s = stat()
            guard stat(url.path, &s) == 0 else { return nil }
            (inode, size, seconds, nanos) = (s.st_ino, s.st_size, s.st_mtimespec.tv_sec, s.st_mtimespec.tv_nsec)
        }
    }
    let url: URL
    private var mark: Mark?
    private var known = UInt64.max
    private(set) var blocked = false
    private static let settling = DispatchQueue(label: "nu.studio.settle", qos: .utility)

    init(_ url: URL) { self.url = url }

    private static func held(_ url: URL, inside: Bool = false) -> String {
        (inside ? "your " : "Your ") + (url.lastPathComponent == "playlists.json" ? "own playlists" : "track edits")
    }
    private static func shut(_ url: URL) -> String { "\(held(url)) cannot be opened, so new changes are not saved. Restore a backup under Settings › Library › Files and backups." }

    private static func alone<T>(_ url: URL, _ how: Int32, _ body: () throws -> T) throws -> T {
        let lock = Darwin.open(url.deletingLastPathComponent().appendingPathComponent(".\(url.lastPathComponent).lock").path,
                               O_RDWR | O_CLOEXEC | (how == LOCK_EX ? O_CREAT : 0), 0o600)
        guard lock >= 0 else {
            if how == LOCK_SH && errno == ENOENT { return try body() }
            throw NSError(domain: NSPOSIXErrorDomain, code: Int(errno))
        }
        defer { close(lock) }
        guard flock(lock, how) == 0 else { throw NSError(domain: NSPOSIXErrorDomain, code: Int(errno)) }
        return try body()
    }

    mutating func append(_ rows: Data) throws -> Bool {
        guard !blocked else { throw CocoaError(.fileWriteNoPermission) }
        var path = url.path, size = known
        func add() -> Int32 {
            path.withUTF8 { path in
                rows.withUnsafeBytes { journalAppend(path.baseAddress, path.count, $0.bindMemory(to: UInt8.self).baseAddress, $0.count, &size) }
            }
        }
        var error = add()
        if error == EACCES || error == EPERM, chmod(url.path, 0o600) == 0 { error = add() }
        if error == ENOENT { return false }
        if error == EINVAL { throw CocoaError(.fileReadCorruptFile) }
        guard error == 0 else {
            let code: CocoaError.Code
            switch error {
            case ENOSPC, EDQUOT: code = .fileWriteOutOfSpace
            case EACCES, EPERM: code = .fileWriteNoPermission
            case EROFS: code = .fileWriteVolumeReadOnly
            default: code = .fileWriteUnknown
            }
            throw CocoaError(code, userInfo: [NSFilePathErrorKey: url.path, NSURLErrorKey: url,
                                              NSUnderlyingErrorKey: NSError(domain: NSPOSIXErrorDomain, code: Int(error))])
        }
        known = size
        Self.settling.async { [url] in
            var path = url.path
            path.withUTF8 { journalKeep($0.baseAddress, $0.count) }
        }
        return true
    }

    mutating func read<T: Decodable>(_ type: T.Type, unfinished: Bool = false) -> (rows: [T], bytes: Data?, note: String?) {
        let disk: (Mark, Data?)?
        do { disk = try Self.alone(url, LOCK_SH) { Mark(url).map { ($0, try? Data(contentsOf: url)) } } }
        catch {
            blocked = true
            return ([], nil, Self.shut(url))
        }
        guard let disk else { return ([], nil, nil) }
        mark = disk.0
        guard let bytes = disk.1 else {
            blocked = true
            return ([], nil, Self.shut(url))
        }
        if let rows = try? JSONDecoder().decode([T].self, from: bytes) {
            known = UInt64(bytes.count)
            return (rows, bytes, nil)
        }
        let stem = url.deletingPathExtension().lastPathComponent + ".damaged-\(mark!.seconds)"
        var name = stem + ".json"
        func keep() -> Bool {
            let kept = url.deletingLastPathComponent().appendingPathComponent(name)
            if (try? bytes.write(to: kept, options: .withoutOverwriting)) != nil || (try? Data(contentsOf: kept)) == bytes { return true }
            name = stem + "-\(UUID().uuidString).json"
            return (try? bytes.write(to: url.deletingLastPathComponent().appendingPathComponent(name), options: .withoutOverwriting)) != nil
        }
        let end = unfinished ? bytes.withUnsafeBytes { raw in raw.bindMemory(to: UInt8.self).baseAddress.map { journalEnd($0, raw.count) } ?? 0 } : 0
        if end > 0, let rows = try? JSONDecoder().decode([T].self, from: bytes.prefix(end)) {
            known = .max
            _ = keep()
            return (rows, Data(bytes.prefix(end)), nil)
        }
        var size = 0
        let found = bytes.withUnsafeBytes { raw in raw.bindMemory(to: UInt8.self).baseAddress.flatMap { journalRows($0, raw.count, &size) } }
        var rows = [T]()
        if let found {
            rows = ((try? JSONDecoder().decode([Loose<T>].self, from: Data(bytes: found, count: size))) ?? []).compactMap(\.value)
            journalRelease(found, size)
        }
        if !keep() {
            blocked = true
            return (rows, nil, "\(Self.held(url)) are damaged, so new changes are not saved. Restore a backup under Settings › Library › Files and backups.")
        }
        return (rows, nil, "The file with \(Self.held(url, inside: true)) was damaged. \(rows.count.formatted()) \(rows.count == 1 ? "entry was" : "entries were") recovered. The old file is kept in the data folder.")
    }

    /// build receives the file's bytes only when another copy has changed it.
    mutating func write(_ build: (Data?) throws -> Data) throws -> Data {
        guard !blocked else { throw CocoaError(.fileWriteNoPermission) }
        return try Self.alone(url, LOCK_EX) {
            let now = Mark(url)
            let bytes = try build(now == nil || now == mark ? nil : try Data(contentsOf: url))
            try bytes.write(to: url, options: .atomic)
            mark = Mark(url)
            known = UInt64(bytes.count)
            return bytes
        }
    }
}
