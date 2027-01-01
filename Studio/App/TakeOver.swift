import AppKit
import StudioKit

@_silgen_name("nu_studio_takeover")
private func takeoverAnswer(_ ask: UnsafePointer<UInt8>?, _ length: Int, _ size: UnsafeMutablePointer<Int>) -> UnsafeMutablePointer<UInt8>?

enum LoadLock {
    static let key = "studio.protectPlaying"
    static let usual = !CommandLine.arguments.contains("--preview") && theirs(TakeOver.home)

    static func theirs(_ home: URL) -> Bool {
        TakeOver.ask(["do": "lock", "home": home.path]).flatMap { try? JSONDecoder().decode(Bool.self, from: $0) } ?? false
    }
    static func follow() {
        if UserDefaults.standard.object(forKey: key) == nil, usual { UserDefaults.standard.register(defaults: [key: true]) }
    }
}

@MainActor final class TakeOver: ObservableObject {
    nonisolated static let key = "studio.takeover", keysKey = "studio.takeover.keys"
    nonisolated static let arranged = Notification.Name("studio.takeover.columns")
    nonisolated static let home = FileManager.default.homeDirectoryForCurrentUser
    nonisolated static let usualPlace = home.appendingPathComponent("Library/Pioneer/rekordbox")
    nonisolated static let place = find()?.place.map { URL(fileURLWithPath: $0, isDirectory: true) } ?? usualPlace

    struct Place: Decodable, Equatable {
        enum State: String, Decodable { case ready, away, lost, old, none }
        var state = State.none, place: String?, drive = "", version = "", moved = false, other = false

        var title: String {
            switch state {
            case .ready: version.isEmpty ? "Your Rekordbox library" : "Your Rekordbox \(version.prefix { $0 != "." }) library"
            case .away: "Your Rekordbox library is on \(drive)."
            case .lost: "Your Rekordbox library has moved."
            case .old: "This library is from Rekordbox 5."
            case .none: "No Rekordbox library on this Mac."
            }
        }
        var help: String? {
            switch state {
            case .ready, .none: nil
            case .away: "Connect that drive."
            case .lost: "Open it once in Rekordbox, then come back."
            case .old: "Open it once in Rekordbox 6 or 7, then come back."
            }
        }
    }
    struct Line: Decodable, Equatable, Identifiable { let name, text: String; var id: String { name } }
    struct Keys: Decodable, Equatable { var kind = "standard", name = "", path = "", count = 0, left = 0 }
    struct Map: Decodable, Equatable { let name, path: String }
    struct Found: Decodable, Equatable {
        var found = false, library = Place(), lines = [Line](), columns = [String](), keys = Keys(), midi = [Map](), left = [String](), stems: Bool?
    }

    @Published private(set) var found: Found?
    @Published private(set) var looking = false
    @Published private(set) var taken: Bool
    private let lib: Library, home: URL, programs: String?, saved: UserDefaults
    private var sets = [String: Any]()

    init(_ lib: Library, home: URL = TakeOver.home, programs: String? = nil, saved: UserDefaults = .standard) {
        (self.lib, self.home, self.programs, self.saved) = (lib, home, programs, saved)
        taken = saved.data(forKey: Self.key) != nil
    }

    nonisolated fileprivate static func ask(_ words: [String: Any]) -> Data? {
        guard let bytes = try? JSONSerialization.data(withJSONObject: words) else { return nil }
        return bytes.withUnsafeBytes { raw in kernelAnswer { takeoverAnswer(raw.bindMemory(to: UInt8.self).baseAddress, raw.count, $0) } }
    }
    nonisolated static func find(_ home: URL = TakeOver.home) -> Place? {
        ask(["do": "find", "home": home.path]).flatMap { try? JSONDecoder().decode(Place.self, from: $0) }
    }
    private static func table(_ data: Data?) -> [String: Any] {
        data.flatMap { try? JSONSerialization.jsonObject(with: $0) } as? [String: Any] ?? [:]
    }

