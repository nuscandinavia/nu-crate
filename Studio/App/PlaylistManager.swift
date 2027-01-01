import AppKit
import SwiftUI
import StudioKit

struct ManagerMark: Equatable {
    let text: String
    var hint = ""
    var strong = true
}

struct ManagerComing {
    static let new = "new:"
    let tree: ManagerTree
    private(set) var marks = [String: ManagerMark]()
    let made: Set<String>

    init(_ held: ManagerTree, _ plan: ManagerTree, matched: [String: String], diff: ManagerDiff?) {
        var places = [[String]: String]()
        for row in held.rows where places[row.path + [row.folder ? "/" : ""]] == nil { places[row.path + [row.folder ? "/" : ""]] = row.id }
        var shelves = Dictionary(held.rows.map { ($0.id, $0.item) }) { a, _ in a }, order = held.rows.map(\.id), at = [String: String](), fresh = Set<String>()
        for row in plan.rows {
            if let id = matched[row.id] ?? places[row.path + [row.folder ? "/" : ""]], let there = shelves[id] {
                at[row.id] = id
                guard !row.folder, let now = diff?.mac[row.id], now.differs, now.badge != "Only here" || matched[row.id] != nil else { continue }
                shelves[id]?.ids = row.item.ids
                marks[id] = ManagerMark(text: "Changed", hint: there.name == row.item.name ? now.hint : "Now called \(row.name)")
            } else {
                let id = Self.new + row.id
                at[row.id] = id
                shelves[id] = Shelf(id: id, name: row.item.name, parent: row.ancestors.last.flatMap { at[$0] } ?? "root", order: 1_000_000 + order.count, kind: row.item.kind, ids: row.item.ids, unavailable: false)
                order.append(id)
                fresh.insert(id)
                if !row.folder, !held.rows.isEmpty { marks[id] = ManagerMark(text: "New") }
            }
        }
        for row in held.rows where !row.folder && marks[row.id] == nil {
            guard let now = diff?.usb[row.id], now.differs, !matched.values.contains(row.id) else { continue }
            marks[row.id] = now.badge == "Only here" ? ManagerMark(text: "Only on the USB", strong: false) : ManagerMark(text: now.badge, hint: now.hint, strong: false)
        }
        tree = ManagerTree(order.compactMap { shelves[$0] })
        made = fresh.intersection(tree.folders)
    }
}

private struct ManagerTreePane: View {
    let tree: ManagerTree
    let filter: String
    var marks = [String: ManagerMark]()
    var changesOnly = false
    @Binding var expanded: Set<String>
    var selected: Binding<Set<String>>?
    var leaving: ((ManagerTree.Row) -> Bool)?
    var remove: ((ManagerTree.Row) -> Void)?
    var empty = "No playlists"
    @State private var hover: String?
    private var flat: Bool { changesOnly || !filter.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }

    var body: some View {
        let rows = tree.visible(filter, expanded: expanded, only: changesOnly ? Set(marks.keys).union(leaving.map { leaves in tree.rows.filter(leaves).map(\.id) } ?? []) : nil)
        ScrollView {
            LazyVStack(spacing: 1) {
                ForEach(rows) { row in line(row) }
            }.padding(.vertical, 8).padding(.horizontal, 12)
        }
        .overlay {
            if rows.isEmpty { Text(changesOnly ? "No differences" : flat ? "No matches" : empty).foregroundStyle(Theme.tertiary) }
        }
    }
    private func choose(_ ids: Set<String>) {
        guard let selected else { return }
        if ids.isSubset(of: selected.wrappedValue) { selected.wrappedValue.subtract(ids) } else { selected.wrappedValue.formUnion(ids) }
    }
    private func open(_ id: String) {
        if !expanded.insert(id).inserted { expanded.remove(id) }
    }
    private func line(_ row: ManagerTree.Row) -> some View {
        let enabled = !row.selectable.isEmpty, chosen = selected?.wrappedValue ?? []
        let checked = enabled && row.selectable.isSubset(of: chosen)
        let mixed = !checked && !row.selectable.isDisjoint(with: chosen)
        let depth = flat ? 0 : min(6, row.ancestors.count)
        let gone = leaving?(row) ?? false, tall = flat && !row.caption.isEmpty
        return HStack(spacing: 7) {
            if selected != nil {
                Button { choose(row.selectable) } label: {
                    Image(systemName: checked ? "checkmark.square.fill" : mixed ? "minus.square.fill" : "square").font(.system(size: 15)).frame(width: 25, height: 30)
                        .foregroundStyle(checked || mixed ? Theme.ink : Theme.tertiary).contentShape(Rectangle())
                }.disabled(!enabled).accessibilityLabel(row.name)
                .accessibilityValue(checked ? "Selected" : mixed ? "Partially selected" : "Unselected")
            }
            Button {
                if row.folder { open(row.id) } else { choose(row.selectable) }
            } label: {
                HStack(spacing: 8) {
                    if row.folder {
                        Image(systemName: expanded.contains(row.id) ? "chevron.down" : "chevron.right")
                            .font(.system(size: 10, weight: .semibold)).frame(width: 10)
                    }
                    Image(systemName: row.folder ? "folder" : row.id == UsbModel.track ? "music.note" : row.id == UsbModel.view ? "line.3.horizontal.decrease" : row.item.kind == 4 ? "gearshape" : "music.note.list")
                        .frame(width: 16).foregroundStyle(Theme.secondary)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(row.name).font(Theme.text(13.5, row.folder ? .medium : .regular)).lineLimit(1)
                        if tall { Text(row.caption).font(Theme.text(11.5)).foregroundStyle(Theme.tertiary).lineLimit(1).truncationMode(.middle) }
                    }
                    Spacer(minLength: 0)
                    if row.id == UsbModel.view {
                        Text("Current view").font(Theme.text(11.5)).foregroundStyle(Theme.tertiary).fixedSize()
                    }
                    if gone {
                        Text("Removed").font(Theme.text(11.5, .medium)).foregroundStyle(Theme.ink).fixedSize()
                    } else if row.item.unavailable {
                        Image(systemName: "exclamationmark.triangle").help("Playlist unavailable").accessibilityLabel("Playlist unavailable")
                    } else if !row.folder, let mark = marks[row.id] {
                        Text(mark.text).font(Theme.text(11.5, .medium)).foregroundStyle(mark.strong ? Theme.ink : Theme.tertiary).fixedSize().help(mark.hint)
                    }
                    if !row.folder {
                        Text(row.item.ids.count.formatted()).font(Theme.text(12.5)).monospacedDigit()
                            .foregroundStyle(Theme.secondary).frame(minWidth: 38, alignment: .trailing)
                    }
                }.opacity(gone ? 0.5 : 1).padding(.leading, CGFloat(depth) * 17).padding(.trailing, 10)
                    .frame(height: tall ? 44 : 33).contentShape(Rectangle())
            }.allowsHitTesting(row.folder || selected != nil && enabled)
            if let remove {
                Button { remove(row) } label: {
                    Image(systemName: gone ? "arrow.uturn.backward" : "xmark").font(.system(size: 11, weight: .semibold)).foregroundStyle(Theme.secondary).frame(width: 28, height: 33).contentShape(Rectangle())
                }.opacity(hover == row.id ? 1 : 0).help(gone ? "Keep on USB" : "Remove from USB").accessibilityLabel((gone ? "Keep " : "Remove ") + row.name)
            }
        }
        .padding(.leading, 6)
        .background(RoundedRectangle(cornerRadius: 6).fill(hover == row.id ? Theme.hover : .clear))
        .onHover { inside in if inside { hover = row.id } else if hover == row.id { hover = nil } }
        .modifier(UsbRowMenu(gone: gone, remove: remove.map { remove in { remove(row) } }))
    }
}

