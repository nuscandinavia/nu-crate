import SwiftUI
import StudioKit

struct ArrivalsPage: View, SettingsPane {
    let lib: Library
    @ObservedObject var model: Arrivals
    @MainActor static var pick: (NSOpenPanel) -> [URL] = { $0.runModal() == .OK ? $0.urls : [] }
    @State private var plain = true
    @State private var listing = false

    init(lib: Library, model: Arrivals? = nil) { (self.lib, self.model) = (lib, model ?? .shared) }

    private var rules: ArrivalRules { model.state.rules }
    private func bind<T>(_ path: WritableKeyPath<ArrivalRules, T>) -> Binding<T> { Binding(get: { rules[keyPath: path] }, set: { new in model.set { $0[keyPath: path] = new } }) }
    private var folders: [String] { rules.folders.isEmpty ? [Arrivals.downloads] : rules.folders.map(\.path) }
    private func short(_ path: String) -> String { (path as NSString).abbreviatingWithTildeInPath }

    var body: some View {
        check("Automatic import", Binding(get: { rules.on }, set: { model.turnOn($0) })).onAppear { Task { await model.settle() } }.task { plain = await Self.usual(lib) }
        note("Watched folders · active while NU CRATE is open · macOS permission for Downloads required once")
        VStack(spacing: 0) {
            ForEach(Array(folders.enumerated()), id: \.element) { n, path in
                HStack(spacing: 10) {
                    Image(systemName: "folder").foregroundStyle(Theme.tertiary).frame(width: 18)
                    Text(short(path)).textCase(nil).lineLimit(1).truncationMode(.middle)
                    Spacer(minLength: 0)
                    if n == 0 { Button(action: add) { Text("Add folder").outline() } }
                    if folders.count > 1 {
                        Button { model.set { $0.folders.removeAll { $0.path == path } } } label: {
                            Image(systemName: "xmark").font(.system(size: 10, weight: .bold)).foregroundStyle(Theme.secondary).frame(width: 30, height: 32).contentShape(Rectangle())
                        }.accessibilityLabel("Remove \(short(path))")
                    }
                }.frame(height: n == 0 ? 36 : 32)
            }
        }
        if rules.on { choices }
    }

    @ViewBuilder private var choices: some View {
        divider()
        heading("Files")
        choose("When added", [true, false], Binding(get: { rules.tidy }, set: { tidy in model.set { if $0.home.isEmpty { $0.home = Arrivals.music }; $0.tidy = tidy } })) { $0 ? "Move to music folder" : "Leave in place" }
        Group {
            row("Music folder", spoken: true) {
                Text(short(rules.home.isEmpty ? Arrivals.music : rules.home)).textCase(nil).foregroundStyle(Theme.secondary).lineLimit(1).truncationMode(.middle)
                Button(action: move) { Text("Change").outline() }
            }
            choose("Sort by", ArrivalRules.templates, bind(\.template)) { ["Nothing", "Genre", "Month"][ArrivalRules.templates.firstIndex(of: $0) ?? 0] }
        }.disabled(!rules.tidy).opacity(rules.tidy ? 1 : 0.5)
        check("Convert to AIFF", Binding(get: { rules.turn == .aiff }, set: { new in model.set { $0.turn = new ? .aiff : .off } }))
        if rules.turn != .off { note("Lossless sources only · originals kept") }
        divider()
        heading("Tracks")
        choose("Playlist", ArrivalRules.List.allCases, bind(\.list)) { ["None", "New", "Month", "Genre"][ArrivalRules.List.allCases.firstIndex(of: $0) ?? 0] }
        check("Set grid and cues", bind(\.cues))
        check("Remove “(Original Mix)”", Binding(get: { rules.plain ?? plain }, set: { new in model.set { $0.plain = new } }))
        check("Trash extracted ZIP files", bind(\.clear))
        if !model.troubles.isEmpty {
            row(model.troubles.count == 1 ? "1 skipped or pending" : "\(model.troubles.count.formatted()) skipped or pending", spoken: true) {
                Button { listing = true } label: { Text("Show").outline() }.popover(isPresented: $listing, arrowEdge: .leading) { ArrivalsList(model: model).preferredColorScheme(.dark) }
            }
        }
    }

    private static func usual(_ lib: Library) async -> Bool {
        let titles = lib.tracks.values.map(\.title)
        return await Task.detached(priority: .utility) {
            let whole = titles.count { $0.range(of: "(original mix)", options: .caseInsensitive) != nil }
            return whole < 20 || whole * 50 < titles.count
        }.value
    }
    private func panel(_ prompt: String, _ words: String) -> NSOpenPanel {
        let panel = NSOpenPanel()
        (panel.canChooseFiles, panel.canChooseDirectories, panel.canCreateDirectories) = (false, true, true)
        (panel.prompt, panel.message) = (prompt, words)
        return panel
    }
    private func add() {
        let panel = panel("Add", "Folders to watch")
        panel.allowsMultipleSelection = true
        let picked = Self.pick(panel).map(\.path)
        guard !picked.isEmpty else { return }
        model.set { rules in
            if rules.folders.isEmpty { rules.folders = [.init(path: Arrivals.downloads)] }
            rules.folders += picked.filter { path in !rules.folders.contains { $0.path == path } }.map { .init(path: $0) }
        }
    }
    private func move() {
        guard let to = Self.pick(panel("Choose", "Music folder")).first else { return }
        model.set { $0.home = to.path }
    }
}
