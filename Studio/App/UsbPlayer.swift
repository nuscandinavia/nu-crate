import SwiftUI
import StudioKit

private struct Reveal: NSViewRepresentable {
    let turn: Int

    final class Spot: NSView {
        var turn = 0
        override func hitTest(_ point: NSPoint) -> NSView? { nil }
    }
    func makeNSView(context: Context) -> Spot { Spot() }
    func updateNSView(_ spot: Spot, context: Context) {
        guard spot.turn != turn else { return }
        spot.turn = turn
        DispatchQueue.main.async { spot.scrollToVisible(spot.bounds.insetBy(dx: 0, dy: -spot.bounds.height)) }
    }
}

struct OrderList: View {
    let label: String
    let all, initial: [String]
    @Binding var active: [String]
    @State private var lift: (item: String, start: Int, shift: CGFloat)?
    @State private var hover: String?
    @State private var reach: (item: String, turn: Int)?
    @FocusState private var focus: String?
    private static let row: CGFloat = 30
    private var rest: [String] { all.filter { !active.contains($0) } }

    var body: some View {
        HStack(alignment: .top, spacing: 24) {
            shown.frame(maxWidth: .infinity)
            VStack(spacing: 0) { others }.frame(maxWidth: .infinity)
        }
        .coordinateSpace(name: "order")
        .accessibilityElement(children: .contain).accessibilityLabel(label)
    }
    private var shown: some View {
        VStack(spacing: 0) { ForEach(active, id: \.self) { line($0, on: true) } }
    }
    @ViewBuilder private var others: some View {
        if !rest.isEmpty || active != initial {
            HStack {
                Text("Not shown").font(Theme.text(12.5)).foregroundStyle(Theme.tertiary)
                Spacer(minLength: 0)
                if active != initial {
                    Button { withAnimation(.easeOut(duration: 0.12)) { active = initial } } label: {
                        Text("Reset").font(Theme.text(12.5, .medium)).foregroundStyle(Theme.secondary).frame(height: 30).contentShape(Rectangle())
                    }.accessibilityLabel("Reset order")
                }
            }.padding(.leading, 7).padding(.trailing, 7).frame(height: Self.row)
            HStack(alignment: .top, spacing: 8) {
                hidden(rest.prefix((rest.count + 1) / 2))
                hidden(rest.dropFirst((rest.count + 1) / 2))
            }
        }
    }

