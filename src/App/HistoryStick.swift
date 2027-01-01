import AppKit
import StudioKit
import SwiftUI

@_silgen_name("nu_history_stick")
private func historyStick(_ input: UnsafePointer<UInt8>?, _ length: Int, _ size: UnsafeMutablePointer<Int>) -> UnsafeMutablePointer<UInt8>?

struct SetStick: Decodable, Equatable {
    struct Line: Decodable, Equatable {
        let place: Int, title, artist: String
        init(from decoder: Decoder) throws {
            var row = try decoder.unkeyedContainer()
            (place, title, artist) = (try row.decode(Int.self), try row.decode(String.self), try row.decode(String.self))
        }
    }
    let name, root, history, label, mark: String
    let fresh, count: Bool
    let grows, have: Int
    let lines: [Line]
}

extension PlayedSet {
    static let line = "line:"
    var songs: [String] { stick == nil ? tracks : tracks.filter { !$0.hasPrefix(Self.line) } }
    var fresh: Bool { stick?.fresh == true }
    var row: String { (fresh ? "new " : "") + id }
    var more: Int { stick.map { max($0.grows, $0.have) }.flatMap { $0 > 0 && $0 < tracks.count ? tracks.count - $0 : nil } ?? 0 }
    var removable: Bool { stick != nil && !fresh && sent != 1 }

    var parcel: [String: Any]? {
        guard let stick, sendable else { return nil }
        var plays = [[Any]](), have = 0, last = at
        for (n, id) in tracks.enumerated() {
            last = timed ? max(last, times[n] ?? last) : at
            guard !id.hasPrefix(Self.line) else { continue }
            if n < stick.have { have += 1 }
            plays.append([id, last])
        }
        var set: [String: Any] = ["at": at, "name": stick.label, "mark": stick.mark, "plays": plays, "have": have]
        if !stick.history.isEmpty, have > 0 { set["history"] = stick.history }
        return ["version": 1, "count": stick.count && sent == 0, "set": set]
    }
    func sent(_ history: String, _ when: Int) -> [String: Any] { ["history": history, "when": when, "plays": tracks.count] }
    func unsent(_ history: String, _ when: Int) -> [String: Any] {
        guard let stick, !stick.history.isEmpty, stick.have > 0 else { return ["history": history, "when": when, "undone": true] }
        return ["history": stick.history, "when": when, "plays": stick.have]
    }
}

struct SetSend {
    static let row = "nu-sticks"
    var sets = [PlayedSet]()
    var plan: [[String: Any]]? { sets.isEmpty ? nil : sets.compactMap(\.parcel) }
}

@MainActor final class HistorySticks: ObservableObject {
    private struct Brought: Decodable { let names: [[String]] }
    nonisolated static let shelf = "history-sticks.json"

    @Published private(set) var unread = [String: String]()
    private(set) var scans = [String: Any]()
    var read: @Sendable (URL) throws -> Data = { try ExportTool.run(["--history", $0.path]) }
    private weak var past: PlayHistory?
    private var watches = [NSObjectProtocol](), turns = [String: Int](), offered = Set<String>()
    private let queue = DispatchQueue(label: "local.nu.studio.sticks", qos: .utility)

    init(_ past: PlayHistory) { self.past = past }

    func start() {
        guard watches.isEmpty, let lib = past?.lib, !lib.previews else { return }
        let center = NSWorkspace.shared.notificationCenter
        for name in [NSWorkspace.didMountNotification, NSWorkspace.willUnmountNotification, NSWorkspace.didUnmountNotification] {
            watches.append(center.addObserver(forName: name, object: nil, queue: .main) { [weak self] info in
                let root = info.userInfo?[NSWorkspace.volumeURLUserInfoKey] as? URL
                MainActor.assumeIsolated {
                    guard let self, let root else { return }
                    switch name {
                    case NSWorkspace.didMountNotification: self.look()
                    case NSWorkspace.willUnmountNotification: self.past?.instant.leaving(root)
                    default:
                        self.past?.instant.gone(root)
                        self.gone(root)
                    }
                }
            })
        }
        look()
    }

    private func look() {
        queue.async { [weak self] in
            let roots = UsbVolume.mounted().map(\.url)
            DispatchQueue.main.async {
                self?.past?.instant.meet(roots)
                roots.forEach { self?.look($0) }
            }
        }
    }

    func look(_ root: URL, after wait: Double = 1, left: Int = 3) {
        let path = root.path, turn = (turns[path] ?? 0) + 1
        turns[path] = turn
        queue.asyncAfter(deadline: .now() + wait) { [weak self, read] in
            let real = UsbVolume.real(root), found = Result { try JSONSerialization.jsonObject(with: read(real)) as? [String: Any] ?? [:] }
            DispatchQueue.main.async {
                guard let self, self.turns[path] == turn else { return }
                switch found {
                case .success(var scan):
                    self.unread[path] = nil
                    scan["root"] = real.path
                    self.scans[path] = (scan["sessions"] as? [Any])?.isEmpty == false ? scan : nil
                    self.past?.refresh()
                case .failure:
                    guard FileManager.default.fileExists(atPath: path) else { return self.gone(root) }
                    if left > 1 { return self.look(root, after: 5, left: left - 1) }
                    self.gone(root)
                    self.unread[path] = root.lastPathComponent
                }
            }
        }
    }

