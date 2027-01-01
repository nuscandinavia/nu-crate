import SwiftUI
import StudioKit

extension PlayedSet {
    var sendable: Bool { !tracks.isEmpty && RekordboxHome.there && (own || stick != nil && !fresh && !songs.isEmpty) && sent != 1 }
    var skipped: String? {
        let lost = stick?.lines.count ?? lost
        return sendable && lost > 0 ? "\(lost) \(lost == 1 ? "track" : "tracks") not in Rekordbox" : nil
    }
}

@MainActor final class HistorySend: ObservableObject {
    @Published private(set) var stage: String?
    @Published private(set) var working: String?
    var library = LibraryRefresh.home, backups: URL?
    var program = LibraryBridge.sets.tool, words = LibraryBridge.sets.words
    private unowned let past: PlayHistory
    private weak var lib: Library?

    init(_ past: PlayHistory, _ lib: Library) { (self.past, self.lib) = (past, lib) }

    func send(_ set: PlayedSet) {
        guard set.sendable, set.stick != nil || set.times.allSatisfy({ $0 != nil }) else { return }
        if let lib, set.tracks.contains(where: lib.local) { return lib.message = "Publish the added tracks of this set first." }
        let plays = zip(set.tracks, set.times).map { [$0, $1 ?? set.at] as [Any] }
        write(set.parcel ?? ["version": 1, "count": set.sent == 0, "set": ["at": set.at, "name": set.name, "plays": plays]], set.id) { send, done in
            guard let history = done["history"] as? String, let receipt = done["receipt"] as? String else { return }
            let when = Int(Date().timeIntervalSince1970)
            send.past.change(PlayHistory.sent, set.stick == nil ? ["at": set.at, "sent": ["history": history, "when": when]] : ["set": set.id, "sent": set.sent(history, when)])
            send.past.refresh()
            send.past.remember { $0.send.undo(set, receipt) }
            send.lib?.hint("Published to Rekordbox. ⌘Z undoes it.")
        }
    }

    private func undo(_ set: PlayedSet, _ receipt: String) -> Bool {
        write(["version": 1, "undo": receipt], set.id) { send, done in
            let history = done["history"] as? String ?? "", when = Int(Date().timeIntervalSince1970)
            send.past.change(PlayHistory.sent, set.stick == nil ? ["at": set.at, "sent": ["history": history, "when": when, "undone": true]] : ["set": set.id, "sent": set.unsent(history, when)])
            send.past.refresh()
            send.lib?.hint("Undone in Rekordbox.")
        }
        return true
    }

    private func write(_ plan: [String: Any], _ id: String, _ finish: @escaping @MainActor (HistorySend, [String: Any]) -> Void) {
        guard let lib, stage == nil, !lib.previews || library != LibraryRefresh.home else { return }
        guard FileManager.default.isExecutableFile(atPath: program.path) else {
            lib.message = Edition.missing
            return
        }
        let file = FileManager.default.temporaryDirectory.appendingPathComponent("nu-crate-set-\(UUID().uuidString).json")
        guard let bytes = try? JSONSerialization.data(withJSONObject: plan),
              FileManager.default.createFile(atPath: file.path, contents: bytes, attributes: [.posixPermissions: 0o600]) else {
            lib.message = "The changes could not be saved. Check the available disk space."
            return
        }
        (stage, working) = ("Checking on a copy", id)
        lib.message = ""
        let task = Process(), out = Pipe.sealed
        task.executableURL = program
        task.arguments = words + [file.path, "--library", library.path] + (backups.map { ["--backups", $0.path] } ?? [])
        task.qualityOfService = .userInitiated
        task.standardOutput = out
        task.standardError = FileHandle.nullDevice
        let stages = ["rehearse": "Checking on a copy", "backup": "Making a backup", "write": "Writing to Rekordbox"]
        DispatchQueue.global(qos: .userInitiated).async { [weak self] in
            var events = [[String: Any]](), rest = Data()
            do {
                try task.run()
                while true {
                    let part = out.fileHandleForReading.availableData
                    if part.isEmpty { break }
                    rest.append(part)
                    while let end = rest.firstIndex(of: 10) {
                        if let event = (try? JSONSerialization.jsonObject(with: rest[rest.startIndex..<end])) as? [String: Any] {
                            events.append(event)
                            if let stage = (event["stage"] as? String).flatMap({ stages[$0] }) { DispatchQueue.main.async { self?.stage = stage } }
                        }
                        rest = Data(rest[rest.index(after: end)...])
                    }
                }
                task.waitUntilExit()
            } catch {}
            try? FileManager.default.removeItem(at: file)
            let end = events.last ?? [:], failure = LibraryBridge.failure(events.map { ($0["event"] as? String ?? "", $0["stage"] as? String) }, end["reason"] as? String)
            DispatchQueue.main.async {
                guard let self, let lib = self.lib else { return }
                (self.stage, self.working) = (nil, nil)
                switch end["event"] as? String {
                case "done": finish(self, end)
                case "refused": lib.message = end["reason"] as? String ?? "Rekordbox was not changed."
                default: lib.message = failure
                }
            }
        }
    }
}

struct SendButton: View {
    @ObservedObject var send: HistorySend
    let set: PlayedSet

    var body: some View {
        if send.working == set.id || set.sendable {
            ViewThatFits(in: .horizontal) {
                if send.working == set.id, let stage = send.stage {
                    Text(stage).font(.system(size: 13)).foregroundStyle(Theme.secondary).fixedSize()
                } else {
                    HStack(spacing: 10) {
                        Button { send.send(set) } label: { Text("Publish to Rekordbox").font(.system(size: 13, weight: .medium)).fixedSize().outline() }.disabled(send.stage != nil)
                        if let skipped = set.skipped { Text(skipped).font(.system(size: 13)).monospacedDigit().foregroundStyle(Theme.tertiary).fixedSize() }
                    }
                }
                Color.clear.frame(width: 0, height: 0)
            }
        }
    }
}