    private func hidden(_ items: ArraySlice<String>) -> some View {
        VStack(spacing: 0) { ForEach(items, id: \.self) { line($0, on: false) } }.frame(maxWidth: .infinity)
    }
    private func line(_ item: String, on: Bool) -> some View {
        let lifted = lift?.item == item
        let index = active.firstIndex(of: item) ?? 0
        let last = on && active.count == 1
        return HStack(spacing: 9) {
            Button { toggle(item) } label: {
                Image(systemName: on ? "checkmark.square.fill" : "square").font(.system(size: 14))
                    .foregroundStyle(on ? Theme.ink : Theme.tertiary)
                    .frame(width: 28, height: Self.row).contentShape(Rectangle())
            }.disabled(last)
            Text(DeviceMenus.title(item)).font(Theme.text(13.5)).foregroundStyle(on ? Theme.ink : Theme.tertiary).lineLimit(1).minimumScaleFactor(0.8)
            Spacer(minLength: 0)
            if on {
                Image(systemName: "line.3.horizontal").font(.system(size: 11, weight: .medium))
                    .foregroundStyle(lifted || hover == item ? Theme.secondary : Color(white: 0.34)).frame(width: 30, height: Self.row).help("Drag, or press ⌥↑ and ⌥↓")
            }
        }
        .frame(height: Self.row)
        .background(RoundedRectangle(cornerRadius: 6).fill(lifted ? Color(white: 0.11) : hover == item ? Theme.hover : .clear))
        .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(focus == item ? Theme.secondary : .clear))
        .background { if reach?.item == item { Reveal(turn: reach!.turn) } }
        .contentShape(Rectangle())
        .offset(y: lifted ? lift!.shift - CGFloat(index - lift!.start) * Self.row : 0)
        .zIndex(lifted ? 1 : 0)
        .transaction { if lifted { $0.animation = nil } }
        .onHover { if $0 { hover = item } else if hover == item { hover = nil } }
        .gesture(on ? drag(item) : nil)
        .focusable().focused($focus, equals: item).focusEffectDisabled()
        .onKeyPress(keys: [.upArrow, .downArrow, .space], phases: [.down, .repeat]) { press in key(press, item, on) }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(DeviceMenus.title(item))
        .accessibilityValue(on ? "On, \(index + 1) of \(active.count)" : "Off")
        .accessibilityAddTraits(.isButton)
        .accessibilityAction { toggle(item) }
        .accessibilityAction(named: "Move up") { if on { move(item, -1) } }
        .accessibilityAction(named: "Move down") { if on { move(item, 1) } }
    }
    private func toggle(_ item: String) {
        reach = nil
        if let i = active.firstIndex(of: item) {
            guard active.count > 1 else { return }
            active.remove(at: i)
        } else { active.append(item) }
    }
    private func move(_ item: String, _ step: Int) {
        guard let i = active.firstIndex(of: item), active.indices.contains(i + step) else { return }
        withAnimation(.easeOut(duration: 0.12)) { active.swapAt(i, i + step) }
    }
    private func key(_ press: KeyPress, _ item: String, _ on: Bool) -> KeyPress.Result {
        if press.key == .space { if press.phase == .down { toggle(item) }; return .handled }
        let step = press.key == .upArrow ? -1 : 1
        if press.modifiers.contains(.option) { if on { move(item, step); reveal(item) }; return .handled }
        let order = active + rest
        guard let i = order.firstIndex(of: item), order.indices.contains(i + step) else { return .handled }
        focus = order[i + step]
        reveal(order[i + step])
        return .handled
    }
    private func reveal(_ item: String) { reach = (item, (reach?.turn ?? 0) + 1) }
    private func drag(_ item: String) -> some Gesture {
        DragGesture(minimumDistance: 3, coordinateSpace: .named("order")).onChanged { value in
            guard let from = active.firstIndex(of: item) else { return }
            let start = lift?.item == item ? lift!.start : from
            let low = -CGFloat(start) * Self.row, high = CGFloat(active.count - 1 - start) * Self.row
            let shift = min(high, max(low, value.translation.height))
            let to = start + Int((shift / Self.row).rounded())
            lift = (item, start, shift)
            guard to != from else { return }
            withAnimation(.easeOut(duration: 0.12)) {
                let moved = active.remove(at: from)
                active.insert(moved, at: to)
            }
        }.onEnded { _ in
            withAnimation(.easeOut(duration: 0.12)) { lift = nil }
        }
    }
}

struct StickPlace: Equatable {
    enum Page: String, CaseIterable { case browse = "Browse", sort = "Sort", display = "Screen", player = "My Settings" }
    var page = Page.browse
    var group = ""
}

struct StickOrigin: View {
    @ObservedObject var stick: StickSettings
    @State private var before: StickSettings.Own?

    var body: some View {
        HStack(spacing: 12) {
            Text(stick.origin).foregroundStyle(Theme.tertiary).lineLimit(1)
            Spacer(minLength: 0)
            if stick.changed && stick.found {
                button("Use Rekordbox's settings") { before = stick.own; stick.own = .init(stick.own.player.convert) }
            } else if let before {
                button("Undo") { stick.own = before; self.before = nil }
            }
        }.font(Theme.text(13)).frame(height: 20)
        .onChange(of: stick.changed) { if stick.changed { before = nil } }
    }
    private func button(_ text: String, _ action: @escaping () -> Void) -> some View {
        Button { withAnimation(SceneMotion.change, action) } label: { Text(text).underline(color: Theme.tertiary).foregroundStyle(Theme.secondary).lineLimit(1) }
    }
}