    func gone(_ root: URL) {
        turns[root.path, default: 0] += 1
        unread[root.path] = nil
        if scans.removeValue(forKey: root.path) != nil { past?.refresh() }
    }

    private func ask(_ request: [String: Any]) -> [String: Any]? {
        guard past?.lib?.saves == true, let input = try? JSONSerialization.data(withJSONObject: request),
              let found = input.withUnsafeBytes({ bytes in kernelAnswer { historyStick(bytes.bindMemory(to: UInt8.self).baseAddress, bytes.count, $0) } }) else { return nil }
        return (try? JSONSerialization.jsonObject(with: found)) as? [String: Any]
    }

    private func put(_ back: Any) -> Any? {
        guard let past, let lib = past.lib else { return nil }
        guard let done = ask(["file": lib.data.appendingPathComponent(Self.shelf).path, "back": back]) else {
            lib.message = "The sets could not be changed."
            return nil
        }
        past.refresh()
        return done["back"]
    }

    func bring(_ sets: [PlayedSet], alone: Bool = false) {
        guard let past, let lib = past.lib, !sets.isEmpty else { return }
        past.request { [weak self] request in
            guard let self else { return }
            guard let done = ask(["read": request, "sets": sets.map(\.id), "auto": alone, "now": Int(Date().timeIntervalSince1970)]) else {
                lib.message = "The sets could not be imported. Try again."
                return
            }
            guard let names = done["names"] as? [[String]], !names.isEmpty, let back = done["back"] else { return }
            let ids = Dictionary(names.map { ($0[0], $0[1]) }, uniquingKeysWith: { a, _ in a }), brought = sets.filter { ids[$0.id] != nil }
            let heard = lib.hear(Self.recent(brought, among: past.waiting))
            let open = past.set(lib.folder)?.id
            past.refresh(then: open.flatMap { ids[$0] }.map { PlayHistory.folder + "/" + $0 })
            let root = sets[0].stick?.root ?? "", trip = alone ? past.instant.trip(root, sets[0].stick?.name ?? "") : nil
            past.remember(wide: true, trip: trip) { past in
                guard past.sticks.put(back) != nil else { return true }
                lib.unhear(heard)
                if !alone { lib.hint("Import undone.") }
                return true
            }
            if alone { return past.instant.count(root, .sets, brought.count, back: true) }
            lib.hint((brought.count == 1 ? "1 set" : "\(brought.count.formatted()) sets") + " imported. ⌘Z undoes it.")
        }
    }

    func remove(_ set: PlayedSet) {
        guard set.removable, let back = put([[set.id, NSNull()]]) else { return }
        past?.remember { $0.sticks.put(back) != nil }
        past?.lib?.hint("The set is out of History. ⌘Z undoes it.")
    }

    func bringAlone(_ sets: [PlayedSet]) {
        guard ImportKind.sets.wanted else { return }
        let new = sets.filter { offered.insert($0.id).inserted }
        for (root, sets) in Dictionary(grouping: new, by: { $0.stick?.root ?? "" }).sorted(by: { $0.key < $1.key }) where !InstantImport.helped(URL(fileURLWithPath: root)) {
            bring(sets, alone: true)
        }
    }

    private static func recent(_ sets: [PlayedSet], among all: [PlayedSet]) -> [String] {
        let day = Date().timeIntervalSince1970 - 86_400
        let newest = Dictionary(all.map { ($0.stick?.name ?? "", $0.at) }, uniquingKeysWith: max)
        return sets.filter { Double($0.at) > day && ($0.timed || $0.at == newest[$0.stick?.name ?? ""]) }.sorted { $0.at < $1.at }.flatMap(\.songs)
    }
}

extension PlayHistory {
    var waiting: [PlayedSet] { sets.filter(\.fresh) }
    var kept: [PlayedSet] { sets.filter { !$0.fresh } }
    var unsent: [PlayedSet] { sets.filter { $0.stick != nil && $0.sendable && $0.sent == 0 } }

    func waiting(on root: URL) -> [PlayedSet] { waiting.filter { $0.stick?.root == root.path } }

    func song(_ id: String) -> Song? {
        guard let lib, id.hasPrefix(PlayedSet.line), let set = set(lib.folder), let place = id.lastIndex(of: ":").flatMap({ Int(id[$0...].dropFirst()) }),
              let line = set.stick?.lines.first(where: { $0.place == place }) else { return nil }
        return Song(id: id, uuid: "", title: line.title.isEmpty ? "Unknown track" : line.title, artist: line.artist, album: "", genre: "", key: "", path: "", stamp: "", anlz: "",
                    released: "", rating: 0, color: 0, duration: 0, bpm: 0, first: 0, hot: [:], memory: [], pinkHot: [], pinkMemory: [], protected: true)
    }

