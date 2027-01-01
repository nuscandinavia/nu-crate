import AppKit
import StudioKit
import SwiftUI

struct TagFlow: Layout {
    var gap: CGFloat = 6

    private func place(_ width: CGFloat, _ views: Subviews) -> (size: CGSize, spots: [CGRect]) {
        var at = CGPoint.zero, row: CGFloat = 0, widest: CGFloat = 0
        let spots = views.map { view -> CGRect in
            let size = view.sizeThatFits(ProposedViewSize(width: width, height: nil))
            if at.x > 0, at.x + size.width > width { at = CGPoint(x: 0, y: at.y + row + gap); row = 0 }
            defer { at.x += size.width + gap; row = max(row, size.height); widest = max(widest, at.x - gap) }
            return CGRect(origin: at, size: size)
        }
        return (CGSize(width: widest, height: at.y + row), spots)
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        place(proposal.width ?? .infinity, subviews).size
    }
    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        for (view, spot) in zip(subviews, place(bounds.width, subviews).spots) {
            view.place(at: CGPoint(x: bounds.minX + spot.minX, y: bounds.minY + spot.minY), proposal: ProposedViewSize(spot.size))
        }
    }
}

enum TagMark: Equatable {
    case off, some(Int), on
    init(_ count: Int, of all: Int) { self = count == 0 ? .off : count < all ? .some(count) : .on }
    var spoken: String {
        switch self {
        case .off: "Off"
        case .some(let n): "On \(trackCount(n))"
        case .on: "On"
        }
    }
}

private struct TagCapsule: View {
    let name: String, mark: TagMark
    @State private var hover = false

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: 14, style: .circular)
        HStack(spacing: 6) {
            Text(name.isEmpty ? " " : name).fixedSize(horizontal: false, vertical: true).multilineTextAlignment(.leading)
            if case .some(let n) = mark { Text(n.formatted()).monospacedDigit().foregroundStyle(Theme.tertiary) }
        }
        .font(Theme.text(12.5, .medium)).foregroundStyle(mark == .off && !hover ? Theme.secondary : Theme.ink)
        .padding(.horizontal, 11).padding(.vertical, 5).frame(minHeight: 28)
        .background(shape.fill(hover ? StudioInk.hover : .clear))
        .overlay {
            switch mark {
            case .off: shape.strokeBorder(StudioInk.edge)
            case .some: shape.strokeBorder(Theme.secondary, style: StrokeStyle(lineWidth: 1, dash: [3, 3]))
            case .on: shape.strokeBorder(Theme.ink, lineWidth: 1.5)
            }
        }
        .contentShape([.interaction, .focusEffect], shape).onHover { hover = $0 }
    }
}

private struct TagNameField: View {
    let start, prompt: String
    var width: CGFloat = 130
    let save: (String) -> Bool
    let end: () -> Void
    @State private var again = ""
    @State private var tries = 0

    var body: some View {
        NameInput(text: tries == 0 ? start : again, prompt: prompt) { text in
            let typed = NSApp.currentEvent?.type == .keyDown
            guard let text, !text.trimmingCharacters(in: .whitespaces).isEmpty, !save(text), typed else { return end() }
            again = text
            tries += 1
        }
        .id(tries).padding(.horizontal, 11).frame(width: width, height: 28)
        .overlay(Capsule(style: .circular).strokeBorder(StudioInk.second).allowsHitTesting(false))
    }
}

struct NameInput: NSViewRepresentable {
    let text, prompt: String
    var size: CGFloat = 12.5
    let finish: (String?) -> Void

    func makeNSView(context: Context) -> BrowserEditor.Field {
        let font = NSFont.systemFont(ofSize: size, weight: .medium), field = BrowserEditor.field(.title, text, font, count: 1, finish: finish)
        field.placeholderAttributedString = NSAttributedString(string: prompt, attributes: [.font: font, .foregroundColor: NSColor(Theme.tertiary)])
        field.setAccessibilityLabel(prompt)
        return field
    }
    func updateNSView(_ field: BrowserEditor.Field, context: Context) {}
}

struct MyTagsSection: View {
    let lib: Library
    @ObservedObject var all: MyTags
    let ids: [String]
    @State private var over: UInt32?
    @State private var drag: Drag?
    @State private var frames = Frames()

    private struct Drag: Equatable { let tag: UInt32, group: UInt32, place: Int }
    private final class Frames { var tags = [UInt32: CGRect](), groups = [UInt32: CGRect]() }
    private static let space = "mytags"

