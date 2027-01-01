import AppKit
import SwiftUI
import StudioKit

struct KeyboardUse: Equatable {
    let command: Int, id, keys, code, act: String
    private let brief, full: String
    let badge: String?, deck: Int?
    @MainActor init(_ at: Int, _ one: KeyboardPlans.Command, _ keys: String) {
        (command, id, self.keys, code, act, brief, full) = (at, one.id, keys, one.code, one.act, one.short, one.long)
        (badge, deck) = (one.badge, one.apart ? nil : one.deck)
    }
    private var jump: (short: String, long: String, label: String)? { deck == nil ? nil : BeatJump.words(code) }
    var short: String { jump?.short ?? brief }
    var long: String { jump?.long ?? full }
    var twin: String? { deck.map { "3\(($0 - 1) ^ 1)" + code } }
}

@MainActor enum KeyboardPlan {
    static let layers = KeyStroke.all
    static let corner: UInt16 = 50
    static var iso = true
    static var rows: [[[UInt16]]] {
        [[(iso ? [] : [corner]) + [18, 19, 20, 21, 23], [22, 26, 28, 25, 29, 51]], [[12, 13, 14, 15, 17], [16, 32, 34, 31, 35]], [[0, 1, 2, 3, 5], [4, 38, 40, 37, 41]],
         [(iso ? [corner] : []) + [6, 7, 8, 9, 11], [45, 46, 43, 47, 44]]]
    }
    static let edge: [Int: UInt16] = [1: 33, 2: 39]
    static var home: Set<String> { Set([3, 38].map(KeyboardPlans.shared.name)) }
    static let marks = ["spacebar": "Space", "cursor left": "←", "cursor right": "→", "cursor up": "↑", "cursor down": "↓", "backspace": "⌫", "return": "↩", "enter": "⌤", "delete": "⌦",
                        "home": "↖", "end": "↘", "page up": "⇞", "page down": "⇟"]
    static var uses: [String: KeyboardUse] { KeyboardPlans.shared.uses }
    static var named: [String: KeyboardUse] { KeyboardPlans.shared.named }

    static func slot(_ key: String, _ flags: NSEvent.ModifierFlags) -> String { "\(flags.intersection(layers).rawValue) \(key)" }
    static func row(_ row: Int, _ side: Int) -> [String] {
        let plans = KeyboardPlans.shared, more = side == 1 ? edge[row].map(plans.name) : nil
        return rows[row][side].map(plans.name).filter { $0 != "backspace" || plans.used.contains($0) } + [more].compactMap { $0 }.filter(plans.used.contains)
    }
    static var slim: Set<String> { Set((Array(edge.values) + [corner]).map(KeyboardPlans.shared.name) + ["backspace"]) }
    static func decks(_ uses: [String: KeyboardUse], _ layer: NSEvent.ModifierFlags) -> [Int] {
        (0...1).map { side in
            let keys = rows.indices.flatMap { row($0, side) } + (side == 0 ? ["spacebar"] : ["cursor left", "cursor right"])
            return Set(keys.compactMap { uses[slot($0, layer)]?.deck }) == [side + 3] ? side + 3 : side + 1
        }
    }
    static func known(_ key: String) -> Bool {
        ["spacebar", "cursor left", "cursor right"].contains(key) || rows.indices.contains { at in (0...1).contains { row(at, $0).contains(key) } }
    }
}

struct DeckPlate: View {
    var body: some View { RoundedRectangle(cornerRadius: 12, style: .continuous).strokeBorder(.white.opacity(0.3)) }
}

struct DeckTile: View {
    let deck: Int
    var size: CGFloat = 18
    var inverted = false
    var body: some View {
        let shape = RoundedRectangle(cornerRadius: size * 0.22, style: .continuous), full = deck % 2 == 1, ink = inverted ? Color.black : Theme.ink
        Text("\(deck)").font(.system(size: size * 0.61, weight: .bold)).foregroundStyle(full ? inverted ? Theme.ink : .black : ink)
            .frame(width: size, height: size)
            .background(shape.fill(full ? ink : .clear))
            .overlay(shape.strokeBorder(ink, lineWidth: size > 20 ? 2 : 1.5))
            .accessibilityHidden(true)
    }
}

