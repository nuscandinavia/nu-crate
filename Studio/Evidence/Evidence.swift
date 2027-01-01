import Foundation
import Darwin

/// Read-only, offline phrase evidence. Instantiate once per snapshot.
struct StudioEvidence {
    private struct Row: Decodable {
        let uuid: String
        let path: String
        let stamp: [Int64]
        let revision: String
        let intervals: [[Int]]
    }

    private struct Archive: Decodable {
        let version: Int
        let tracks: [String: Row]
    }

    private let tracks: [String: Row]
    var count: Int { tracks.count }

    init(url: URL) {
        if let bytes = try? Data(contentsOf: url, options: .mappedIfSafe),
           bytes.count <= 64 * 1024 * 1024,
           let archive = try? JSONDecoder().decode(Archive.self, from: bytes),
           archive.version == 1 {
            tracks = archive.tracks
        } else {
            tracks = [:]
        }
    }

    /// All output times in seconds. Pass the snapshot row stamp to reject metadata edits.
    func intervals(id: String, uuid: String, path: String, revision: String? = nil) -> [[Double]]? {
        guard let row = tracks[id], row.uuid == uuid, row.path.utf8.elementsEqual(path.utf8),
              revision == nil || revision == row.revision, row.stamp.count == 5,
              !row.intervals.isEmpty, !path.utf8.contains(0) else { return nil }
        var s = stat()
        guard lstat(path, &s) == 0, s.st_mode & S_IFMT == S_IFREG,
              Int64(exactly: s.st_ino) == row.stamp[1],
              s.st_size == row.stamp[2],
              s.st_mtimespec.tv_sec == row.stamp[3] / 1_000_000_000,
              s.st_mtimespec.tv_nsec == row.stamp[3] % 1_000_000_000,
              s.st_ctimespec.tv_sec == row.stamp[4] / 1_000_000_000,
              s.st_ctimespec.tv_nsec == row.stamp[4] % 1_000_000_000 else { return nil }
        var out = [[Double]]()
        var end = 0
        for pair in row.intervals {
            guard pair.count == 2, pair[0] >= end, pair[1] > pair[0], pair[1] <= 86_400_000 else { return nil }
            out.append(pair.map { Double($0) / 1000 })
            end = pair[1]
        }
        return out
    }
}
