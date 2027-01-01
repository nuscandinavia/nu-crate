import StudioKit
import SwiftUI

private struct SmartLine: Identifiable, Equatable {
    let id = UUID()
    var row: SmartRow
}

struct SmartEditor: View {
    let lib: Library
    @State private var name = ""
    @State private var all = true
    @State private var lines = [SmartLine]()
    @State private var words: SmartWords?
    @State private var count = 0
    @State private var missing = Set<Int>()
    @State private var saved = SmartDraft()
    @State private var failure = ""

    private static let shown = 8, step: CGFloat = 42
    private var target: String? { SmartSheet.id }
    private var place: String { target ?? "" }
    private var draft: SmartDraft { SmartDraft(name: name, all: all, rows: lines.map(\.row)) }
    private var blocked: String? {
        if words == nil { return "The library is still being read." }
        if name.trimmingCharacters(in: .whitespaces).isEmpty { return "Give it a name." }
        if !missing.isEmpty { return "Fill in every rule." }
        return nil
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            StudioField(title: "Playlist name", text: $name).padding(.bottom, 16)
            HStack(spacing: 10) {
                Text("Match")
                StudioSegments(label: "Match", values: [true, false], value: $all) { $0 ? "All" : "Any" }
                Text("of these rules")
            }.foregroundStyle(Theme.secondary).padding(.bottom, 8)
            if let words {
                ScrollView {
                    VStack(spacing: 0) {
                        ForEach($lines) { $line in
                            SmartRuleRow(words: words, row: $line.row, single: lines.count == 1) {
                                add(after: line.id)
                            } remove: {
                                lines.removeAll { $0.id == line.id }
                            }.frame(height: Self.step)
                        }
                    }
                }.scrollDisabled(lines.count <= Self.shown).frame(height: CGFloat(min(max(lines.count, 1), Self.shown)) * Self.step)
            }
            if target == nil, !SmartSheet.note.isEmpty {
                Text(SmartSheet.note).font(Theme.text(12.5)).foregroundStyle(Theme.secondary).fixedSize(horizontal: false, vertical: true).padding(.top, 10)
            }
            Rule().padding(.top, 14)
            HStack(spacing: 12) {
                Text(trackCount(count)).monospacedDigit().foregroundStyle(Theme.ink)
                Text(failure.isEmpty ? blocked ?? "" : failure).foregroundStyle(failure.isEmpty ? Theme.tertiary : Theme.warning)
                Spacer()
                if target != nil, draft != saved { Button { show(saved) } label: { Text("Revert").outline() } }
                Button(action: save) { Text(target == nil ? "Create" : "Save").outline(true) }.disabled(blocked != nil || target != nil && draft == saved)
            }.padding(.top, 14)
        }
        .padding(.horizontal, 22).padding(.vertical, 18).frame(width: 760)
        .onAppear(perform: open)
        .onChange(of: draft) { measure() }
        .onDisappear {
            SmartSheet.left[place] = draft == saved ? nil : draft
            (SmartSheet.id, SmartSheet.parent, SmartSheet.start, SmartSheet.note) = (nil, nil, nil, "")
        }
    }

    private func open() {
        words = lib.smart.ready ? try? lib.smart.ask(["do": "words"]) : nil
        saved = SmartDraft()
        if let target {
            do { saved = try lib.smart.ask(["do": "open", "id": target]) } catch { failure = error.localizedDescription }
        } else if let start = SmartSheet.start { saved = start }
        show(SmartSheet.left[place] ?? saved)
        measure()
    }

    private func show(_ draft: SmartDraft) {
        (name, all, lines) = (draft.name, draft.all, draft.rows.map { SmartLine(row: $0) })
    }

    private func add(after id: UUID) {
        guard let at = lines.firstIndex(where: { $0.id == id }) else { return }
        var row = lines[at].row
        (row.left, row.right, row.kept) = (["text", "tag"].contains(words?.property(row.property)?.kind) ? "" : row.left, "", nil)
        lines.insert(SmartLine(row: row), at: at + 1)
    }

    private func measure() {
        struct Found: Decodable { let tracks: Int, missing: [Int] }
        var request: [String: Any] = ["do": "count", "draft": SmartStore.plain(draft)]
        request["id"] = target
        guard let found: Found = try? lib.smart.ask(request) else { return }
        (count, missing) = (found.tracks, Set(found.missing))
    }

    private func save() {
        do {
            let next = draft
            try lib.smartSave(next, id: target, parent: SmartSheet.parent)
            saved = next
            lib.panel = nil
        } catch { failure = error.localizedDescription }
    }
}