    private func mark(_ tag: MyTag, _ marks: [UInt32: Int]) -> TagMark { TagMark(marks[tag.id] ?? 0, of: ids.count) }

    var body: some View {
        if !all.groups.isEmpty {
            let marks = all.marks(ids)
            VStack(alignment: .leading, spacing: 5) {
                HStack {
                    Text("My Tags").font(Theme.text(12, .medium)).foregroundStyle(Theme.secondary).accessibilityAddTraits(.isHeader)
                    Spacer(minLength: 0)
                    Button { all.open.toggle() } label: {
                        Text(all.open ? "Done" : "Edit").font(Theme.text(12, .medium)).underline(color: Theme.tertiary).foregroundStyle(Theme.secondary).frame(height: 24).contentShape(Rectangle())
                    }.accessibilityLabel(all.open ? "Done with My Tags" : "Edit My Tags")
                }
                if all.open {
                    ForEach(all.own) { group in category(group, marks) }
                    if let said = all.groups.last, said.said { heard(said.tags.filter { marks[$0.id] ?? 0 > 0 }, said, marks) }
                } else {
                    let ticked = all.tags.filter { marks[$0.id] ?? 0 > 0 }
                    if !ticked.isEmpty { TagFlow { ForEach(ticked) { capsule($0, marks) } } }
                }
            }
            .coordinateSpace(name: Self.space)
            .overlay(alignment: .topLeading) { if let drag { line(drag) } }
        }
    }

    private func name(_ next: MyTags.Naming) {
        all.open = true
        all.naming = next
    }