struct PlaylistManager: View {
    @ObservedObject var lib: Library
    @StateObject private var round: UsbRound
    @State private var openMac = Set<String>()
    @State private var shut = Set<String>()
    @State private var query = ""
    @FocusState private var searching: Bool
    @State private var changesOnly = false
    @State private var details = false
    @State private var inspection: UsbInspection?
    @State private var settings: Bool
    @State private var place: StickPlace

    init(lib: Library, view: Bool = false) { self.init(lib: lib, usb: UsbModel(lib, view: view)) }
    init(lib: Library, usb: @autoclosure @escaping () -> UsbModel, settings: StickPlace? = nil) { self.init(lib: lib, round: UsbRound(usb()), settings: settings) }
    init(lib: Library, round: @autoclosure @escaping () -> UsbRound, settings: StickPlace? = nil) {
        self.lib = lib
        _round = StateObject(wrappedValue: round())
        _settings = State(initialValue: settings != nil)
        _place = State(initialValue: settings ?? StickPlace())
    }
    private var usb: UsbModel { round.usb }
    private var held: Bool { usb.phase != .idle || round.stage != .idle }
    private var opened: Bool { settings && !held }
    private var name: String { usb.destination?.name ?? usb.location?.lastPathComponent ?? usb.unread?.name ?? "No USB" }
    private var label: String? {
        switch usb.phase {
        case .done(let ejected):
            if usb.sync.on { return ejected ? "Ejected" : "Updated" }
            guard !ejected, let d = usb.destination, let receipt = usb.receipt else { return "Exported" }
            return "Exported   ·   \(max(0, d.free - receipt.bytes).formatted(.byteCount(style: .file))) free"
        case .failed: return usb.sync.on ? "Update stopped" : "Export stopped"
        case .formatting: return usb.format?.drive?.about ?? "Reading…"
        default: return usb.destination?.label
        }
    }
    private var coming: ManagerComing {
        ManagerComing(usb.destination?.tree ?? ManagerTree(), usb.sync.on || usb.destination?.blank == true ? usb.plan.tree : ManagerTree(),
                      matched: (usb.sync.stick?.matched ?? [:]).mapValues(String.init), diff: usb.diff)
    }
    private static let list: CGFloat = 336

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 0) {
                search.frame(width: Self.list).disabled(held)
                Rule(vertical: true)
                header
            }.frame(height: 65)
            Rule()
            HStack(spacing: 0) {
                library.frame(width: Self.list).disabled(held)
                Rule(vertical: true)
                VStack(spacing: 0) { content }.frame(maxWidth: .infinity, maxHeight: .infinity)
            }
            Rule()
            footer
        }
        .foregroundStyle(Theme.ink).background(Theme.paper)
        .onAppear { openMac = lib.opened; round.appear() }
        .onChange(of: usb.location) { changesOnly = false; shut = [] }
        .onReceive(NSWorkspace.shared.notificationCenter.publisher(for: NSWorkspace.didMountNotification)) { _ in
            if usb.phase == .idle || usb.phase == .done(ejected: true) { round.appear() }
        }
        .onReceive(NSWorkspace.shared.notificationCenter.publisher(for: NSWorkspace.didUnmountNotification)) { info in
            if let root = info.userInfo?[NSWorkspace.volumeURLUserInfoKey] as? URL {
                if inspection?.destination == root.path { inspection = nil }
                round.gone(root)
            }
        }
        .sheet(isPresented: $details) { report }
        .sheet(item: $inspection) { target in
            UsbCheckSheet(target: target) { inspection = nil }
        }
        .preference(key: CrateHandlesEscapeKey.self, value: usb.phase == .formatting || opened)
        .studioEscape {
            guard opened else { return false }
            toggle()
            return true
        }
    }

    private func toggle() {
        SceneFocus.shared.rest()
        withAnimation(SceneMotion.change) { settings.toggle() }
    }
    private var search: some View {
        HStack(spacing: 8) {
            Image(systemName: "magnifyingglass").foregroundStyle(Theme.tertiary)
            TextField("Search playlists", text: $query, prompt: Text(verbatim: "")).textFieldStyle(.plain)
                .studioPrompt("Search playlists", shown: query.isEmpty && !searching)
                .focused($searching).defaultFocus($searching, false).onExitCommand { searching = false }
            if !query.isEmpty {
                Button { query = "" } label: { Image(systemName: "xmark.circle.fill") }.accessibilityLabel("Clear search")
            }
        }.padding(.horizontal, 12).frame(height: 34).studioFieldBorder(searching).padding(.horizontal, 18)
    }
    private var library: some View {
        let marks = changesOnly ? (usb.diff?.mac ?? [:]).filter { $0.value.differs }.mapValues { ManagerMark(text: $0.badge, hint: $0.hint) } : [:]
        return VStack(spacing: 0) {
            HStack(spacing: 10) {
                let ids = Set(usb.local.visible(query, expanded: usb.local.folders, only: changesOnly ? Set(marks.keys) : nil).filter { !$0.folder && !$0.item.unavailable && $0.id != UsbModel.view && $0.id != UsbModel.track }.map(\.id))
                let checked = !ids.isEmpty && ids.isSubset(of: usb.selected)
                Text(usb.selected.isEmpty ? count(usb.local.leaves - (usb.single == nil ? 0 : 1), "playlist") : "\(usb.selected.count.formatted()) chosen")
                    .foregroundStyle(Theme.tertiary).monospacedDigit()
                Spacer()
                if checked || query.isEmpty && !changesOnly && !usb.selected.isEmpty {
                    Button { if checked { usb.selected.subtract(ids) } else { usb.selected = [] } } label: { Text("Clear").foregroundStyle(Theme.secondary) }
                } else {
                    Button { usb.selected.formUnion(ids) } label: { Text(query.isEmpty && !changesOnly ? "Choose all" : "Choose results").foregroundStyle(Theme.secondary) }
                        .disabled(ids.isEmpty)
                }
            }.font(Theme.text(12.5, .medium)).padding(.horizontal, 20).frame(height: 40)
            ManagerTreePane(tree: usb.local, filter: query, marks: marks, changesOnly: changesOnly, expanded: $openMac, selected: $round.usb.selected)
        }
    }

    @ViewBuilder private var header: some View {
        HStack(spacing: 12) {
            if opened {
                Button(action: toggle) {
                    HStack(spacing: 12) {
                        Image(systemName: "chevron.left").font(.system(size: 14, weight: .medium)).foregroundStyle(Theme.secondary).frame(width: 22)
                        Text("USB settings").font(Theme.brand(16))
                    }.frame(height: 44).contentShape(Rectangle())
                }.accessibilityLabel("Back from USB settings").accessibilityValue(lib.stick.origin)
                Spacer(minLength: 0)
            } else {
                UsbMark(height: 20).frame(width: 22).foregroundStyle(usb.location == nil ? Theme.tertiary : Theme.ink)
                VStack(alignment: .leading, spacing: 3) {
                    Text(round.heading?.0 ?? name).font(Theme.brand(16)).lineLimit(1)
                    Text(round.heading?.1 ?? label ?? (usb.reading ? "Reading…" : usb.unread != nil ? "Not readable by players" : usb.location == nil ? "Not connected" : "Not available"))
                        .fitting(!held && usb.destination?.blank == false ? usb.destination?.inside : nil)
                        .font(Theme.text(12.5)).foregroundStyle(Theme.tertiary).monospacedDigit().lineLimit(1)
                }
                Spacer(minLength: 8)
                if !held { more }
            }
        }.padding(.horizontal, 22).frame(height: 65)
    }
    private var folders: Set<String> { coming.tree.folders }
    private var allOpen: Bool { usb.local.folders.isSubset(of: openMac) }
    private func openAll() {
        let open = !allOpen
        openMac = open ? usb.local.folders : []
        let all = folders
        expanded.wrappedValue = open ? all : []
    }
    private var expanded: Binding<Set<String>> {
        Binding { usb.openUSB.union(coming.made.subtracting(shut)) } set: { next in
            shut = coming.made.subtracting(next)
            usb.openUSB = next.filter { !$0.hasPrefix(ManagerComing.new) }
        }
    }
    private var more: some View {
        Menu {
            Button("USB settings", action: toggle)
            if let location = usb.location {
                Button("Check USB…") {
                    inspection = UsbInspection(destination: location.path, key: usb.sync.stick?.key)
                }.disabled(usb.reading || lib.exportBusy)
            }
            Divider()
            if usb.diff != nil { Toggle("Differences only", isOn: $changesOnly) }
            if !usb.local.folders.isEmpty { Button(allOpen ? "Close all folders" : "Open all folders", action: openAll) }
            if let location = usb.location { Button("Read again") { usb.inspect(location) }.disabled(usb.reading) }
            Divider()
            if !round.many {
                ForEach(round.solo.volumes) { volume in
                    Toggle(volume.name, isOn: Binding { volume.url.path == usb.location?.path } set: { _ in round.open(volume.url) })
                }
            }
            Button("Other folder…") { round.browse() }
            if usb.formats != nil || !round.solo.drives.isEmpty { Divider() }
            if let target = usb.formats, usb.location != nil { Button("Format \(name)…") { round.format(target) } }
            ForEach(round.solo.drives) { drive in Button("Format \(drive.name)…") { round.format(drive.node) } }
        } label: {
            Image(systemName: "ellipsis").font(.system(size: 14, weight: .semibold)).frame(width: 34, height: 34).overlay(Circle().strokeBorder(StudioInk.edge)).contentShape(Circle())
        }.menuStyle(.button).menuIndicator(.hidden).buttonStyle(.plain).fixedSize()
            .help("USB settings and more").accessibilityLabel("USB settings and more").accessibilityAction(named: "USB settings", toggle)
    }

    @ViewBuilder private var content: some View {
        if round.stage != .idle { UsbRunsView(round: round) } else {
            if opened { page } else {
                if round.many { UsbRows(round: round) }
                pane
            }
        }
    }
    private var page: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 10) {
                UsbSettingsPage(lib: lib, stick: lib.stick, place: $place)
                Rule().padding(.vertical, 9)
                HStack(spacing: 14) {
                    Text(PlayerSettings.converts).accessibilityHidden(true)
                    Spacer(minLength: 0)
                    Toggle(PlayerSettings.converts, isOn: Binding { lib.stick.player.convert } set: { lib.stick.player.convert = $0 }).toggleStyle(.switch).labelsHidden()
                }.frame(minHeight: 29)
            }.padding(.horizontal, 28).padding(.top, 24).padding(.bottom, 20)
        }.scrollBounceBehavior(.basedOnSize)
    }
    @ViewBuilder private var pane: some View {
        switch usb.phase {
        case .running: UsbRunning(progress: usb.progress, name: usb.destination?.name ?? "")
        case .done(let ejected): done(ejected)
        case .failed: failed
        case .formatting: if let format = usb.format { UsbFormatStep(format: format, back: usb.endFormat, erase: usb.erase) }
        case .idle:
            if usb.reading {
                ProgressView().controlSize(.small).frame(maxWidth: .infinity, maxHeight: .infinity)
            } else if let d = usb.destination {
                StickBar(past: lib.past, root: usb.location)
                if usb.sync.on {
                    UsbPairNotes(round: round)
                    UsbUpdateNotes(usb: usb)
                } else if d.blank { notes }
                let coming = coming
                ManagerTreePane(tree: coming.tree, filter: query, marks: coming.marks, changesOnly: changesOnly, expanded: expanded,
                                leaving: { usb.leaving($0) }, remove: usb.sync.on || d.blank ? remove : nil, empty: usb.sync.on || d.blank ? "Select playlists on the left" : "No playlists")
            } else { connect }
        }
    }
    private func remove(_ row: ManagerTree.Row) {
        guard row.id.hasPrefix(ManagerComing.new) else { return usb.remove(row) }
        let own = String(row.id.dropFirst(ManagerComing.new.count))
        usb.selected.subtract(usb.local.rows.first { $0.id == own }?.selectable ?? [own])
    }
    private var connect: some View {
        UsbEnd(symbol: usb.unread == nil ? nil : "exclamationmark", title: usb.unread.map { "Players cannot read \($0.name)" } ?? "Connect a USB",
               text: usb.unread == nil ? "Or export to an empty folder on this Mac." : "Format it to use it.") {
            if let target = usb.formats { Button { round.format(target) } label: { Text("Format…").outline(true) }.accessibilityHint("Asks before it erases anything") }
            else { Button { round.browse() } label: { Text("Choose a folder…").outline() } }
        }
    }
    private var notes: some View {
        VStack(alignment: .leading, spacing: 0) {
            if let space = usb.space { UsbNotice(text: space, blocks: true) {} }
            ForEach(UsbProblem.allCases) { kind in
                if let items = usb.problems[kind] { UsbProblemRow(usb: usb, kind: kind, items: items) }
            }
            if usb.player.convert {
                UsbNotice(text: "FLAC, ALAC and AAC become AIFF on the USB", blocks: false) { Button { usb.setConvert(false) } label: { Text("Keep originals") } }
            }
            if !usb.leftOut.isEmpty {
                UsbNotice(text: usb.leftOut.count == 1 ? "1 track left out" : "\(usb.leftOut.count.formatted()) tracks left out", blocks: false) { Button { usb.leftOut = [] } label: { Text("Put back") } }
            }
        }.padding(.horizontal, 22)
    }
    private func done(_ ejected: Bool) -> some View {
        UsbEnd(symbol: "checkmark", title: ejected ? "\(usb.destination?.name ?? "USB") is ejected" : "\(usb.destination?.name ?? "USB") is ready",
                      text: usb.sync.receipt.map { ejected ? "You can unplug it now." : $0.line + "\nThe library was read back and matches." + ($0.note.map { "\n\n" + $0 } ?? "") } ?? (ejected ? "You can unplug it now. Connect another blank USB to export the same playlists again." : usb.folder ? "The library was read back and matches." : "Every file was read back and matches.")) {
            if !ejected {
                if usb.folder {
                    if let url = usb.location { Button { NSWorkspace.shared.activateFileViewerSelecting([url]) } label: { Text("Show in Finder").outline() } }
                } else {
                    Button { usb.eject() } label: { Label("Eject", systemImage: "eject").outline(true) }
                }
                if let url = usb.location { Button { usb.inspect(url) } label: { Text("View contents").outline() } }
            }
        }
    }
    private var failed: some View {
        UsbEnd(symbol: "exclamationmark", title: usb.sync.on ? "Not updated" : "Not exported", text: usb.status) {
            Button { if let url = usb.location { usb.inspect(url) } else { usb.clear() } } label: { Text("Back").outline() }
        }
    }

    @ViewBuilder private var footer: some View {
        if round.many || round.stage != .idle { UsbManyFoot(round: round) { details = true } } else { foot }
    }
    private var foot: some View {
        HStack(spacing: 12) {
            VStack(alignment: .leading, spacing: 4) {
                Text(usb.summary).font(Theme.text(13.5, .medium)).monospacedDigit()
                if !usb.message.isEmpty && usb.phase != .failed {
                    Button { details = true } label: { Text(usb.message).font(Theme.text(12.5)).lineLimit(1).foregroundStyle(Theme.secondary) }
                        .disabled(usb.reading).accessibilityHint("Shows the full message")
                } else if let d = usb.destination, usb.phase == .idle, d.writable, usb.needed > 0, usb.needed <= d.free {
                    Text("\((d.free - usb.needed).formatted(.byteCount(style: .file))) free after the export").font(Theme.text(12.5)).foregroundStyle(Theme.tertiary).monospacedDigit()
                }
            }
            Spacer(minLength: 5)
            switch usb.phase {
            case .idle where usb.sync.on:
                Button { usb.askUpdate() } label: {
                    Text("Update \(usb.sync.stick?.name ?? "USB")").lineLimit(1).frame(maxWidth: 280).fixedSize().outline(usb.updates)
                }.disabled(!usb.updates).modifier(UsbQuestion(usb: usb))
            case .idle where usb.destination?.blank != true: EmptyView()
            case .idle:
                Button { usb.start() } label: {
                    Text(usb.destination?.writable == true ? "Export to \(usb.destination!.name)" : "Export").lineLimit(1).frame(maxWidth: 280).fixedSize().outline(usb.ready)
                }.disabled(!usb.ready)
            case .running: UsbCancel(progress: usb.progress) { usb.cancel() }
            case .formatting: if let format = usb.format { UsbFormatCancel(format: format) }
            default: EmptyView()
            }
        }.padding(.horizontal, 22).frame(height: 69)
    }
    private var report: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack { Text("Details").font(Theme.brand(17)); Spacer(); SmallButton("xmark", "Close") { details = false }.keyboardShortcut(.cancelAction) }
            ScrollView { Text(round.many ? round.message : usb.message).frame(maxWidth: .infinity, alignment: .leading).textSelection(.enabled) }
        }.padding(22).frame(width: 490, height: 240).background(.black).foregroundStyle(Theme.ink).buttonStyle(.plain).font(Theme.text(13.5)).tint(.white).studioFocusBoundary { details = false }
    }
}

