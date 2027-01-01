import SwiftUI
import StudioKit

@MainActor enum PlaylistDraft {
    static var ids = [String]()
    static var renamed: Shelf?
    fileprivate static var name = ""
    static var given: String?
    static var title: String { renamed == nil ? Panel.create.rawValue : "Rename playlist" }
}

struct PlaylistName: View {
    let lib: Library
    @State private var name = ""

    private var button: String {
        PlaylistDraft.renamed != nil ? "Rename" : PlaylistDraft.ids.isEmpty ? "Create" : "Create with \(trackCount(PlaylistDraft.ids.count))"
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack {
                StudioField(title: "Playlist name", text: $name)
                Button(action: save) { Text(button).monospacedDigit().fixedSize().outline(true) }
                    .disabled(name.trimmingCharacters(in: .whitespaces).isEmpty || name == PlaylistDraft.renamed?.name)
            }
            if PlaylistDraft.renamed == nil, PlaylistDraft.ids.isEmpty {
                Button {
                    lib.smartFromName(name)
                    PlaylistDraft.name = ""
                } label: { Text("Intelligent playlist…").outline() }
            }
        }
        .padding(25).frame(width: 450)
        .onAppear { name = PlaylistDraft.renamed?.name ?? PlaylistDraft.given ?? PlaylistDraft.name }
        .onChange(of: name) { if PlaylistDraft.renamed == nil, PlaylistDraft.given == nil { PlaylistDraft.name = name } }
        .onDisappear { (PlaylistDraft.ids, PlaylistDraft.renamed) = ([], nil) }
    }

    private func save() {
        if let old = PlaylistDraft.renamed {
            guard old.kind == 4 ? lib.smartChange(["do": "rename", "id": old.id, "name": name]) : lib.persist(lib.custom.map { $0.id == old.id ? $0.named(name) : $0 }) else { return }
        } else {
            let ids = PlaylistDraft.ids, shelf = Shelf(id: UUID().uuidString, name: name, parent: "root", order: 0, kind: 0, ids: ids, unavailable: false)
            guard lib.persist([shelf] + lib.custom) else { return }
            PlaylistDraft.name = ""
            if ids.isEmpty { lib.choose(shelf.id) } else if !lib.playingOrder.made(shelf.id, in: lib) { lib.hint("\(trackCount(ids.count)) added to “\(shelf.name)”.") }
        }
        lib.panel = nil
    }
}

extension Shelf {
    func named(_ name: String) -> Shelf { Shelf(id: id, name: name, parent: parent, order: order, kind: kind, ids: ids, unavailable: unavailable) }
}

struct ShelfMenu: ViewModifier {
    let lib: Library
    let shelf: Shelf
    @State private var asking = false

    func body(content: Content) -> some View {
        content
            .contextMenu {
                if shelf.kind == 0 { Button("Add tracks…") { lib.chooseSongs(.list(shelf.id, nil)) } }
                Button("Rename…") {
                    PlaylistDraft.renamed = shelf
                    lib.panel = .create
                }
                Button(PlayingOrder.name) { lib.orderList(shelf.id) }.disabled(shelf.ids.count < 2)
                Button("Export to USB…") {
                    UsbModel.wanted = shelf.id
                    lib.choose(shelf.id)
                    lib.panel = .export
                }.disabled(shelf.ids.isEmpty)
                SaveListButton(lib: lib, shelf: shelf)
                CompareButton(lib: lib, shelf: shelf)
                PrepareStems(lib: lib, ids: shelf.ids)
                Divider()
                Button("Delete…") { asking = true }
            }
            .alert("Delete “\(shelf.name)”?", isPresented: $asking) {
                Button("Cancel", role: .cancel) {}
                Button("Delete", role: .destructive) { Self.delete(shelf, in: lib) }
            } message: { Text(shelf.ids.isEmpty ? "This playlist is empty." : "\(trackCount(shelf.ids.count)) \(shelf.ids.count == 1 ? "stays" : "stay") in your library.") }
    }

    static func delete(_ shelf: Shelf, in lib: Library) {
        lib.deletePlaylist(shelf)
    }
}