struct PlayerSettings: View {
    @ObservedObject var stick: StickSettings
    @Binding var place: StickPlace

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            StudioSegments(label: "Player settings", values: StickPlace.Page.allCases, value: Binding(get: { place.page }, set: { page in
                withAnimation(SceneMotion.change) { place = StickPlace(page: page) }
            })) { $0.rawValue }.padding(.vertical, 14)
            page
        }.font(Theme.text(13.5)).frame(alignment: .top)
        .onChange(of: place) { SceneFocus.shared.rest() }.onDisappear { SceneFocus.shared.rest() }
    }

    @ViewBuilder private var page: some View {
        switch place.page {
        case .browse:
            OrderList(label: "Browse categories", all: DeviceMenus.categories, initial: stick.usual.cats, active: $stick.menus.cats)
            column.padding(.top, 12)
        case .sort:
            OrderList(label: "Sort options", all: DeviceMenus.orders, initial: stick.usual.sorts, active: $stick.menus.sorts)
        case .display: StickScreen(stick: stick, group: $place.group)
        case .player: StickPlayer(stick: stick, group: $place.group)
        }
    }
    private var column: some View {
        HStack {
            Text("Second column").accessibilityHidden(true)
            Spacer(minLength: 0)
            StudioChoice(label: "Second column", values: DeviceMenus.columns, value: $stick.menus.column, title: DeviceMenus.title)
        }.lights("Second column", stick.own.order.column)
    }
    static let converts = "AIFF conversion for older players"
}

private struct StickSource: View {
    let label: String
    @Binding var on: Bool

    var body: some View {
        StudioSegments(label: label, values: [false, true], value: $on) { $0 ? "Set here" : "Leave as on player" }.padding(.bottom, 10)
    }
}

private struct StickFold<Content: View>: View {
    let id, name: String
    @Binding var open: String
    @ViewBuilder let content: Content
    @State private var hover = false

    var body: some View {
        let on = open == id
        VStack(alignment: .leading, spacing: 0) {
            Rule()
            Button { withAnimation(SceneMotion.change) { open = on ? "" : id } } label: {
                HStack {
                    Text(name).foregroundStyle(on || hover ? Theme.ink : Theme.secondary)
                    Spacer(minLength: 0)
                    Image(systemName: "chevron.down").font(.system(size: 11, weight: .medium)).foregroundStyle(Theme.tertiary).rotationEffect(.degrees(on ? 180 : 0))
                }.frame(height: 38).contentShape(Rectangle())
            }.onHover { hover = $0 }.accessibilityValue(on ? "Open" : "Closed").accessibilityAddTraits(.isHeader)
            if on { content.padding(.bottom, 12).transition(.opacity) }
        }
    }
}

private struct StickRow: View {
    @ObservedObject var stick: StickSettings
    let field: StickSettings.Field

    var body: some View {
        let now = stick.value(field.id)
        HStack(spacing: 10) {
            Text(field.name).fixedSize(horizontal: false, vertical: true).accessibilityHidden(true)
            Spacer(minLength: 0)
            if field.toggles, let now {
                Toggle(field.name, isOn: Binding(get: { now == "on" }, set: { stick.set(field.id, $0 ? "on" : "off") })).toggleStyle(.switch).labelsHidden()
            } else {
                StudioChoice(label: field.name, values: (now == nil ? [""] : []) + field.choices.map(\.id),
                             value: Binding(get: { now ?? "" }, set: { if !$0.isEmpty { stick.set(field.id, $0) } })) { id in
                    field.choices.first { $0.id == id }?.name ?? stick.title(field.id)
                }
            }
        }.frame(minHeight: 30).lights(field.name, stick.player.own[field.id])
    }
}

private struct StickScreen: View {
    @ObservedObject var stick: StickSettings
    @Binding var group: String