struct UsbInspection: Identifiable, Encodable {
    let destination: String
    let key: String?
    var id: String { destination }
    var name: String { (destination as NSString).lastPathComponent }
    struct Report: Decodable {
        struct Catalog: Decodable { let name: String; let tracks, playlists: Int }
        let catalogs: [Catalog], issues: Int, examples: [String]
    }

    func check(_ line: ExportLine, _ report: @escaping @Sendable (ExportProgress) -> Void) async throws -> Report {
        let decoder = JSONDecoder()
        let last = try await ExportTool.follow(["--check-usb"], self, line) { data in
            if let next = try? decoder.decode(ExportProgress.self, from: data) { report(next) }
        }
        if let stop = try? decoder.decode(UsbStop.self, from: last) { throw stop }
        guard let result = try? decoder.decode(Report.self, from: last) else {
            throw UsbStop(error: "The check stopped before it finished. Reconnect the USB and try again", canceled: false, kind: nil)
        }
        return result
    }
}

private struct UsbCheckSheet: View {
    let target: UsbInspection
    let close: () -> Void
    @State private var line = ExportLine()
    @State private var step = ExportProgress()
    @State private var report: UsbInspection.Report?
    @State private var failure: String?

    private func run() async {
        do {
            let result = try await target.check(line) { next in
                Task { @MainActor in step = next }
            }
            guard !Task.isCancelled else { return }
            report = result
        } catch { failure = error.localizedDescription }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack {
                Text("USB check").font(Theme.brand(17))
                Text(target.name).lineLimit(1).foregroundStyle(Theme.secondary)
                Spacer()
                SmallButton("xmark", "Close", action: close).keyboardShortcut(.cancelAction)
            }
            Rule()
            if let failure {
                Text("Check incomplete").font(Theme.text(14, .medium))
                Text(failure).textSelection(.enabled)
                Spacer()
            } else if let report {
                Text(report.issues == 0 ? "No issues found" : count(report.issues, "issue")).font(Theme.text(14, .medium))
                ForEach(report.catalogs, id: \.name) { catalog in
                    HStack {
                        Text(catalog.name)
                        Spacer()
                        Text("\(count(catalog.playlists, "playlist")) · \(count(catalog.tracks, "track"))").monospacedDigit()
                    }
                }
                if report.issues > 0 {
                    Rule()
                    ScrollView {
                        Text(report.examples.joined(separator: "\n\n")).frame(maxWidth: .infinity, alignment: .leading).textSelection(.enabled)
                    }
                    if report.examples.count < report.issues {
                        Text("Showing the first \(report.examples.count) issues.").foregroundStyle(Theme.secondary)
                    }
                } else { Spacer() }
            } else {
                Text(step.total == 0 ? "Reading libraries…" : "Checking track \(step.done + 1) of \(step.total.formatted())").monospacedDigit()
                UsbBar(part: step.part)
                Text(step.title).lineLimit(1).foregroundStyle(Theme.secondary)
                Spacer()
                HStack { Spacer(); Button(action: close) { Text("Cancel").outline() } }
            }
            Rule()
            Text("Checks the playlists and analysis links on this USB and samples the start and end of each audio file. Test playback on your players before the gig.")
                .font(Theme.text(12.5)).foregroundStyle(Theme.secondary).fixedSize(horizontal: false, vertical: true)
        }
        .padding(22).frame(width: 500, height: 380).background(Theme.paper).foregroundStyle(Theme.ink)
        .buttonStyle(.plain).font(Theme.text(13.5)).tint(.white).studioFocusBoundary { close() }
        .task { await run() }
        .onDisappear { line.cancel() }
    }
}

