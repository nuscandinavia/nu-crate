import SwiftUI
import StudioKit

struct BrowserTable: View {
    @AppStorage("studio.keyHighlights") private var keyHighlights = true
    @AppStorage("studio.showRelative") private var relatives = true
    @AppStorage("studio.showAdjacent") private var adjacent = true
    @AppStorage("studio.camelot") private var normalize = true
    @AppStorage(RowSize.key) private var rowHeight = RowSize.initial
    @AppStorage("studio.artFill") private var artFill = true
    @AppStorage(WaveTone.key) private var colored = false
    @State private var editing = false
    @ObservedObject var lib: Library
    @ObservedObject private var selection: BrowserSelection

    init(lib: Library) {
        self.lib = lib
        selection = lib.selection
    }

    private func match(_ key: String) -> Int {
        guard keyHighlights, !lib.masterKey.isEmpty else { return 0 }
        let relation = CueKernel.relation(key, master: lib.masterKey)
        if relation == 2 && !relatives || relation == 3 && !adjacent { return 0 }
        return relation
    }

    private var grid: BrowserGrid {
        BrowserGrid(lib: lib, rowHeight: CGFloat(rowHeight), camelot: normalize, fill: artFill, colored: colored, relation: match, edits: { editing = $0 })
    }

    var body: some View {
        grid
            .preference(key: CrateHandlesEscapeKey.self, value: editing)
            .onChange(of: normalize) { if lib.sort == "Key" { lib.rebuild() } }
            .overlay {
                if lib.rows.isEmpty {
                    Text(lib.folder == TagStore.folder && lib.tagList.isEmpty ? "No tagged tracks" : lib.folder == CompareLists.folder && lib.compare.rows.isEmpty ? "No tracks" : lib.query.isEmpty && !lib.sifted ? "Empty playlist" : "No matches").foregroundStyle(Theme.tertiary)
                }
            }
    }
}