    private func bound(_ field: String) -> Binding<String> {
        Binding(get: { stick.value(field) ?? "" }, set: { value in withAnimation(SceneMotion.change) { stick.set(field, value) } })
    }
    var body: some View {
        let fields = StickSettings.fields.filter { $0.group == "screen" }
        VStack(alignment: .leading, spacing: 0) {
            StickSource(label: "Screen settings", on: Binding(get: { stick.screen }, set: { on in withAnimation(SceneMotion.change) { stick.screen = on } }))
            if stick.screen {
                ForEach(fields) { field in
                    let value = bound(field.id)
                    HStack(spacing: 10) {
                        Text(field.name).accessibilityHidden(true)
                        Spacer(minLength: 0)
                        if field.id == "waveform" {
                            SceneCards(label: field.name, values: field.choices.map(\.id), value: value, height: 56, title: { id in field.choices.first { $0.id == id }!.name }) { kind in
                                Canvas { g, size in PlayerWave.example.overview(&g, size, kind, half: true) }.padding(.horizontal, 10).padding(.vertical, 4)
                            }.frame(width: 420)
                        } else {
                            StudioSegments(label: field.name, values: field.choices.map(\.id), value: value) { id in field.choices.first { $0.id == id }!.name }
                        }
                    }.frame(minHeight: 30).padding(.vertical, 4).lights(field.name, stick.player.own[field.id])
                }
            }
            tint.padding(.vertical, 6)
            StickFold(id: "colors", name: "Color names", open: $group) { names }.padding(.top, 6)
        }
    }
    private var tint: some View {
        HStack(spacing: 10) {
            Text("Background").fixedSize().accessibilityHidden(true)
            Spacer(minLength: 0)
            HStack(spacing: 0) {
                ForEach(StickSettings.colors.indices, id: \.self) { n in
                    let on = stick.player.background == n
                    Button { withAnimation(SceneMotion.change) { stick.player.background = n } } label: {
                        Circle().fill(n == 0 ? .black : TrackPalette.colors[n]).overlay { if n == 0 { Circle().strokeBorder(Theme.tertiary) } }.frame(width: 13, height: 13)
                            .padding(4).overlay(Circle().strokeBorder(on ? Theme.ink : .clear, lineWidth: 1.5)).frame(width: 22, height: 30).contentShape(Rectangle())
                    }.help(StickSettings.colors[n]).accessibilityLabel("Background " + StickSettings.colors[n]).accessibilityAddTraits(on ? .isSelected : [])
                }
            }.accessibilityElement(children: .contain).accessibilityLabel("Background")
        }.frame(minHeight: 30).lights("Background", stick.player.background)
    }
    private var names: some View {
        HStack(alignment: .top, spacing: 24) {
            ForEach(0..<2, id: \.self) { side in
                VStack(spacing: 8) {
                    ForEach(side * 4..<(side + 1) * 4, id: \.self) { n in
                        HStack(spacing: 10) {
                            Circle().fill(TrackPalette.colors[n + 1]).frame(width: 12, height: 12).accessibilityHidden(true)
                            StudioField(title: StickSettings.colors[n + 1], text: Binding(get: { stick.names[n] }, set: { stick.names[n] = String($0.prefix(64)) }))
                        }
                    }
                }
            }
        }
    }
}

private struct StickPlayer: View {
    @ObservedObject var stick: StickSettings
    @Binding var group: String
    static let groups = [("playing", "Playing"), ("display", "Display"), ("lights", "Lights"), ("mixing", "Mixer"), ("mixerLights", "Mixer brightness")]

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            StickSource(label: "My Settings", on: Binding(get: { stick.sends }, set: { on in withAnimation(SceneMotion.change) { stick.sends = on } }))
            if stick.sends {
                ForEach(Self.groups, id: \.0) { id, name in
                    StickFold(id: id, name: name, open: $group) { rows(StickSettings.fields.filter { $0.group == id }) }
                }
            }
            Rule()
            copy.padding(.top, 12)
        }
    }
    private func rows(_ all: [StickSettings.Field]) -> some View {
        let half = (all.count + 1) / 2
        return HStack(alignment: .top, spacing: 28) {
            ForEach(Array(stride(from: 0, to: all.count, by: half)), id: \.self) { from in
                VStack(spacing: 4) {
                    ForEach(all[from..<min(all.count, from + half)]) { StickRow(stick: stick, field: $0) }
                }.frame(maxWidth: .infinity)
            }
        }
    }
    @ViewBuilder private var copy: some View {
        if let saved = stick.player.saved {
            HStack(spacing: 8) {
                VStack(alignment: .leading, spacing: 3) {
                    Text("From \(saved.name)").lineLimit(1)
                    Text("Copied \(saved.date.formatted(date: .abbreviated, time: .omitted))").font(Theme.text(12.5)).foregroundStyle(Theme.tertiary)
                }
                Spacer(minLength: 0)
                Button { withAnimation(SceneMotion.change) { stick.player.saved = nil } } label: { Text("Remove").outline() }
            }
        } else {
            HStack(spacing: 12) {
                Text(stick.problem.isEmpty ? "Saved on a player" : stick.problem).foregroundStyle(stick.problem.isEmpty ? Theme.ink : Theme.secondary).fixedSize(horizontal: false, vertical: true)
                Spacer(minLength: 0)
                Button { stick.copy() } label: { Text("Copy from a USB…").outline() }
            }
        }
    }
}