struct UsbBar: View {
    let part: Double
    var body: some View {
        GeometryReader { area in
            Capsule().fill(Theme.faint).overlay(alignment: .leading) {
                Capsule().fill(Theme.ink).frame(width: max(4, area.size.width * part))
            }
        }.frame(height: 4).accessibilityHidden(true)
    }
}

struct UsbNotice<Action: View>: View {
    let text: String
    let blocks: Bool
    @ViewBuilder let action: Action
    var body: some View {
        HStack(spacing: 10) {
            Circle().fill(blocks ? Theme.ink : .clear).overlay(Circle().strokeBorder(blocks ? .clear : Theme.tertiary)).frame(width: 7, height: 7)
                .accessibilityLabel(blocks ? "Stops the export" : "Note")
            Text(text).foregroundStyle(blocks ? Theme.ink : Theme.secondary).monospacedDigit().fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 6)
            action.font(Theme.text(12.5, .medium)).fixedSize()
        }.font(Theme.text(13)).padding(.vertical, 5).frame(minHeight: 34)
    }
}

private struct UsbProblemRow: View {
    let usb: UsbModel
    let kind: UsbProblem
    let items: [Readiness.Item]
    @State private var open = false
    var body: some View {
        UsbNotice(text: kind.text(items.count), blocks: kind.blocks) {
            HStack(spacing: 14) {
                if kind.blocks { Button { usb.leaveOut(kind) } label: { Text("Leave out") } }
                if kind == .limited { Button { usb.setConvert(true) } label: { Text("Convert to AIFF") } }
                Button { open = true } label: { Text("Show").foregroundStyle(Theme.secondary) }
                    .popover(isPresented: $open, arrowEdge: .trailing) { UsbProblemList(usb: usb, title: kind.text(items.count), items: items) }
            }
        }
    }
}

