import Foundation

struct CueProfile: Decodable, Identifiable, Equatable {
    struct Hot: Decodable, Equatable, Identifiable {
        let slot, title: String
        let anchor, from, after, needs: String?
        let bars, short, apart, tail: Int?
        let extended, marker: Bool?
        var id: String { slot }
    }
    struct Memory: Decodable, Equatable {
        let limit: Int
        let onHotCues, onExtensions: Bool
        let fill: [Int]
    }
    let schema: Int
    let id, name, summary: String
    let phrase: Int
    let extensions: [Int]
    let hot: [Hot]
    let memory: Memory
    let colors: [String: String]
    var letters: CueLetters? = nil
    private enum CodingKeys: CodingKey { case schema, id, name, summary, phrase, extensions, hot, memory, colors }

    static let key = "studio.cueProfile", usual = "ZK"
    static let folder = studioURL("Profiles")
    static var files: [URL] {
        let all = (try? FileManager.default.contentsOfDirectory(at: folder, includingPropertiesForKeys: nil)) ?? []
        return all.filter { $0.pathExtension == "json" }
    }
    static let all: [CueProfile] = files
        .compactMap { file in
            guard let data = try? Data(contentsOf: file), var profile = try? JSONDecoder().decode(CueProfile.self, from: data),
                  profile.schema == 1, profile.file.lastPathComponent == file.lastPathComponent else { return nil }
            profile.letters = CueLetters(profile: data).flatMap { $0 == .zk ? nil : $0 }
            return profile
        }
        .sorted { ($0.id == usual ? "" : $0.name) < ($1.id == usual ? "" : $1.name) }
    var file: URL { Self.folder.appendingPathComponent(id + ".json") }
    var tints: [(name: String, text: String)] {
        guard let sung = colors["vocal"], let plain = colors["instrumental"], Set([sung, plain]) == ["pink", "blue"] else { return [] }
        return [(sung, "Vocals"), (plain, "Inst.")]
    }
    static var current: CueProfile? {
        let id = UserDefaults.standard.string(forKey: key)
        return all.first { $0.id == id } ?? all.first
    }
}
