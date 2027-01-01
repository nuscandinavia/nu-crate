import Foundation

struct FurtherTags: Decodable {
    let l, x, o, w, y, u, i: String?
    let e, n, d: Int?

    func on(_ song: Song) -> Song {
        func word(_ own: String?, _ known: String?) -> String? { (own ?? known).flatMap { $0.isEmpty ? nil : $0 } }
        func count(_ own: Int?, _ known: Int?) -> Int? { (own ?? known).flatMap { $0 > 0 ? $0 : nil } }
        var song = song
        song.albumArtist = word(song.albumArtist, l); song.remixer = word(song.remixer, x); song.originalArtist = word(song.originalArtist, o)
        song.composer = word(song.composer, w); song.lyricist = word(song.lyricist, y); song.subtitle = word(song.subtitle, u)
        song.isrc = word(song.isrc, i)
        song.year = count(song.year, e); song.track = count(song.track, n); song.disc = count(song.disc, d)
        return song
    }
}

extension EditGroup {
    static let further: [EditGroup] = [.album, .albumArtist, .remixer, .label, .year, .track, .disc, .originalArtist, .composer, .lyricist, .subtitle, .isrc]

    var further: String? {
        switch self {
        case .album: return "Album"
        case .albumArtist: return "Album artist"
        case .remixer: return "Remixer"
        case .label: return "Label"
        case .year: return "Year"
        case .track: return "Track number"
        case .disc: return "Disc"
        case .originalArtist: return "Original artist"
        case .composer: return "Composer"
        case .lyricist: return "Lyricist"
        case .subtitle: return "Mix name"
        case .isrc: return "ISRC"
        default: return nil
        }
    }
    var text: WritableKeyPath<Song, String?>? {
        switch self {
        case .albumArtist: return \.albumArtist
        case .remixer: return \.remixer
        case .label: return \.label
        case .originalArtist: return \.originalArtist
        case .composer: return \.composer
        case .lyricist: return \.lyricist
        case .subtitle: return \.subtitle
        case .isrc: return \.isrc
        default: return nil
        }
    }
    var file: String? { further == nil ? nil : rawValue.lowercased() }
    var number: WritableKeyPath<Song, Int?>? {
        switch self {
        case .year: return \.year
        case .track: return \.track
        case .disc: return \.disc
        default: return nil
        }
    }
}

extension Song {
    static func year(of day: String) -> Int? { day.count >= 4 ? Int(day.prefix(4)).flatMap { $0 > 0 ? $0 : nil } : nil }
    var shownYear: Int? { year ?? Self.year(of: released) }

    mutating func followRelease(_ before: Song) {
        guard released != before.released, released.count >= 10, year == before.year, let new = Self.year(of: released),
              before.year == nil || before.year == Self.year(of: before.released) else { return }
        year = new
    }
    func sameFurther(_ other: Song) -> Bool { EditGroup.further.allSatisfy { $0.same(self, other) } }

    func furtherEdits(_ after: Song) -> [String] {
        EditGroup.further.filter { !$0.same(self, after) && !($0 == .year && released != after.released) }.compactMap(\.further)
    }
    func furtherText(_ group: EditGroup) -> String {
        group == .album ? album : group.text.flatMap { self[keyPath: $0] } ?? group.number.flatMap { self[keyPath: $0] }.map(String.init) ?? ""
    }
    private func furtherTexts(_ name: KeyPath<EditGroup, String?>) -> [String: String] {
        Dictionary(uniqueKeysWithValues: EditGroup.further.compactMap { group in group[keyPath: name].map { ($0, furtherText(group)) } })
    }
    var furtherInfo: [String: String] { furtherTexts(\.further) }
    var fileTags: [String: String] { furtherTexts(\.file) }

    mutating func takeFurther(_ set: [String: String]) {
        for group in EditGroup.further { if let name = group.file, let value = set[name] { putFurther(value, group) } }
    }
    mutating func putFurther(_ value: String, _ group: EditGroup) {
        if group == .album { album = value }
        if let text = group.text { self[keyPath: text] = value.isEmpty ? nil : value }
        if let number = group.number { self[keyPath: number] = Int(value).flatMap { $0 > 0 ? $0 : nil } }
    }
}