struct UsbProblemList: View {
    let usb: UsbModel
    let title: String
    let items: [Readiness.Item]
    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(title).font(Theme.brand(15)).padding(.horizontal, 16).frame(height: 46)
            Rule()
            ScrollView {
                LazyVStack(spacing: 0) {
                    ForEach(items) { item in UsbProblemTrack(usb: usb, item: item) }
                }.padding(6)
            }.frame(height: min(290, CGFloat(items.count) * 46 + 12))
        }.frame(width: 330).background(.black).foregroundStyle(Theme.ink).buttonStyle(.plain).tint(.white)
    }
}

private struct UsbProblemTrack: View {
    let usb: UsbModel
    let item: Readiness.Item
    @State private var hover = false
    var body: some View {
        let song = usb.lib.tracks[item.id]
        let name = song?.title.trimmingCharacters(in: .whitespaces) ?? ""
        Button { usb.reveal(item.id) } label: {
            VStack(alignment: .leading, spacing: 3) {
                Text(name.isEmpty ? "Untitled track" : name).font(Theme.text(13)).lineLimit(1)
                Text(item.note.isEmpty ? song?.artist ?? "" : item.note).font(Theme.text(12)).foregroundStyle(Theme.tertiary).lineLimit(1)
            }.frame(maxWidth: .infinity, minHeight: 46, alignment: .leading).padding(.horizontal, 10)
                .background(RoundedRectangle(cornerRadius: 6).fill(hover ? Theme.hover : .clear)).contentShape(Rectangle())
        }.disabled(song == nil).onHover { hover = $0 }.accessibilityHint("Shows the track in the browser")
    }
}