    func look() async {
        guard !looking else { return }
        looking = true
        var words: [String: Any] = ["do": "look", "home": home.path, "menus": lib.data.appendingPathComponent("device.json").path]
        words["programs"] = programs
        let asked = words
        let reply = await Task.detached(priority: .userInitiated) { Self.ask(asked) }.value
        looking = false
        guard let reply, let next = try? JSONDecoder().decode(Found.self, from: reply) else { return }
        sets = Self.table(reply)["sets"] as? [String: Any] ?? [:]
        if !next.columns.isEmpty { sets[BrowserArrangement.key] = next.columns + [BrowserColumn.tag.rawValue] }
        if next != found { found = next }
    }

    private var usual: [String: Any] {
        var all = SettingsDefaults.values.values.reduce(into: [String: Any]()) { found, page in
            for (key, value) in page where !(value is NSNull) { found[key] = value }
        }
        all[BrowserArrangement.key] = BrowserArrangement.standard.map(\.rawValue)
        return all
    }
    private func now(_ keys: some Sequence<String>) -> [String: Any] {
        keys.reduce(into: [:]) { found, key in
            found[key] = key == BrowserArrangement.key ? Self.table(saved.data(forKey: key))["columns"] : key == "studio.decks" ? lib.count : saved.object(forKey: key)
        }
    }

    func take() {
        guard !taken, !sets.isEmpty else { return }
        let reply = Self.table(Self.ask(["do": "take", "sets": sets, "now": now(sets.keys), "usual": usual]))
        guard let set = reply["set"] as? [String: Any], let kept = reply["kept"] as? [String: Any],
              let record = try? JSONSerialization.data(withJSONObject: ["set": set, "kept": kept]) else { return }
        saved.set(record, forKey: Self.key)
        apply(set)
        taken = true
    }
    func undo() {
        let record = Self.table(saved.data(forKey: Self.key))
        guard taken, let set = record["set"] as? [String: Any], let kept = record["kept"] as? [String: Any] else { return }
        let reply = Self.table(Self.ask(["do": "undo", "set": set, "kept": kept, "now": now(set.keys)]))
        apply(reply["set"] as? [String: Any] ?? [:])
        saved.removeObject(forKey: Self.key)
        taken = false
    }

    private func apply(_ values: [String: Any]) {
        for (key, value) in values {
            let value = value is NSNull ? nil : value
            switch key {
            case "studio.decks": if lib.count != value as? Int ?? 2 { lib.setCount(value as? Int ?? 2) }
            case BrowserArrangement.key:
                var shape = Self.table(saved.data(forKey: key))
                shape["columns"] = value
                saved.set(value == nil ? nil : try? JSONSerialization.data(withJSONObject: shape), forKey: key)
                NotificationCenter.default.post(name: Self.arranged, object: nil)
            default: saved.set(value, forKey: key)
            }
            if key == "studio.keyLock" {
                for deck in lib.units where deck.id.isEmpty && deck.keyLock != (value as? Bool ?? true) { deck.toggleKeyLock() }
            }
        }
    }

    var theirKeys: Bool { KeyboardPlans.shared.template != .zk }
    var keysNote: String {
        guard theirKeys, let keys = found?.keys else { return "" }
        switch keys.kind {
        case "own" where KeyboardPlans.shared.template == .user: return "\(keys.count.formatted()) \(keys.count == 1 ? "shortcut" : "shortcuts") from Rekordbox." + (keys.left == 0 ? "" : keys.left == 1 ? " 1 function is not available here." : " \(keys.left) functions are not available here.")
        case "second": return "Keys of Performance 1."
        case "unread": return "Own keys not readable. Standard Rekordbox keys in use."
        default: return ""
        }
    }
    func useKeys(_ theirs: Bool) {
        let plans = KeyboardPlans.shared
        guard theirs != theirKeys else { return }
        defer { objectWillChange.send() }
        guard theirs else { plans.tell(["ask": "choose", "template": "zk"]); return }
        if plans.state.mine { plans.tell(["ask": "choose", "template": "user"]); return }
        if let keys = found?.keys, keys.kind == "own", plans.tell(["ask": "import", "path": keys.path]).error == nil { return }
        plans.tell(["ask": "choose", "template": "rekordbox"])
    }
}