struct KeyboardMap: View {
    @State private var held = NSEvent.ModifierFlags()
    @State private var chosen = NSEvent.ModifierFlags()
    @State private var hover: String?
    @State private var pressed: String?
    @State private var pinned: String?
    static let tall: CGFloat = 52, gap: CGFloat = 4, middle: CGFloat = 14

    @ObservedObject private var plans = KeyboardPlans.shared
    @ObservedObject private var editor = ShortcutEditor.shared
    @ObservedObject private var point = KeyboardPoint.shared
    private var group = Set<String>()
    private var shared: Binding<KeyboardUse?>?

    init(layer: NSEvent.ModifierFlags = [], pinned: String? = nil, group: Set<String> = [], lit: Binding<KeyboardUse?>? = nil) {
        self.group = group
        shared = lit
        _chosen = State(initialValue: layer)
        _pinned = State(initialValue: pinned)
    }

    private var pointed: NSEvent.ModifierFlags? {
        (editor.pick?.key ?? (editor.pick?.command ?? point.command).flatMap { plans.live($0).first }).map { KeyStroke($0).flags.intersection(KeyboardPlan.layers) }
    }
    private var layer: NSEvent.ModifierFlags { held.isEmpty ? pointed ?? chosen : held }
    private struct Look {
        let layer: NSEvent.ModifierFlags, uses: [String: KeyboardUse], lit: KeyboardUse?, command: Int?, wide: Set<String>, decks: [Int]
        @MainActor func use(_ key: String) -> KeyboardUse? { uses[KeyboardPlan.slot(key, layer)] }
    }
    private var look: Look {
        let layer = layer, uses = KeyboardPlan.uses
        return Look(layer: layer, uses: uses, lit: (pressed ?? hover ?? pinned).flatMap { uses[KeyboardPlan.slot($0, layer)] },
                    command: editor.pick?.command ?? point.command, wide: KeyboardPlan.slim, decks: KeyboardPlan.decks(uses, layer))
    }

    var body: some View {
        let look = look, lit = look.lit
        VStack(spacing: 12) {
            HStack(alignment: .top, spacing: Self.middle) { half(0, look); half(1, look) }
            line(lit).frame(height: 38)
        }
        .onChange(of: lit) { shared?.wrappedValue = lit }
        .background(KeyboardWatch(held: $held, listening: editor.listening, press: press))
        .onChange(of: layer.rawValue) { if !editor.busy { pinned = nil } }
        .onChange(of: editor.pick) { pinned = editor.pick?.map == true ? editor.pick?.key.map { KeyStroke($0).key } : nil }
        .preference(key: CrateHandlesEscapeKey.self, value: editor.busy)
        .studioEscape {
            guard editor.busy else { return false }
            editor.cancel()
            return true
        }
        .onDisappear { editor.cancel(); point.rest() }
    }

    private func press(_ key: String?) {
        pressed = key
        if let key { pinned = key }
    }

