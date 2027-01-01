import Foundation
import StudioKit

@_silgen_name("nu_studio_turns")
private func turnsAsk(_ folder: UnsafePointer<UInt8>?, _ count: Int, _ ask: UnsafePointer<UInt8>?, _ length: Int, _ size: UnsafeMutablePointer<Int>) -> UnsafeMutablePointer<UInt8>?

enum Turns {
    struct Note: Decodable, Equatable { let to, kept: String, since, at: Double, lost: Int?, last: String? }
    private struct Reply: Decodable { let from: Double?, turn: String?, out, again: [String]?, old: Bool? }

    private static func ask(_ folder: URL, _ request: [String: Any]) -> Reply? {
        guard let request = try? JSONSerialization.data(withJSONObject: request) else { return nil }
        var path = folder.path
        let found = path.withUTF8 { at in
            request.withUnsafeBytes { bytes in kernelAnswer { turnsAsk(at.baseAddress, at.count, bytes.bindMemory(to: UInt8.self).baseAddress, bytes.count, $0) } }
        }
        return found.flatMap { try? JSONDecoder().decode(Reply.self, from: $0) }
    }
    private static var now: Double { Date().timeIntervalSince1970 }

    @MainActor static func look(_ lib: Library, _ last: String?) -> Date? {
        lib.saves ? ask(lib.data, ["do": "look", "last": last ?? "", "now": now])?.from.map { Date(timeIntervalSince1970: $0) } : nil
    }
    @MainActor static func begin(_ lib: Library, _ backup: String) -> String? {
        lib.saves ? ask(lib.data, ["do": "begin", "backup": backup, "now": now])?.turn : nil
    }
    @MainActor static func undone(_ lib: Library, _ backup: String) {
        if lib.saves { _ = ask(lib.data, ["do": "undone", "backup": backup, "at": now]) }
    }
    @MainActor static func back(_ lib: Library, _ note: Note) {
        guard lib.saves, let ways = ask(lib.data, ["do": "plan", "since": note.since, "at": note.at, "last": note.last ?? ""]) else { return }
        if ways.old == true { lib.unpublished() }
        let request: [String: Any] = ["do": "rewind", "out": ways.out ?? [], "again": ways.again ?? [], "at": note.at]
        lib.added.act(request)
        lib.removals.act(request)
        lib.removals.orders.act(request)
        try? lib.smart.act(request)
        lib.covers?.back(request)
        lib.mytags.store.act(request)
        lib.past.back(Int(note.since), Int(note.at), request)
        _ = ask(lib.data, ["do": "done", "since": note.since, "at": note.at])
    }
}

extension Library {
    func unpublished() {
        try? smart.act(["do": "restored"])
        covers?.unpublished()
        past.unpublished()
        removals.act(["do": "restored"])
        removals.orders.act(["do": "restored"])
        mytags.store.act(["do": "restored"])
        added.act(["do": "restored"])
    }
}