private struct SmartRuleRow: View {
    let words: SmartWords
    @Binding var row: SmartRow
    let single: Bool
    let add: () -> Void, remove: () -> Void

    private var property: SmartWords.Property? { words.property(row.property) }

    var body: some View {
        HStack(spacing: 10) {
            if let property {
                StudioChoice(label: "Property", values: words.properties.map(\.name), value: Binding(get: { row.property }, set: change)) {
                    words.property($0)?.label ?? $0
                }.frame(width: 138, alignment: .leading)
                StudioChoice(label: "Comparison", values: property.operators.map(\.id), value: Binding(get: { row.operator }, set: compare)) { id in
                    property.operators.first { $0.id == id }?.label ?? "Choose"
                }.frame(width: 158, alignment: .leading)
                SmartValue(words: words, kind: property.kind, row: $row).frame(maxWidth: .infinity, alignment: .leading)
            } else {
                Text("This rule is from a newer Rekordbox. It stays as it is.").foregroundStyle(Theme.tertiary)
                Spacer()
            }
            HStack(spacing: 0) {
                SmallButton("minus", "Remove this rule", action: remove).disabled(single)
                SmallButton("plus", "Add a rule below", action: add)
            }
        }
    }

    private func change(_ name: String) {
        guard name != row.property, let next = words.property(name) else { return }
        let same = property?.kind == next.kind
        row.property = name
        guard !same else { return }
        (row.right, row.unit) = ("", "")
        switch next.kind {
        case "text": (row.operator, row.left) = (8, "")
        case "tag": (row.operator, row.left) = (8, words.tags.first { !$0.gone }?.id ?? "")
        case "color": (row.operator, row.left) = (1, "1")
        case "stars": (row.operator, row.left) = (1, "5")
        case "date": (row.operator, row.left, row.unit) = (6, "1", "month")
        default: (row.operator, row.left) = (1, "")
        }
    }

    private func compare(_ next: Int) {
        let past = [6, 7]
        if property?.kind == "date", past.contains(next) != past.contains(row.operator) {
            (row.left, row.right, row.unit) = past.contains(next) ? ("1", "", "month") : (SmartStore.today, "", "")
        }
        if next == 5, row.right.isEmpty {
            row.right = property?.kind == "stars" ? "5" : property?.kind == "date" ? SmartStore.today : ""
        }
        if next != 5 { row.right = "" }
        row.operator = next
    }
}

private struct SmartValue: View {
    let words: SmartWords, kind: String
    @Binding var row: SmartRow

    var body: some View {
        HStack(spacing: 8) {
            switch kind {
            case "text": text
            case "stars": pair { SmartStars(value: $0) }
            case "color": colors
            case "tag": tags
            case "date" where [6, 7].contains(row.operator):
                StudioField(title: "Number", text: $row.left).frame(width: 74)
                StudioChoice(label: "Unit", values: ["day", "month"], value: $row.unit) { row.left == "1" ? $0 : $0 + "s" }
            case "date": pair { SmartDate(value: $0) }
            default: pair { StudioField(title: kind == "time" ? "0:00" : "Number", text: $0).frame(width: 92) }
            }
        }
    }

    @ViewBuilder private func pair(@ViewBuilder _ field: (Binding<String>) -> some View) -> some View {
        field($row.left)
        if row.operator == 5 {
            Text("to").foregroundStyle(Theme.tertiary)
            field($row.right)
        }
    }

    @ViewBuilder private var text: some View {
        if row.property == "key", [1, 2].contains(row.operator) {
            StudioChoice(label: "Key", values: words.keys.contains(row.left) ? words.keys : [row.left] + words.keys, value: $row.left) { $0.isEmpty ? "Empty" : $0 }
        } else {
            StudioField(title: [1, 2].contains(row.operator) ? "Empty" : "Text", text: $row.left)
            if row.property == "genre" {
                Menu {
                    ForEach(words.genres.prefix(60), id: \.self) { genre in Button(genre) { row.left = genre } }
                } label: {
                    Image(systemName: "chevron.down").font(.system(size: 11, weight: .medium)).foregroundStyle(Theme.secondary).frame(width: 28, height: 34).contentShape(Rectangle())
                }.menuStyle(.button).menuIndicator(.hidden).buttonStyle(.plain).fixedSize().accessibilityLabel("Genres in the library").help("Genres in the library")
            }
        }
    }

