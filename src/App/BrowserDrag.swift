import SwiftUI
import StudioKit

struct BrowserPlaylistDrop: ViewModifier {
    let lib: Library
    let shelf: String
    @State private var over = false

    func body(content: Content) -> some View {
        if shelf == TagStore.folder {
            target(content).contextMenu { TagListActions(lib: lib) }
        } else if shelf == "all" || shelf == "root" {
            target(content).modifier(AddedMenu(lib: lib, target: shelf == "all" ? .collection : .folder("root")))
        } else if let own = lib.custom.first(where: { $0.id == shelf }) {
            target(content).modifier(ShelfMenu(lib: lib, shelf: own))
        } else if let own = lib.smart.shelves[shelf], own.kind == 4 {
            content.modifier(SmartMenu(lib: lib, shelf: own))
        } else if lib.smart.shelves[shelf]?.kind == 1 {
            target(content).modifier(SmartFolderMenu(lib: lib, folder: shelf))
        } else if let list = lib.smart.shelves[shelf] ?? lib.catalog.lists.first(where: { $0.id == shelf }), list.kind == 0, !list.unavailable {
            target(content).modifier(AddedMenu(lib: lib, target: .list(shelf, nil)))
        } else { content }
    }

    private func target(_ content: Content) -> some View {
        content.overlay {
            RoundedRectangle(cornerRadius: 7).strokeBorder(Theme.ink).opacity(over ? 1 : 0).allowsHitTesting(false)
        }.dropDestination(for: SongDrop.self) { items, _ in lib.take(items, on: shelf) } isTargeted: { over = $0 }
    }
}