    @ViewBuilder private func category(_ group: MyTagGroup, _ marks: [UInt32: Int]) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack(spacing: 0) {
                if all.naming == .group(group.id) {
                    TagNameField(start: group.name, prompt: "Category", width: 190) { text in
                        lib.renameTag(group.id, text)
                        return all.groups.contains { $0.id == group.id && $0.name == text.trimmingCharacters(in: .whitespaces) }
                    } end: { all.naming = nil }
                } else {
                    Text(group.name).font(Theme.text(12)).foregroundStyle(Theme.tertiary).fixedSize(horizontal: false, vertical: true)
                        .frame(maxWidth: .infinity, minHeight: 28, alignment: .leading).contentShape(Rectangle())
                        .onTapGesture(count: 2) { name(.group(group.id)) }
                        .contextMenu { Button("Rename…") { name(.group(group.id)) } }
                        .accessibilityAction(named: "Rename") { name(.group(group.id)) }
                }
                Spacer(minLength: 0)
                Button { name(.new(group.id)) } label: {
                    Image(systemName: "plus").font(Theme.text(12, .medium)).foregroundStyle(Theme.secondary).frame(width: 28, height: 28, alignment: .trailing).contentShape(Rectangle())
                }.accessibilityLabel("New tag in \(group.name)").disabled(group.tags.count >= MyTags.limit).opacity(group.tags.count >= MyTags.limit ? 0.4 : 1)
            }
            if !group.tags.isEmpty || all.naming == .new(group.id) {
                TagFlow {
                    ForEach(group.tags) { tag in
                        if all.naming == .tag(tag.id) {
                            TagNameField(start: tag.name, prompt: "Name") { text in
                                let text = text.trimmingCharacters(in: .whitespaces)
                                lib.renameTag(tag.id, text)
                                return all.tag(tag.id)?.name == text
                            } end: { all.naming = nil }
                        } else { capsule(tag, marks) }
                    }
                    if all.naming == .new(group.id) {
                        TagNameField(start: "", prompt: "Name") { lib.makeTag(group.id, $0) != nil } end: { all.naming = nil }
                    }
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .onGeometryChange(for: CGRect.self) { $0.frame(in: .named(Self.space)) } action: { [frames] in frames.groups[group.id] = $0 }
    }

    @ViewBuilder private func heard(_ tags: [MyTag], _ group: MyTagGroup, _ marks: [UInt32: Int]) -> some View {
        if !tags.isEmpty {
            VStack(alignment: .leading, spacing: 4) {
                HStack(spacing: 0) {
                    Text(group.name).font(Theme.text(12)).foregroundStyle(Theme.tertiary).frame(maxWidth: .infinity, minHeight: 28, alignment: .leading)
                    Menu {
                        if tags.count == 1 { homes(tags[0]) } else { ForEach(tags) { tag in Menu(tag.name) { homes(tag) } } }
                    } label: {
                        Image(systemName: "plus").font(Theme.text(12, .medium)).foregroundStyle(Theme.secondary).frame(width: 28, height: 28, alignment: .trailing).contentShape(Rectangle())
                    }.menuStyle(.button).buttonStyle(.plain).menuIndicator(.hidden).fixedSize().help("Add to My Tags").accessibilityLabel("Add to My Tags")
                }
                TagFlow { ForEach(tags) { capsule($0, marks) } }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .onGeometryChange(for: CGRect.self) { $0.frame(in: .named(Self.space)) } action: { [frames] in frames.groups[group.id] = $0 }
        }
    }

    private func homes(_ tag: MyTag) -> some View {
        ForEach(all.own) { group in
            Button(group.name) { lib.makeTag(group.id, tag.name) }.disabled(group.tags.count >= MyTags.limit)
        }
    }

    private func drop(_ tag: MyTag, _ end: Drag) {
        if all.isLoose(tag.id) { lib.makeTag(end.group, tag.name) } else { lib.moveTag(tag.id, to: end.group, at: end.place) }
    }

    private func capsule(_ tag: MyTag, _ marks: [UInt32: Int]) -> some View {
        let mark = mark(tag, marks)
        return Button { lib.setTag(tag.id, mark != .on, ids) } label: { TagCapsule(name: tag.name, mark: mark) }
            .opacity(drag?.tag == tag.id ? 0.4 : 1)
            .contextMenu { actions(tag) }
            .highPriorityGesture(DragGesture(minimumDistance: 6, coordinateSpace: .named(Self.space)).onChanged { drag = spot(tag.id, $0.location) }.onEnded {
                if let end = spot(tag.id, $0.location) { drop(tag, end) }
                drag = nil
            }, including: all.open ? .all : .subviews)
            .onGeometryChange(for: CGRect.self) { $0.frame(in: .named(Self.space)) } action: { [frames] in frames.tags[tag.id] = $0 }
            .accessibilityLabel(tag.name).accessibilityValue(mark.spoken).accessibilityAddTraits(mark == .on ? .isSelected : [])
            .accessibilityAction(named: "Delete") { lib.askDelete(tag) }
            .overlay(alignment: .topTrailing) {
                let fixed = false
                if all.open, over == tag.id, drag == nil, !fixed {
                    Button { lib.askDelete(tag) } label: { TagCross() }.offset(x: 10, y: -10).accessibilityHidden(true)
                }
            }
            .onHover { inside in if inside { over = tag.id } else if over == tag.id { over = nil } }
            .zIndex(over == tag.id ? 1 : 0)
    }

    @ViewBuilder private func actions(_ tag: MyTag) -> some View {
        if all.isLoose(tag.id) {
            Menu("Add to My Tags") { homes(tag) }
            Divider()
            Button("Delete…") { lib.askDelete(tag) }
        } else if let group = all.group(of: tag.id), let place = group.tags.firstIndex(where: { $0.id == tag.id }) {
            Button("Rename…") { name(.tag(tag.id)) }
            Button("Move left") { lib.moveTag(tag.id, to: group.id, at: place - 1) }.disabled(place == 0)
            Button("Move right") { lib.moveTag(tag.id, to: group.id, at: place + 1) }.disabled(place == group.tags.count - 1)
            Menu("Move to") {
                ForEach(all.own.filter { $0.id != group.id }) { other in
                    Button(other.name) { lib.moveTag(tag.id, to: other.id, at: other.tags.count) }.disabled(other.tags.count >= MyTags.limit)
                }
            }
            Divider()
            Button(tag.unasked ? "Delete" : "Delete…") { lib.askDelete(tag) }
        }
    }

    private func spot(_ tag: UInt32, _ point: CGPoint) -> Drag? {
        if all.isLoose(tag), let said = all.groups.last, frames.groups[said.id]?.minY ?? .infinity <= point.y { return nil }
        guard let group = all.own.last(where: { frames.groups[$0.id]?.minY ?? .infinity <= point.y }) ?? all.own.first else { return nil }
        let place = group.tags.filter { other in
            guard other.id != tag, let area = frames.tags[other.id] else { return false }
            return area.maxY < point.y || area.minY <= point.y && area.midX < point.x
        }.count
        return Drag(tag: tag, group: group.id, place: place)
    }

    @ViewBuilder private func line(_ drag: Drag) -> some View {
        if let group = all.groups.first(where: { $0.id == drag.group }), let area = frames.groups[group.id] {
            let others = group.tags.filter { $0.id != drag.tag }.compactMap { frames.tags[$0.id] }
            let next = others.indices.contains(drag.place) ? others[drag.place] : nil, last = drag.place > 0 ? others[drag.place - 1] : nil
            let at = next.map { CGPoint(x: max(0, $0.minX - 4), y: $0.minY) } ?? last.map { CGPoint(x: $0.maxX + 2, y: $0.minY) } ?? CGPoint(x: 0, y: area.maxY - 28)
            Rectangle().fill(Theme.ink).frame(width: 2, height: 28).offset(x: at.x, y: at.y).allowsHitTesting(false).accessibilityHidden(true)
        }
    }
}

private struct TagCross: View {
    @State private var hover = false

    var body: some View {
        Image(systemName: "xmark").font(.system(size: 7.5, weight: .bold)).foregroundStyle(.black)
            .frame(width: 16, height: 16).background(Circle().fill(hover ? .white : Theme.secondary)).padding(1.5).background(Circle().fill(.black))
            .padding(3).contentShape(Circle()).onHover { hover = $0 }
    }
}

struct TagDeletion: ViewModifier {
    let lib: Library
    @ObservedObject var all: MyTags

    func body(content: Content) -> some View {
        content.alert(all.asking.map { "Delete “\($0.name)”?" } ?? "", isPresented: Binding(get: { all.asking != nil }, set: { if !$0 { all.asking = nil } }), presenting: all.asking) { tag in
            Button("Cancel", role: .cancel) {}
            Button("Delete", role: .destructive) { lib.deleteTag(tag.id) }
        } message: { tag in
            Text("It is removed from \(trackCount(tag.count)) and \(tag.count == 1 ? "its comment" : "their comments"). ⌘Z undoes it.")
        }
    }
}

struct TagFilterMenu: View {
    @ObservedObject var lib: Library

    var body: some View {
        let all = lib.mytags, groups = all.groups.filter { !$0.tags.isEmpty }, filter = lib.tagFilter
        if !groups.isEmpty {
            Divider()
            Menu(MyTags.name) {
                if !filter.isEmpty {
                    Button("Clear") { lib.tagFilter = TagFilter() }
                    Divider()
                }
                pick("Any of these", !filter.all) { lib.tagFilter.all = false }
                pick("All of these", filter.all) { lib.tagFilter.all = true }
                ForEach(groups) { group in
                    if all.tags.count > 40 { Menu(group.name) { rows(group) } } else { Section(group.name) { rows(group) } }
                }
            }
        }
    }

    private func rows(_ group: MyTagGroup) -> some View {
        ForEach(group.tags) { tag in
            pick(tag.name, lib.tagFilter.ids.contains(tag.id)) {
                if let at = lib.tagFilter.ids.firstIndex(of: tag.id) { lib.tagFilter.ids.remove(at: at) } else { lib.tagFilter.ids.append(tag.id) }
            }
        }
    }
    private func pick(_ title: String, _ on: Bool, _ work: @escaping () -> Void) -> some View {
        Button(action: work) { if on { Label(title, systemImage: "checkmark") } else { Text(title) } }
    }
}

struct MyTagComments: View, SettingsPane {
    @ObservedObject var lib: Library
    @AppStorage(MyTags.comments) private var written = MyTags.commented
    @State private var asking: (on: Bool, count: Int)?

    var body: some View {
        if !lib.mytags.groups.isEmpty {
            VStack(alignment: .leading, spacing: 6) {
                check("My Tags in comments", Binding(get: { written }, set: { on in
                    let count = lib.tagCommentCount(on)
                    if count == 0 { lib.setTagComments(on) } else { asking = (on, count) }
                }))
            }
            .alert(asking.map { ($0.on ? "Add My Tags to the comments of " : "Remove My Tags from the comments of ") + trackCount($0.count) + "?" } ?? "",
                   isPresented: Binding(get: { asking != nil }, set: { if !$0 { asking = nil } })) {
                let on = asking?.on ?? false
                Button("Cancel", role: .cancel) {}
                Button(on ? "Add" : "Remove") { lib.setTagComments(on) }
            } message: { Text(asking?.on == true ? "Appended as “/* VOX / RAP */”\nExisting comment tags become My Tags\nUndo with ⌘Z" : "Other comment text unchanged\nUndo with ⌘Z") }
        }
    }
}