    private func half(_ side: Int, _ look: Look) -> some View {
        VStack(spacing: Self.gap) {
            HStack(spacing: 9) {
                if side == 0 {
                    name(1, look)
                    if four { name(3, look).padding(.leading, 9) }
                    Spacer(minLength: 0)
                } else {
                    Spacer(minLength: 0)
                    if four { name(4, look).padding(.trailing, 9) }
                    name(2, look)
                }
            }.padding(.horizontal, 2).padding(.bottom, 6)
            ForEach(KeyboardPlan.rows.indices, id: \.self) { row in
                let keys = KeyboardPlan.row(row, side)
                HStack(spacing: Self.gap) { ForEach(keys, id: \.self) { cap($0, side, look, narrow: keys.count > 5 && !look.wide.contains($0)) } }
            }
            KeyboardThumbs(gap: Self.gap, parts: side == 0 ? [3, 3, 3, 3, 8] : [1, 1, 1, 1, 1]) {
                if side == 0 {
                    modifier(.shift, "⇧", "Shift", look); modifier(.control, "⌃", "Control", look); modifier(.option, "⌥", "Option", look); modifier(.command, "⌘", "Command", look); cap("spacebar", 0, look)
                } else {
                    cap("cursor left", 1, look); cap("cursor right", 1, look); modifier(.command, "⌘", "Command", look); modifier(.option, "⌥", "Option", look); modifier(.shift, "⇧", "Shift", look)
                }
            }
        }.padding(10).background(DeckPlate()).animation(.easeInOut(duration: 0.22), value: plans.revision)
            .accessibilityElement(children: .contain).accessibilityLabel(four ? "Decks \(side + 1) and \(side + 3)" : "Deck \(side + 1)")
    }
    private var four: Bool { KeyboardPlan.named.values.contains { $0.deck ?? 0 > 2 } }
    private func name(_ deck: Int, _ look: Look) -> some View {
        HStack(spacing: 9) {
            if deck % 2 == 1 { DeckTile(deck: deck, size: 24) }
            Text("Deck \(deck)").font(Theme.brand(16)).foregroundStyle(Theme.ink).accessibilityAddTraits(.isHeader)
            if deck % 2 == 0 { DeckTile(deck: deck, size: 24) }
        }.compositingGroup().opacity(look.decks.contains(deck) ? 1 : 0.55)
    }

    private func lights(_ use: KeyboardUse, _ look: Look) -> Bool {
        if let at = look.command { return use.command == at }
        return use.id == look.lit?.twin || look.lit == nil && use.deck != nil && group.contains(use.code)
    }
    private func cap(_ key: String, _ side: Int, _ look: Look, narrow: Bool = false) -> some View {
        let use = look.use(key), down = pressed == key, on = use != nil && use == look.lit
        return KeyboardCap(mark: plans.cap(key), use: use, side: side, deck: look.decks[side], down: down, lit: on || pinned == key && editor.busy, twin: !on && use.map { lights($0, look) } == true, narrow: narrow, home: KeyboardPlan.home.contains(key))
            .frame(width: look.wide.contains(key) ? 56 : nil, height: Self.tall)
            .onHover { hover = $0 ? key : hover == key ? nil : hover }
            .onTapGesture { tap(key, use) }
            .accessibilityElement(children: .ignore)
            .accessibilityHidden(use == nil && plans.template != .user)
            .accessibilityLabel(use?.long ?? plans.cap(key)).accessibilityValue(use.map { plans.symbols($0.keys) } ?? "").accessibilityAddTraits(.isButton)
            .accessibilityAction { tap(key, use) }
    }
    private func tap(_ key: String, _ use: KeyboardUse?) {
        let stroke = use?.keys ?? KeyStroke(layer, key).text
        editor.pick(use?.command, stroke, map: true)
        pinned = editor.busy || pinned != key && use != nil ? key : nil
    }

    private func modifier(_ flag: NSEvent.ModifierFlags, _ mark: String, _ name: String, _ look: Look) -> some View {
        let on = look.layer.contains(flag)
        return Button { chosen.formSymmetricDifference(flag) } label: {
            Text(mark).font(.system(size: 15, weight: .medium)).foregroundStyle(on ? Color.black : Theme.ink)
                .frame(maxWidth: .infinity).frame(height: Self.tall)
                .background(KeyboardCap.shape.fill(on ? Theme.ink : .clear))
                .overlay(KeyboardCap.shape.strokeBorder(on ? .clear : .white.opacity(0.46)))
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain).accessibilityLabel(name).accessibilityAddTraits(on ? .isSelected : [])
    }

