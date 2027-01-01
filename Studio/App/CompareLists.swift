import AppKit
import StudioKit
import SwiftUI

@_silgen_name("nu_studio_compare")
private func compareLists(_ ask: UnsafePointer<UInt8>?, _ length: Int, _ size: UnsafeMutablePointer<Int>) -> UnsafeMutablePointer<UInt8>?

@MainActor final class CompareLists: ObservableObject {
    nonisolated static let folder = "compare", name = "Compare"
    static var pop: (NSMenu) -> Void = { $0.popUp(positioning: nil, at: NSEvent.mouseLocation, in: nil) }
    enum Side: CaseIterable { case first, both, second }
    struct Found: Decodable, Equatable { var first = [String](), both = [String](), second = [String](), files = [String]() }

    @Published private(set) var side = Side.first
    @Published private(set) var found = Found()
    @Published private(set) var names = ["", ""]
    private(set) var back = "all"
    private var ids = ("", ""), lists = ([String](), [String]()), copies = [[String]]()
    private unowned let lib: Library

    init(_ lib: Library) { self.lib = lib }

    func fresh() -> [String] {
        refresh()
        return rows
    }

    var rows: [String] {
        switch side {
        case .first: return found.first
        case .both: return found.both
        case .second: return found.second
        }
    }

    func open(_ first: Shelf, _ second: Shelf) {
        if lib.folder != Self.folder { back = lib.folder }
        ids = (first.id, second.id)
        side = .first
        refresh()
        side = !found.first.isEmpty ? .first : !found.second.isEmpty ? .second : .both
        if lib.folder == Self.folder {
            lib.query = ""
            lib.rebuild()
        } else { lib.choose(Self.folder) }
    }

    func pick(_ next: Side) {
        guard next != side else { return }
        side = next
        lib.rebuild()
    }

    func leave() {
        let page = ["all", "session", "tags", Upkeep.folder].contains(back) || lib.past.owns(back)
        lib.choose(page || lib.lists.contains { $0.id == back } ? back : "all")
    }

    private func refresh() {
        let all = lib.lists
        guard let first = all.first(where: { $0.id == ids.0 }), let second = all.first(where: { $0.id == ids.1 }) else {
            DispatchQueue.main.async { [weak self] in if let self, lib.folder == Self.folder { leave() } }
            return
        }
        if names != [first.name, second.name] { names = [first.name, second.name] }
        let next = (songs(first, all), songs(second, all)), same = lib.upkeep.report?.groups.map(\.ids) ?? []
        guard next != lists || same != copies else { return }
        (lists, copies) = (next, same)
        let ask: [String: Any] = ["first": next.0, "second": next.1, "same": same, "songs": Set(next.0).union(next.1).compactMap { id in
            lib.tracks[id].map { [id, $0.path, $0.title, $0.artist, $0.duration] as [Any] }
        }]
        guard let input = try? JSONSerialization.data(withJSONObject: ask),
              let answer = input.withUnsafeBytes({ bytes in kernelAnswer { compareLists(bytes.bindMemory(to: UInt8.self).baseAddress, bytes.count, $0) } }),
              let read = try? JSONDecoder().decode(Found.self, from: answer) else { return }
        found = read
    }

    private func songs(_ shelf: Shelf, _ all: [Shelf]) -> [String] {
        func inside(_ shelf: Shelf, _ depth: Int) -> [String] {
            shelf.kind != 1 ? shelf.ids : depth > 11 ? [] : all.filter { $0.parent == shelf.id && $0.id != SongLists.hidden }.flatMap { inside($0, depth + 1) }
        }
        return inside(shelf, 0).filter { lib.tracks[$0] != nil }
    }

    func menu(_ shelf: Shelf) -> [NSMenuItem] {
        func item(_ other: Shelf, _ title: String) -> NSMenuItem {
            BrowserMenuItem(title, enabled: other.id != shelf.id) { [weak self] in MainActor.assumeIsolated { self?.open(shelf, other) } }
        }
        return SongLists.tree(lib, rules: true, whole: { item($0, "Whole folder") }) { item($0, $0.name) }
    }
}

extension Library {
    var listing: String { folder == CompareLists.folder ? folder + "/\(compare.side)" : folder }
}

struct CompareButton: View {
    let lib: Library, shelf: Shelf

    var body: some View {
        Button("Compare with…") {
            DispatchQueue.main.async {
                let menu = NSMenu()
                lib.compare.menu(shelf).forEach(menu.addItem)
                CompareLists.pop(menu)
            }
        }.disabled(shelf.kind != 1 && shelf.ids.isEmpty)
    }
}

struct CompareStrip: View {
    let lib: Library
    @ObservedObject var compare: CompareLists

    var body: some View {
        HStack(spacing: 14) {
            ViewThatFits(in: .horizontal) {
                choice("Only in ", 40)
                ForEach([40, 28, 22, 16, 11], id: \.self) { choice("", $0) }
            }.layoutPriority(1)
            if compare.side == .both, !compare.found.files.isEmpty {
                Button { lib.selectTracks(compare.found.files) } label: {
                    Text("\(compare.found.files.count) in another file").font(.system(size: 13)).monospacedDigit()
                        .underline(color: Theme.tertiary).foregroundStyle(Theme.secondary).fixedSize().frame(height: 34).contentShape(Rectangle())
                }.help("The same track in another file. Click to select.")
            }
            Spacer(minLength: 0)
        }.padding(.horizontal, 19).frame(height: 50)
        Rule()
    }

    private func choice(_ only: String, _ longest: Int) -> some View {
        StudioSegments(label: "Show", values: CompareLists.Side.allCases, value: Binding(get: { compare.side }, set: compare.pick), height: 34, title: { side in
            switch side {
            case .first: return only + short(compare.names[0], longest) + "  " + compare.found.first.count.formatted()
            case .both: return (only.isEmpty ? "Both" : "In both") + "  " + compare.found.both.count.formatted()
            case .second: return only + short(compare.names[1], longest) + "  " + compare.found.second.count.formatted()
            }
        }, hint: { side in
            let name = side == .first ? compare.names[0] : side == .second ? compare.names[1] : ""
            return name.count > longest ? name : ""
        }).fixedSize()
    }

    private func short(_ name: String, _ longest: Int) -> String {
        name.count <= longest ? name : name.prefix(longest / 2).trimmingCharacters(in: .whitespaces) + "…" + name.suffix(longest / 2 - 1).trimmingCharacters(in: .whitespaces)
    }
}
