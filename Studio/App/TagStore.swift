import SwiftUI
import StudioKit

@_silgen_name("nu_studio_tags_open")
private func tagsOpen(_ path: UnsafePointer<UInt8>?, _ length: Int, _ state: UnsafeMutablePointer<Int32>) -> OpaquePointer
@_silgen_name("nu_studio_tags_read")
private func tagsRead(_ tags: OpaquePointer, _ size: UnsafeMutablePointer<Int>) -> UnsafePointer<UInt8>?
@_silgen_name("nu_studio_tags_edit")
private func tagsEdit(_ tags: OpaquePointer, _ edit: Int32, _ ids: UnsafePointer<UInt8>?, _ length: Int,
                      _ target: UnsafePointer<UInt8>?, _ size: Int, _ error: UnsafeMutablePointer<Int32>) -> Int
@_silgen_name("nu_studio_tags_close")
private func tagsClose(_ tags: OpaquePointer)

final class TagStore {
    static let folder = "tags", name = "Tag List", file = "tag-list.json"
    enum Edit: Int32 { case add, remove, move, clear, undo, order, redo }
    private let store: OpaquePointer
    private(set) var ids = [String]()
    private(set) var note: String?

    init(_ url: URL?) {
        var state: Int32 = 0
        if var path = url?.path { store = path.withUTF8 { tagsOpen($0.baseAddress, $0.count, &state) } } else { store = tagsOpen(nil, 0, &state) }
        if state < 0 { note = "The Tag List was damaged and starts empty. The old file is kept in the data folder." }
        if state > 0 { note = "The Tag List cannot be opened, so changes to it are not saved. Restore a backup under Settings › Library › Files and backups." }
        read()
    }

    deinit { tagsClose(store) }

    private func read() {
        var size = 0
        guard let text = tagsRead(store, &size) else { return }
        ids = String(decoding: UnsafeBufferPointer(start: text, count: size), as: UTF8.self).split(separator: "\n").map(String.init)
    }

    func edit(_ edit: Edit, _ ids: [String], before target: String) -> Int {
        var ids = ids.joined(separator: "\n"), target = target, error: Int32 = 0
        let count = ids.withUTF8 { ids in
            target.withUTF8 { tagsEdit(store, edit.rawValue, ids.baseAddress, ids.count, $0.baseAddress, $0.count, &error) }
        }
        note = error == 0 ? nil : "The Tag List could not be saved. \(String(cString: strerror(error)))."
        read()
        return count
    }
}

extension Library {
    func toggleTags(_ ids: [String]) {
        let known = ids.filter { tracks[$0] != nil }, missing = known.filter { !tagged.contains($0) }
        guard !known.isEmpty else { return }
        editTags(missing.isEmpty ? .remove : .add, missing.isEmpty ? known : missing)
    }

    func addTags(_ ids: [String]) {
        if editTags(.add, ids) == 0 { hint((ids.count == 1 ? "This track is" : "These tracks are") + " already in the Tag List.") }
    }

    func moveTags(_ ids: [String], to row: Int) {
        editTags(.move, ids, before: entries.indices.contains(row) ? entries[row].track : "")
    }

    func clearTags() {
        if editTags(.clear) > 0, tagStore.note == nil { hint("Tag List cleared. ⌘Z undoes it.") }
    }

    func playlistFromTags() {
        PlaylistDraft.ids = tagList
        panel = .create
    }
}

struct TagListActions: View {
    @ObservedObject var lib: Library

    var body: some View {
        Group {
            Button("Create playlist from Tag List…") { lib.playlistFromTags() }
            Button(PlayingOrder.name) { lib.orderList(TagStore.folder) }.disabled(lib.tagList.count < 2)
            PrepareStems(lib: lib, ids: lib.tagList)
            Button("Clear Tag List") { lib.clearTags() }
        }.disabled(lib.tagList.isEmpty)
    }
}