    @ViewBuilder private func line(_ lit: KeyboardUse?) -> some View {
        if editor.pick?.map == true { ShortcutStrip() }
        else if !editor.said.isEmpty { words(editor.said, Theme.ink) }
        else if let lit { caption(lit) }
        else { words((plans.template == .user ? "Click a key to edit" : "Hover or press a key") + (four && plans.uses.contains { $0.value.deck ?? 0 > 2 && $0.key.hasPrefix(KeyboardPlan.slot("", .shift)) } ? " · ⇧ decks 3 and 4 · more on ⌃⇧ ⌥ ⌘" : " · more on ⇧ ⌃ ⌥ ⌘"), Theme.tertiary) }
    }
    private func words(_ text: String, _ color: Color) -> some View {
        Text(text).font(Theme.text(12.5, .medium)).foregroundStyle(color).lineLimit(1).frame(maxWidth: .infinity, alignment: .leading)
    }
    private func caption(_ lit: KeyboardUse) -> some View {
        HStack(spacing: 10) {
            Text(lit.long).foregroundStyle(Theme.ink)
            Spacer(minLength: 0)
            ForEach([lit, lit.twin.flatMap { KeyboardPlan.named[$0] }].compactMap { $0 }.sorted { $0.id < $1.id }, id: \.id) { use in
                HStack(spacing: 6) {
                    if let deck = use.deck { DeckTile(deck: deck) }
                    Text(plans.symbols(use.keys)).monospacedDigit()
                }.foregroundStyle(Theme.secondary)
            }
        }.font(Theme.text(12.5, .medium)).lineLimit(1)
    }
}

private struct KeyboardCap: View {
    static let shape = RoundedRectangle(cornerRadius: 7, style: .continuous)
    let mark: String
    let use: KeyboardUse?
    let side, deck: Int
    let down, lit, twin, narrow, home: Bool
    private var trailing: Bool { side == 1 }
    @Environment(\.textCase) private var form
    private static var widths = [String: CGFloat]()
    private static func widest(_ words: String, _ size: CGFloat) -> CGFloat {
        if let known = widths[words] { return known }
        let font = NSFont.systemFont(ofSize: size, weight: .medium)
        let width = broken(words).split(separator: "\n").map { (String($0) as NSString).size(withAttributes: [.font: font]).width }.max() ?? 0
        widths[words] = width
        return width
    }
    private static func broken(_ words: String) -> String { words.split(separator: " ", maxSplits: 1).joined(separator: "\n") }

    var body: some View {
        let ink = down ? Color.black : use == nil ? Theme.tertiary.opacity(0.6) : Theme.ink
        VStack(alignment: trailing ? .trailing : .leading, spacing: 0) {
            Text(mark).font(.system(size: 10.5, weight: .semibold)).foregroundStyle(down ? Color.black : use == nil ? Theme.tertiary.opacity(0.6) : Theme.tertiary)
            Spacer(minLength: 0)
            Group {
                if let use, use.short.isEmpty, let badge = use.badge {
                    Text(badge).font(.system(size: 10.5, weight: .bold)).foregroundStyle(Theme.ink).frame(width: 15, height: 15).background(Color(cgColor: DeckPaint.blue))
                } else if let plain = use?.short {
                    let large = form == .uppercase, short = large ? plain.capitals : plain, size: CGFloat = large ? 9.5 : 11
                    let tight = Self.widest(short, size) > (narrow ? 32 : 44)
                    Text(tight ? Self.broken(short) : short).font(.system(size: size, weight: .medium)).foregroundStyle(ink).lineLimit(short.contains(" ") ? 2 : 1).lineSpacing(-1)
                        .multilineTextAlignment(trailing ? .trailing : .leading).minimumScaleFactor(tight ? 0.6 : 0.9).fixedSize(horizontal: false, vertical: true)
                }
            }
        }
        .padding(.horizontal, 6).padding(.vertical, 5)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: trailing ? .trailing : .leading)
        .overlay(alignment: trailing ? .topLeading : .topTrailing) {
            if let use {
                let other = use.deck.flatMap { $0 == deck ? nil : $0 }
                HStack(spacing: 3) {
                    if trailing, let other { DeckTile(deck: other, size: 15, inverted: down) }
                    if !use.short.isEmpty, !narrow || other == nil { KeyMark(act: use.act, badge: use.badge, ink: down ? .black : Theme.secondary).padding(.horizontal, other == nil ? 2 : 0) }
                    if !trailing, let other { DeckTile(deck: other, size: 15, inverted: down) }
                }.frame(height: 15).padding(4)
            }
        }
        .overlay(alignment: .bottom) {
            if home { Capsule().fill(down ? Color.black : Theme.tertiary).frame(width: 11, height: 1.5).padding(.bottom, 3) }
        }
        .background(Self.shape.fill(down ? Theme.ink : .white.opacity(lit || twin ? 0.14 : 0)))
        .overlay(Self.shape.strokeBorder(.white.opacity(down ? 0 : lit || twin ? 0.9 : use == nil ? 0.08 : 0.24)))
        .contentShape(Rectangle())
    }
}

