import AppKit

@MainActor enum KeyCommands {
    static let hands: [String: MidiCommands.Hand] = [
        "redo": .press { lib, _ in lib.redo() },
        "search.all": .press { lib, _ in lib.choose("all"); lib.filterFocus = true },
        "search": .press { lib, _ in lib.filterFocus = true },
        "filter": .press { lib, _ in if !lib.paged { lib.quick.open.toggle() } },
        "playlist.new": .press { lib, _ in lib.panel = .create },
        "loop.new": .press { $1.toggleBeats() },
        "memory.show": .press { CuePanels.toggle($0, $1, .memory) },
        "hotcue.panel.c": .press { CuePanels.toggle($0, $1, .cue) },
        "zoom.reset": .press { $1.zoom(0) },
        "browse.up": .press { lib, _ in lib.move(-1) },
        "browse.down": .press { lib, _ in lib.move(1) },
        "select.up": .press { lib, _ in lib.extendSelection(-1) },
        "select.down": .press { lib, _ in lib.extendSelection(1) },
        "select.all": .press { lib, _ in lib.selectAllTracks() },
        "remove": .press { lib, _ in lib.removeEntries() },
        "remove.all": .press { lib, _ in lib.askRemoval() },
        "find": .press { lib, _ in
            let id = lib.current.id
            if !lib.rows.contains(id) { lib.choose("all") }
            lib.selected = id
        },
        "analyze": .press { lib, _ in Analyses.shared.start(lib.selectedTracks, in: lib) },
        "analyze.key": .press { lib, _ in Analyses.shared.keys.start(lib.selectedTracks, in: lib) },
        "menu": .press { _, _ in if let window = NSApp.mainWindow { _ = TrackMenu.open(in: window) } },
        "rows.larger": .press { _, _ in RowSize.step(larger: true) },
        "rows.smaller": .press { _, _ in RowSize.step(larger: false) },
        "settings": .press { lib, _ in lib.settings() },
    ]
}