    func published(_ sets: [PlayedSet], _ made: [[String: String]], _ turn: String) {
        let when = Int(Date().timeIntervalSince1970), byMark = Dictionary(sets.map { ($0.stick?.mark ?? "", $0) }, uniquingKeysWith: { a, _ in a })
        let rows: [[Any]] = made.compactMap { row in byMark[row["mark"] ?? ""].map { [$0.id, $0.sent(row["history"] ?? "", when)] } }
        change(Self.sent, ["made": rows, "turn": turn])
        refresh()
    }
    func back(_ since: Int, _ at: Int, _ ways: [String: Any]) {
        change(Self.sent, ["back": ways.merging(["since": since, "at": at]) { $1 }])
        refresh()
    }
    func unpublished() {
        change(Self.sent, ["restored": Int(Date().timeIntervalSince1970)])
        refresh()
    }
}

extension Library {
    func hear(_ ids: [String]) -> Set<String> {
        var seen = playedSet
        let new = ids.filter { tracks[$0] != nil && seen.insert($0).inserted }
        if !new.isEmpty { mark(played: new + played) }
        return Set(new)
    }
    func unhear(_ ids: Set<String>) {
        if !ids.isEmpty { mark(played: played.filter { !ids.contains($0) }) }
    }
}

private func newSets(_ n: Int) -> String { n == 1 ? "1 new set" : "\(n.formatted()) new sets" }

struct StickSets: View {
    let lib: Library
    @ObservedObject var past: PlayHistory
    @ObservedObject var sticks: HistorySticks
    let found: [PlayedSet]
    let width: Double
    @State private var open = Set<String>()
    static let short = 5

    private var groups: [(name: String, sets: [PlayedSet])] {
        Dictionary(grouping: found) { $0.stick?.root ?? "" }.sorted { $0.key < $1.key }.map { ($0.value[0].stick?.name ?? "", $0.value) }
    }

    var body: some View {
        ForEach(groups, id: \.sets[0].stick!.root) { name, sets in
            let root = sets[0].stick!.root
            HStack(spacing: 12) {
                Text("\(newSets(sets.count)) on \(name)").font(Theme.brand(16)).lineLimit(1).accessibilityAddTraits(.isHeader)
                Spacer(minLength: 8)
                Button { sticks.bring(sets) } label: { Text("Import").font(.system(size: 13, weight: .medium)).fixedSize().outline(true) }
                    .accessibilityLabel("Import \(newSets(sets.count)) from \(name)")
            }.padding(.leading, 12).padding(.trailing, 4).padding(.top, 22).padding(.bottom, 8)
            ForEach(open.contains(root) ? sets : Array(sets.prefix(Self.short)), id: \.row) { HistoryRow(lib: lib, past: past, set: $0, width: width) }
            ChangesMore(count: sets.count, short: Self.short, all: Binding { open.contains(root) } set: { if $0 { open.insert(root) } else { open.remove(root) } })
                .padding(.leading, -10)
        }
        ForEach(sticks.unread.sorted { $0.key < $1.key }, id: \.key) { path, name in
            HStack(spacing: 12) {
                Text("The play history on \(name) could not be read.").foregroundStyle(Theme.secondary).fixedSize(horizontal: false, vertical: true)
                Spacer(minLength: 8)
                Button { sticks.look(URL(fileURLWithPath: path, isDirectory: true), after: 0) } label: { Text("Try again").font(.system(size: 13, weight: .medium)).fixedSize().outline() }
            }.font(.system(size: 13)).padding(.leading, 12).padding(.trailing, 4).padding(.top, 14)
        }
    }
}

struct BringButton: View {
    let past: PlayHistory, set: PlayedSet

    var body: some View {
        Button { past.sticks.bring([set]) } label: { Text("Import").font(.system(size: 13, weight: .medium)).fixedSize().outline(true) }
    }
}

struct StickBar: View {
    @ObservedObject var past: PlayHistory
    let root: URL?

    var body: some View {
        let sets = root.map(past.waiting(on:)) ?? []
        if let first = sets.first {
            HStack(spacing: 12) {
                Text(newSets(sets.count) + " played on this USB").foregroundStyle(Theme.secondary).monospacedDigit().fixedSize()
                Spacer(minLength: 8)
                Button { past.sticks.bring(sets) } label: { Text("Import").font(.system(size: 13, weight: .medium)).fixedSize().outline() }
            }.font(.system(size: 13)).padding(.horizontal, 18).frame(height: 50).accessibilityElement(children: .contain).accessibilityLabel(first.stick?.name ?? "")
            Rule()
        }
    }
}