private struct UsbRunning: View {
    @ObservedObject var progress: UsbProgress
    let name: String
    private var title: String {
        if progress.stopping { return "Stopping…" }
        switch progress.step.stage {
        case "reading": return "Reading \(name)"
        case "preparing": return "Checking tracks"
        case "converting": return "Converting to AIFF"
        case "verifying": return "Verifying the library"
        case "writing": return "Writing to \(name)"
        default: return "Collecting audio"
        }
    }
    private var line: String {
        let s = progress.step
        if s.stage == "writing" { return "Keep the USB connected." }
        guard s.total > 0 else { return " " }
        let count = "\(min(s.total, s.done + 1).formatted()) of \(s.total.formatted())"
        return s.title.trimmingCharacters(in: .whitespaces).isEmpty ? count : count + "   ·   " + s.title
    }
    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack(alignment: .firstTextBaseline) {
                Text(title).font(Theme.brand(19))
                Spacer()
                Text(progress.step.part.formatted(.percent.precision(.fractionLength(0)))).font(Theme.text(15, .medium)).monospacedDigit()
            }
            UsbBar(part: progress.step.part)
            Text(line).font(Theme.text(13)).foregroundStyle(Theme.secondary).monospacedDigit().lineLimit(1)
        }.frame(width: 420).frame(maxWidth: .infinity, maxHeight: .infinity)
            .accessibilityElement(children: .ignore).accessibilityLabel(title)
            .accessibilityValue(progress.step.part.formatted(.percent.precision(.fractionLength(0))) + ". " + line)
    }
}