    private var colors: some View {
        HStack(spacing: 2) {
            ForEach([0] + TrackPalette.order.filter { $0 > 0 }, id: \.self) { i in
                let name = words.colors.first { $0.id == i }?.name ?? TrackPalette.names[i], on = row.left == "\(i)"
                Button { row.left = "\(i)" } label: {
                    ZStack {
                        if i == 0 {
                            Image(systemName: "nosign").font(Theme.text(14)).foregroundStyle(Theme.secondary)
                        } else {
                            Circle().fill(TrackPalette.colors[i]).frame(width: 15, height: 15)
                        }
                        Circle().strokeBorder(on ? Theme.ink : .clear, lineWidth: 1.3).frame(width: 23, height: 23)
                    }.frame(width: 28, height: 34).contentShape(Rectangle())
                }.buttonStyle(.plain).help(name).accessibilityLabel(name).accessibilityAddTraits(on ? .isSelected : [])
            }
        }
    }

    private var tags: some View {
        let groups = words.tags.reduce(into: [(String, [SmartWords.Tag])]()) { list, tag in
            guard !tag.gone else { return }
            if list.last?.0 == tag.group { list[list.count - 1].1.append(tag) } else { list.append((tag.group, [tag])) }
        }
        let chosen = words.tags.first { $0.id == row.left }
        return Menu {
            ForEach(groups.indices, id: \.self) { at in
                Section(groups[at].0) {
                    ForEach(groups[at].1, id: \.id) { tag in Button(tag.name) { row.left = tag.id } }
                }
            }
        } label: {
            HStack(spacing: 6) {
                Text(chosen.map { $0.gone ? $0.name + " (deleted)" : $0.name } ?? (row.left.isEmpty ? "Choose a tag" : "A tag that is gone")).font(.system(size: 12.5, weight: .medium))
                Image(systemName: "chevron.down").font(.system(size: 10, weight: .medium)).foregroundStyle(Theme.secondary)
            }.foregroundStyle(Theme.ink).padding(.horizontal, 12).frame(height: 30).contentShape(Capsule()).overlay(Capsule(style: .circular).strokeBorder(StudioInk.edge))
        }.menuStyle(.button).menuIndicator(.hidden).buttonStyle(.plain).fixedSize().accessibilityLabel("My Tag").accessibilityValue(chosen?.name ?? "")
    }
}

private struct SmartStars: View {
    @Binding var value: String

    var body: some View {
        let shown = Int(value) ?? 0
        HStack(spacing: 0) {
            ForEach(1...5, id: \.self) { n in
                Button { value = "\(BrowserRating.target(old: shown, star: n))" } label: {
                    Image(systemName: "star.fill").font(.system(size: 13)).foregroundStyle(n <= shown ? Theme.ink : Theme.faint).frame(width: 22, height: 34).contentShape(Rectangle())
                }.buttonStyle(.plain).accessibilityLabel("\(n) of 5").accessibilityAddTraits(n == shown ? .isSelected : [])
            }
        }
    }
}

private struct SmartDate: View {
    @Binding var value: String
    @State private var open = false

    private static let format: DateFormatter = {
        let format = DateFormatter()
        format.locale = Locale(identifier: "en_US_POSIX")
        format.calendar = Calendar(identifier: .gregorian)
        format.dateFormat = "yyyy-MM-dd"
        return format
    }()

    var body: some View {
        HStack(spacing: 0) {
            StudioField(title: "YYYY-MM-DD", text: $value).monospacedDigit().frame(width: 116)
            SmallButton("calendar", "Choose a day") { open = true }.popover(isPresented: $open, arrowEdge: .bottom) {
                DatePicker("Day", selection: Binding(get: { Self.format.date(from: value) ?? Date() }, set: { value = Self.format.string(from: $0) }), displayedComponents: .date)
                    .datePickerStyle(.graphical).labelsHidden().padding(14).background(.black).preferredColorScheme(.dark).tint(.white)
                    .studioFocusBoundary { open = false }
            }
        }
    }
}
