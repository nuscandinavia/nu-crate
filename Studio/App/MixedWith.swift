import AppKit
import StudioKit
import SwiftUI

@_silgen_name("nu_neighbors_open")
private func neighborsOpen(_ history: UnsafePointer<UInt8>?, _ length: Int) -> OpaquePointer?
@_silgen_name("nu_neighbors_of")
private func neighborsOf(_ index: OpaquePointer, _ id: UnsafePointer<UInt8>?, _ length: Int, _ size: UnsafeMutablePointer<Int>) -> UnsafeMutablePointer<UInt8>?
@_silgen_name("nu_neighbors_close")
private func neighborsClose(_ index: OpaquePointer)

struct Neighbors: Decodable {
    struct One: Decodable, Identifiable {
        let id: String, count, last: Int
        init(from decoder: Decoder) throws {
            var row = try decoder.unkeyedContainer()
            (id, count, last) = (try row.decode(String.self), try row.decode(Int.self), try row.decode(Int.self))
        }
    }
    var before = [One](), after = [One]()
}

private final class NeighborIndex: @unchecked Sendable {
    private let index: OpaquePointer

    init?(_ history: Data) {
        guard let index = history.withUnsafeBytes({ neighborsOpen($0.bindMemory(to: UInt8.self).baseAddress, $0.count) }) else { return nil }
        self.index = index
    }
    deinit { neighborsClose(index) }

    func of(_ id: String) -> Neighbors? {
        var id = id
        let found = id.withUTF8 { id in kernelAnswer { neighborsOf(index, id.baseAddress, id.count, $0) } }
        return found.flatMap { try? JSONDecoder().decode(Neighbors.self, from: $0) }
    }
}

@MainActor final class PlayNeighbors: ObservableObject {
    @Published private var index: NeighborIndex?
    private(set) var built = 0
    private var last: (id: String, found: Neighbors)?
    nonisolated(unsafe) private var print: Int?

    nonisolated func read(_ history: Data) {
        var hasher = Hasher()
        history.withUnsafeBytes { hasher.combine(bytes: $0) }
        let mark = hasher.finalize()
        guard mark != print else { return }
        print = mark
        let next = NeighborIndex(history)
        DispatchQueue.main.async { [self] in
            last = nil
            built += 1
            index = next
        }
    }

    func of(_ id: String) -> Neighbors {
        if let last, last.id == id { return last.found }
        let found = index?.of(id) ?? Neighbors()
        last = (id, found)
        return found
    }
}

@MainActor private enum SecondClick {
    private static var wait: Any?

    static func then(_ work: @escaping () -> Void) {
        stop()
        let turn = NSEvent.addLocalMonitorForEvents(matching: [.leftMouseDown, .rightMouseDown, .keyDown]) { event in
            stop()
            guard event.type == .leftMouseDown, event.clickCount == 2 else { return event }
            work()
            return nil
        }
        wait = turn
        DispatchQueue.main.asyncAfter(deadline: .now() + NSEvent.doubleClickInterval) { if wait as AnyObject? === turn as AnyObject? { stop() } }
    }
    private static func stop() {
        if let wait { NSEvent.removeMonitor(wait) }
        wait = nil
    }
}

struct MixedWith: View {
    let lib: Library, song: Song
    @ObservedObject private var past: PlayNeighbors
    @State private var open = Set<String>()
    private static let short = 2

    init(lib: Library, song: Song) {
        (self.lib, self.song) = (lib, song)
        past = lib.past.near
    }

    var body: some View {
        let near = past.of(song.id), sides = [("Before", known(near.before)), ("After", known(near.after))].filter { !$0.1.isEmpty }
        if !sides.isEmpty {
            VStack(alignment: .leading, spacing: 5) {
                ForEach(sides, id: \.0) { name, all in side(name, all) }
            }
            .font(Theme.text(12.5))
            .accessibilityElement(children: .contain).accessibilityLabel("Mixed with")
            .onChange(of: song.id) { open = [] }
        }
    }

    private func known(_ all: [Neighbors.One]) -> [(one: Neighbors.One, song: Song)] { all.compactMap { one in lib.tracks[one.id].map { (one, $0) } } }

    private func side(_ name: String, _ all: [(one: Neighbors.One, song: Song)]) -> some View {
        let left = open.contains(name) ? 0 : max(0, all.count - Self.short)
        return HStack(alignment: .top, spacing: 9) {
            VStack(alignment: .leading, spacing: 0) {
                Text(name).frame(height: 22)
                if left > 0 {
                    Button { open.insert(name) } label: { Text("+\(left)").monospacedDigit().frame(width: 40, height: 22, alignment: .leading).contentShape(Rectangle()) }
                        .accessibilityLabel("Show \(left) more " + name.lowercased())
                }
            }.foregroundStyle(Theme.tertiary).frame(width: 40, alignment: .leading)
            VStack(alignment: .leading, spacing: 0) {
                ForEach(Array(all.dropLast(left).enumerated()), id: \.offset) { _, row in NeighborRow(lib: lib, song: row.song, count: row.one.count, side: name) }
            }
        }
    }
}

private struct NeighborRow: View {
    let lib: Library, song: Song, count: Int, side: String
    @State private var hover = false

    var body: some View {
        HStack(spacing: 6) {
            (Text(song.title).foregroundStyle(hover ? Theme.ink : Theme.secondary) + Text("  " + song.artist).foregroundStyle(Theme.tertiary)).frame(maxWidth: .infinity, alignment: .leading)
            if count > 1 { Text("\(count)×").monospacedDigit().foregroundStyle(Theme.tertiary).fixedSize() }
        }
        .lineLimit(1).frame(height: 22).contentShape(Rectangle())
        .onHover { hover = $0 }
        .draggable(DeckDropTarget.prefix + song.id) {
            Text(song.title).fontWeight(.medium).lineLimit(1).frame(maxWidth: 280, alignment: .leading).fixedSize().padding(10).background(.black).foregroundStyle(.white).font(Theme.text(13.5))
        }
        .onTapGesture {
            show()
            SecondClick.then { [lib, song] in lib.load(song.id, to: lib.active) }
        }
        .background(DeckTrackMenu.Target { [lib, song] _ in TrackMenu(lib: lib, song: song, ids: [song.id], select: show).build() })
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text([side, song.title, song.artist].joined(separator: ", "))).accessibilityValue(count > 1 ? "\(count) times" : "")
        .accessibilityAddTraits(.isButton)
        .accessibilityAction { show() }
        .accessibilityAction(named: "Load") { _ = lib.load(song.id, to: lib.active) }
    }

    private func show() {
        if !lib.rows.contains(song.id) { lib.choose("all") }
        lib.selected = song.id
    }
}