private struct UsbCancel: View {
    @ObservedObject var progress: UsbProgress
    let action: () -> Void
    var body: some View {
        Button(action: action) { Text(progress.stopping ? "Stopping…" : "Cancel").outline() }.disabled(progress.stopping)
    }
}

struct UsbEnd<Actions: View>: View {
    let symbol: String?
    let title, text: String
    @ViewBuilder let actions: Actions
    var body: some View {
        VStack(spacing: 12) {
            Group {
                if let symbol { Image(systemName: symbol).font(.system(size: 19, weight: .semibold)) } else { UsbMark(height: 24) }
            }.frame(width: 52, height: 52).overlay(Circle().strokeBorder(Theme.ink, lineWidth: 1.5)).padding(.bottom, 6).accessibilityHidden(true)
            Text(title).font(Theme.brand(19)).multilineTextAlignment(.center)
            Text(text).font(Theme.text(13.5)).foregroundStyle(Theme.secondary).multilineTextAlignment(.center).textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
            HStack(spacing: 10) { actions }.padding(.top, 10)
        }.frame(maxWidth: 400).padding(20).frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

#if STUDIO_MANAGER_TESTS
import AVFoundation

@main
struct ManagerTests {
    // Exercise the same Swift JSON payload and read-only listing as the UI.
    // Use only a synthetic tone in a new project-local test directory.
    static func roundTrip() async throws {
        let fm=FileManager.default
        let root=UsbVolume.real(studioURL("build")).appendingPathComponent("manager-test-"+UUID().uuidString)
        try fm.createDirectory(at:root,withIntermediateDirectories:false)
        defer {try? fm.removeItem(at:root)}
        let out=root.appendingPathComponent("export")
        try fm.createDirectory(at:out,withIntermediateDirectories:false)
        let blank=try ManagerDestination.inspect(out)
        precondition(blank.writable && blank.probe==nil)
        let url=root.appendingPathComponent("tone.wav")
        try autoreleasepool {
            let format=AVAudioFormat(standardFormatWithSampleRate:44_100,channels:2)!
            let buffer=AVAudioPCMBuffer(pcmFormat:format,frameCapacity:176400)!
            buffer.frameLength=buffer.frameCapacity
            for channel in 0..<2 {
                let samples=buffer.floatChannelData![channel]
                for i in 0..<Int(buffer.frameLength){samples[i]=0.1*sin(Float(i)*0.063)}
            }
            let settings:[String:Any]=[AVFormatIDKey:kAudioFormatLinearPCM,AVSampleRateKey:44_100,AVNumberOfChannelsKey:2,AVLinearPCMBitDepthKey:16]
            let file=try AVAudioFile(forWriting:url,settings:settings)
            try file.write(from:buffer)
        }
        let song=Song(id:"123",uuid:UUID().uuidString,title:"Tone",artist:"Test",album:"",genre:"",key:"",path:url.path,
                      stamp:"",anlz:"",released:"",rating:0,color:0,duration:4,bpm:120,first:1,hot:["C":1],memory:[1],pinkHot:[],pinkMemory:[],protected:false)
        let lists=[Shelf(id:"1234",name:"Year",parent:"root",order:1,kind:1,ids:[],unavailable:false),
                   Shelf(id:"4321",name:"January",parent:"1234",order:1,kind:0,ids:["123","123"],unavailable:false),
                   Shelf(id:UUID().uuidString,name:"February",parent:"1234",order:2,kind:0,ids:["123"],unavailable:false)]
        let menus=DeviceMenus()
        let job=ExportJob(destination:out.path,categories:menus.cats,sorts:menus.sorts,subColumn:menus.column,
                          tracks:[song],usbIdentity:nil,lists:lists)
        let ready=try JSONDecoder().decode(Readiness.self,from:ExportTool.run(["--check"],job:job))
        precondition(ready.bytes>0 && ready.problems.isEmpty)
        _=try ExportTool.run([],job:job)
        let device=try ManagerDestination.inspect(out)
        precondition(!device.writable && device.tree.leaves==2 && device.library.tracks==1)
        let result=ManagerDiff(ManagerTree(lists),device.tree)
        precondition(result.usb.count==2 && result.usb.values.allSatisfy{!$0.differs})
        for stops in [false,true] {
            let live=root.appendingPathComponent("live-\(stops)")
            try fm.createDirectory(at:live,withIntermediateDirectories:false)
            let next=ExportJob(destination:live.path,categories:menus.cats,sorts:menus.sorts,subColumn:menus.column,
                               tracks:[song],usbIdentity:nil,lists:lists)
            let line=ExportLine()
            if stops {line.cancel()}
            do {
                let receipt=try await ExportTool.watch(next,line){_ in}
                precondition(!stops && receipt.verified && receipt.tracks==1 && receipt.playlists==2)
            } catch let stop as ExportStop {
                precondition(stops && stop.canceled && !stop.partial)
            }
            let left=try fm.contentsOfDirectory(atPath:live.path)
            precondition(left.isEmpty==stops)
        }
        print("PASS. Swift to Rust dual catalog round trip, progress and cancel. \(device.library.format).")
    }

    @MainActor
    static func main() async throws {
        func make(_ id:String,_ name:String,_ parent:String,_ ids:[String],_ kind:Int=0) -> Shelf {
            .init(id:id,name:name,parent:parent,order:0,kind:kind,ids:ids,unavailable:false)
        }
        let folder=make("1","Year","root",["stale"],1)
        let a=make("2","March","1",["10","10","90"])
        let b=make("3","April","1",["90","21"],4)
        let spacer=make("4","  ","root",["10","10"])
        let empty=make("5","Empty","1",[])
        let source=ManagerTree([folder,a,b,spacer,empty])
        let subset=source.export(["2","3","5"])
        precondition(subset.map(\.id)==["1","2","3","5"])
        precondition(subset[0].ids.isEmpty && subset[1].ids == a.ids)
        precondition(ManagerPlan(subset).songs == ["10","90","21"])
        precondition(source.visible("",expanded:[],only:nil).map(\.id)==["1","4"])
        precondition(source.visible("year",expanded:[],only:nil).map(\.id)==["2","3","5"])
        precondition(source.visible("mar",expanded:[],only:nil).map(\.id)==["2"])
        let other=ManagerTree([folder,make("6","March","1",["10","90","10"]),
                               make("7","April","1",["21","21","90"]),spacer])
        let summary=ManagerDiff(source,other)
        precondition(summary.mac["2"]?.badge == "Reordered")
        precondition(summary.usb["7"]?.badge == "Different")
        precondition(summary.mac["5"]?.badge == "Only here")
        precondition(summary.mac["4"]?.differs == false)
        let duplicates=ManagerTree([folder,a,make("6","March","1",a.ids),make("7","April","1",["device:1"])])
        precondition(ManagerDiff(source,duplicates).mac["2"]?.badge=="Ambiguous")
        precondition(ManagerDiff(source,duplicates).mac["3"]?.badge=="Unverified")
        let catalog=try JSONDecoder().decode(LibrarySource.self,from:Data(contentsOf:studioURL("Data/catalog.json")))
        let tree=ManagerTree(catalog.lists.filter{$0.id != "200001"})
        let selection=Set(tree.rows.filter{!$0.folder && !$0.item.unavailable}.map(\.id))
        let plan=ManagerPlan(tree.export(selection))
        precondition(plan.tree.omitted==0 && plan.tree.leaves==selection.count)
        precondition(Set(plan.songs).isSubset(of:Set(catalog.tracks.map(\.id))))
        print("PASS. \(plan.tree.leaves) playlists · \(plan.songs.count) distinct tracks. No device or library writes.")
        if CommandLine.arguments.contains("--roundtrip") {try await roundTrip()}
        if CommandLine.arguments.contains("--preview") {try preview()}
    }
    @MainActor static func preview() throws {
        let app=NSApplication.shared
        app.setActivationPolicy(.prohibited)
        app.appearance=NSAppearance(named:.darkAqua)
        Theme.registerFonts([studioURL("../Resources/NUS.woff2")])
        let root=NSHostingView(rootView:StudioSheet(lib:try Library(),panel:.manager))
        let window=NSWindow(contentRect:NSRect(x:0,y:0,width:1040,height:699),styleMask:.borderless,backing:.buffered,defer:false)
        window.contentView=root
        RunLoop.main.run(until:Date().addingTimeInterval(0.5))
        root.layoutSubtreeIfNeeded()
        guard let rep=root.bitmapImageRepForCachingDisplay(in:root.bounds) else{exit(2)}
        root.cacheDisplay(in:root.bounds,to:rep)
        try rep.representation(using:.png,properties:[:])!.write(to:studioURL("build/Manager.png"))
    }
}
#endif
