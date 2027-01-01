import AppKit

@_silgen_name("nu_history_text")
private func historyText(_ input: UnsafePointer<UInt8>?, _ length: Int, _ size: UnsafeMutablePointer<Int>) -> UnsafeMutablePointer<UInt8>?

struct GoneSong: Decodable, Equatable {
    let place: Int, id: String, at: Int?
    init(from decoder: Decoder) throws {
        var row = try decoder.unkeyedContainer()
        (place, id, at) = (try row.decode(Int.self), try row.decode(String.self), try row.decode(Int?.self))
    }
}

extension Library {
    func tracklist(_ set: PlayedSet, recording: SetTape? = nil) -> String? {
        struct Row: Encodable {
            let artist, title: String, at: Int?, tapes: [Double?]
        }
        struct Request: Encodable {
            let songs: [Row], tapes: [Double], recording: Int?
        }
        func name(_ id: String) -> (String, String) {
            if let song = tracks[id] ?? aside[id] ?? history.last(where: { $0.original.id == id })?.proposed { return (song.artist, song.title) }
            return ("", "")
        }
        let lines = Dictionary(set.stick?.lines.map { ($0.place, ($0.artist, $0.title)) } ?? [], uniquingKeysWith: { a, _ in a })
        var rows = set.tracks.enumerated().map { n, id in
            let (artist, title) = lines[n] ?? name(id)
            return Row(artist: artist, title: title, at: set.times.indices.contains(n) ? set.times[n] : nil, tapes: set.tapes.map { $0.starts.indices.contains(n) ? $0.starts[n] : nil })
        }
        for song in set.gone ?? [] {
            let (artist, title) = name(song.id)
            rows.insert(Row(artist: artist, title: title, at: song.at, tapes: []), at: min(song.place, rows.count))
        }
        let index = recording.flatMap { tape in set.tapes.firstIndex { $0.id == tape.id } }
        guard recording == nil || index != nil,
              let input = try? JSONEncoder().encode(Request(songs: rows, tapes: set.tapes.map(\.seconds), recording: index)),
              let text = input.withUnsafeBytes({ bytes in kernelAnswer { historyText(bytes.bindMemory(to: UInt8.self).baseAddress, bytes.count, $0) } }) else { return nil }
        return String(decoding: text, as: UTF8.self)
    }

    func copyTracklist(_ set: PlayedSet, recording: SetTape? = nil, fullSet: Bool = false) {
        let selected = fullSet ? nil : recording ?? set.tapes.first { $0.id == past.tape.reel?.id }
        guard let text = tracklist(set, recording: selected), !text.isEmpty else {
            return hint(selected == nil ? "The tracklist could not be copied." : "No track times are available for this recording.")
        }
        TrackMenu.board.clearContents()
        guard TrackMenu.board.setString(text, forType: .string) else { return hint("The tracklist could not be copied.") }
        hint("Tracklist copied.")
    }
}