private struct KeyboardThumbs: Layout {
    let gap: CGFloat
    let parts: [CGFloat]
    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        CGSize(width: proposal.width ?? 300, height: KeyboardMap.tall)
    }
    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        let unit = (bounds.width - gap * CGFloat(subviews.count - 1)) / parts.reduce(0, +)
        var x = bounds.minX
        for (index, view) in subviews.enumerated() {
            let width = index == subviews.count - 1 ? bounds.maxX - x : unit * parts[index]
            view.place(at: CGPoint(x: x, y: bounds.minY), proposal: ProposedViewSize(width: width, height: bounds.height))
            x += width + gap
        }
    }
}

private struct KeyboardWatch: NSViewRepresentable {
    @Binding var held: NSEvent.ModifierFlags
    let listening: Bool
    let press: (String?) -> Void

    final class Ear: NSView {
        var hold: ((NSEvent.ModifierFlags) -> Void)?
        var press: ((String?) -> Void)?
        private var monitor: Any?, down: UInt16?, release: DispatchWorkItem?

        override func hitTest(_ point: NSPoint) -> NSView? { nil }
        override func viewWillMove(toWindow next: NSWindow?) {
            super.viewWillMove(toWindow: next)
            if let monitor { NSEvent.removeMonitor(monitor) }
            monitor = nil
            guard next != nil else { release?.cancel(); return }
            monitor = NSEvent.addLocalMonitorForEvents(matching: [.keyDown, .keyUp, .flagsChanged]) { [weak self] event in
                nonisolated(unsafe) let key = event
                return MainActor.assumeIsolated { self?.hear(key) ?? false } ? nil : event
            }
        }
        private func hear(_ event: NSEvent) -> Bool {
            let flags = event.modifierFlags.intersection([.shift, .option, .command, .control])
            if event.type == .flagsChanged { hold?(event.window === window ? flags.intersection(KeyboardPlan.layers) : []); return false }
            if event.type == .keyUp { if event.keyCode == down { letGo() }; return false }
            let plans = KeyboardPlans.shared, editor = ShortcutEditor.shared
            guard event.window === window, event.keyCode != 53, let stroke = plans.stroke(event) else { return false }
            if window?.firstResponder is NSTextView {
                if editor.busy { editor.cancel() }
                return false
            }
            if editor.listening {
                if !event.isARepeat { editor.hear(stroke) }
                return true
            }
            if stroke == KeyStroke(.command, "z"), plans.template == .user, plans.state.undo {
                if !event.isARepeat { editor.undo() }
                return true
            }
            let key = stroke.key, use = KeyboardPlan.uses[KeyboardPlan.slot(key, flags)]
            guard KeyboardPlan.known(key), use != nil || flags.isDisjoint(with: .command), use?.id != "b137" else { return false }
            if !event.isARepeat {
                down = event.keyCode
                press?(key)
                release?.cancel()
                if flags.contains(.command) {
                    let end = DispatchWorkItem { [weak self] in self?.letGo() }
                    release = end
                    DispatchQueue.main.asyncAfter(deadline: .now() + 0.35, execute: end)
                }
            }
            return true
        }
        private func letGo() {
            down = nil
            press?(nil)
        }
    }

    func makeNSView(context: Context) -> Ear { Ear() }
    func updateNSView(_ view: Ear, context: Context) {
        view.hold = { if held != $0 { held = $0 } }
        view.press = press
        if listening, let window = view.window, window.firstResponder is NSTextView { window.makeFirstResponder(nil) }
    }
}
