import Foundation
import StudioKit

@main struct MadeLibrary {
    @MainActor static func main() throws {
        let words = CommandLine.arguments.suffix(2).map { URL(fileURLWithPath: $0) }, to = words[0], home = words[1], files = FileManager.default, f = try Fixture(2400)
        let genres = ["DNB", "UKG", "TECHNO", "HOUSE", "140", "GARAGE", ""], tempos = [174, 134, 132, 124, 140, 130, 120]
        for n in f.tracks.indices {
            let id = f.tracks[n]["id"] as! String, name = URL(fileURLWithPath: f.tracks[n]["path"] as! String).lastPathComponent, kind = n % genres.count
            let bpm = n < 4 ? 120 : n % 3 == 0 ? tempos[kind] : 76 + n / 7 % 110
            f.change(id, ["path": home.appendingPathComponent(name).path, "genre": genres[kind], "key": "\(1 + n / 5 % 12)\(n / 60 % 2 == 0 ? "A" : "B")", "bpm": bpm,
                          "rating": n / 13 % 6, "color": n / 11 % 9, "album": "Album \(n % 40)", "label": "Label \(n % 12)", "comment": n % 7 == 0 ? "Comment \(n)" : "",
                          "released": "20\(10 + n % 16)-0\(1 + n % 9)-15"])
        }
        let ids = f.tracks.map { $0["id"] as! String }
        var folder = f.shelf("20", "Sets", [])
        folder["kind"] = 1
        f.lists.append(folder)
        for n in 0..<9 {
            var list = f.shelf("\(21 + n)", "Set \(n + 1)", n == 0 ? Array(ids[0..<200]) : n < 6 ? Array(ids[0..<(20 * n)]) : Array(ids[(200 * n)..<(200 * n + 150)]))
            if n == 0 || n > 5 { list["parent"] = "20" }
            f.lists.append(list)
        }
        try f.write()
        for file in try files.contentsOfDirectory(at: f.folder, includingPropertiesForKeys: nil) {
            try files.moveItem(at: file, to: to.appendingPathComponent(file.lastPathComponent))
        }
        f.finish()
    }
}
