import Foundation
import StudioKit

enum OwnWords {
    nonisolated(unsafe) private static var known = [String](), mark = [-1, -1]
    @discardableResult @MainActor static func genres(_ lib: Library) -> [String] {
        let now = [lib.tracks.count, lib.history.count]
        guard now != mark else { return known }
        mark = now
        var found = Set<String>()
        lib.tracks.values.withUnsafeBufferPointer { songs in for i in songs.indices where !songs[i].genre.isEmpty { found.insert(songs[i].genre) } }
        known = found.sorted { $0.localizedStandardCompare($1) == .orderedAscending }
        return known
    }
    static func genre(_ typed: String) -> String {
        known.contains(typed) ? typed : known.first { $0.caseInsensitiveCompare(typed) == .orderedSame } ?? typed
    }
}
