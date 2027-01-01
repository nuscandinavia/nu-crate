import SwiftUI
import StudioKit

struct AddedPanel: View {
    @ObservedObject var lib: Library
    private let question = AddedSongs.question
    static let short = 4

    private struct Row: Identifiable { let id: Int, name, line: String }

    private var rows: [Row] {
        guard let question else { return [] }
        return question.like.map { at in
            let item = question.find.items[at], song = item.song
            let name = [song?.artist ?? "", song?.title ?? ""].filter { !$0.isEmpty }.joined(separator: " – ")
            return Row(id: at, name: name, line: (item.id == nil ? "Also in these files as " : "In your library as ") + item.theirs + ", new file is " + item.kind)
        }
    }
    private var twice: Bool { question.map { q in q.like.allSatisfy { q.find.items[$0].id == nil } } ?? false }

    var body: some View {
        let rows = rows, one = rows.count == 1, better = question?.better == true
        VStack(alignment: .leading, spacing: 0) {
            Text(twice ? (one ? "The same track is in here twice" : "\(trackCount(rows.count)) are in here twice")
                 : one ? "This track is already in your library" : "\(trackCount(rows.count)) are already in your library")
                .font(Theme.brand(20)).monospacedDigit().fixedSize(horizontal: false, vertical: true).accessibilityAddTraits(.isHeader)
            VStack(alignment: .leading, spacing: 10) {
                ForEach(rows.prefix(Self.short)) { row in
                    VStack(alignment: .leading, spacing: 3) {
                        Text(row.name).foregroundStyle(Theme.ink)
                        Text(row.line).foregroundStyle(Theme.secondary)
                    }.fixedSize(horizontal: false, vertical: true).accessibilityElement(children: .combine)
                }
                if rows.count > Self.short { Text("And \((rows.count - Self.short).formatted()) more").foregroundStyle(Theme.secondary).monospacedDigit() }
            }.padding(.top, 14)
            HStack(spacing: 10) {
                Button(action: cancel) { Text("Cancel").outline() }.keyboardShortcut(.cancelAction)
                Spacer(minLength: 0)
                choice(twice ? "Add both" : "Add too", better) { decide(true) }
                choice(twice ? "Add one" : one ? "Use the one here" : "Use the ones here", !better) { decide(false) }
            }.padding(.top, 22)
        }
        .padding(25).frame(width: 450, alignment: .leading)
        .onDisappear { AddedSongs.question = nil }
    }

    @ViewBuilder private func choice(_ title: String, _ main: Bool, _ work: @escaping () -> Void) -> some View {
        let button = Button(action: work) { Text(title).fontWeight(.medium).outline(main) }
        if main { button.keyboardShortcut(.defaultAction) } else { button }
    }

    private func cancel() { lib.panel = nil }

    private func decide(_ both: Bool) {
        guard lib.panel == .added, let question else { return }
        lib.panel = nil
        lib.add(question.find, to: question.target, twice: both ? Set(question.like) : [], here: question.here)
    }
}

struct AddedMenu: ViewModifier {
    let lib: Library, target: AddTarget
    func body(content: Content) -> some View {
        content.contextMenu {
            Button("Add tracks…") { lib.chooseSongs(target) }
            if case .list(let shelf, _) = target {
                UsbShelfButton(lib: lib, shelf: shelf)
                if let list = lib.lists.first(where: { $0.id == shelf }) {
                    SaveListButton(lib: lib, shelf: list)
                    CompareButton(lib: lib, shelf: list)
                    PrepareStems(lib: lib, ids: list.ids)
                }
            }
        }
    }
}
