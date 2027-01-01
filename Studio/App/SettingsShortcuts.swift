import SwiftUI
import StudioKit

struct SettingsShortcuts: View {
    @State private var filter = ""

    var body: some View {
        ShortcutPicker().padding(.bottom, 6)
        ShortcutGuide().padding(.bottom, 11)
        StudioField(title: "Filter shortcuts", text: $filter).padding(.bottom, 6)
        ShortcutTables(filter: filter)
    }
}

struct ShortcutTables: View, SettingsPane {
    let filter: String
    @ObservedObject var plans = KeyboardPlans.shared
    @ObservedObject var editor = ShortcutEditor.shared
    @State private var more = false
    private static let wide: CGFloat = 130, apart: CGFloat = 8

    struct Line: Identifiable {
        let name: String
        var keys: [String?]
        var code = ""
        var commands: [Int?] = []
        var id: String { code + name }
        var label: String { BeatJump.words(code)?.label ?? name }
    }
    static var name: String { KeyboardPlans.shared.template.title }
    static var decks: [Line] { lines(1) { !$0.isEmpty } }
    static var upper: [Line] { lines(3) { !$0.isEmpty } }
    static var rest: [Line] { lines(0) { !$0.isEmpty } }

    private static func lines(_ first: Int, _ wanted: ([String]) -> Bool) -> [Line] {
        let plans = KeyboardPlans.shared
        var lines = [Line](), place = [String: Int]()
        for (at, command) in plans.commands.enumerated() where plans.awake(at) && first == (command.deck > 2 ? 3 : command.apart ? 0 : 1) {
            let keys = plans.keys(at), other = first > 0 ? plans.at("\(command.act).\(2 * first + 1 - command.deck)").map(plans.keys) ?? [] : []
            guard wanted(keys + other) else { continue }
            let text = keys.isEmpty ? nil : keys.map { plans.now(at, $0) }.joined(separator: ", ")
            if first == 0 { lines.append(Line(name: command.label, keys: [text], code: command.code, commands: [at])); continue }
            let code = command.apart ? command.act : command.code
            if place[code] == nil {
                place[code] = lines.count
                lines.append(Line(name: command.label.replacingOccurrences(of: " on deck \(command.deck)", with: ""), keys: [nil, nil], code: code, commands: [nil, nil]))
            }
            lines[place[code]!].keys[command.deck - first] = text
            lines[place[code]!].commands[command.deck - first] = at
        }
        return lines
    }

    private func matching(_ lines: [Line]) -> [Line] {
        filter.isEmpty ? lines : lines.filter { line in
            line.label.localizedCaseInsensitiveContains(filter) || line.keys.contains { keys in
                keys?.localizedCaseInsensitiveContains(filter) == true || keys?.components(separatedBy: ", ").contains { plans.symbols($0, tight: true).localizedCaseInsensitiveContains(filter) } == true
            }
        }
    }

    var body: some View {
        let own = plans.template == .user, open = own && (more || !filter.isEmpty)
        let decks = matching(Self.decks), upper = matching(Self.upper), rest = matching(Self.rest)
        let idle = open ? [1, 3, 0].map { matching(Self.lines($0, \.isEmpty)) } : [[], [], []]
        VStack(alignment: .leading, spacing: 18) {
            if !decks.isEmpty { table("Decks", 1, decks) }
            if !upper.isEmpty { table("Decks 3 and 4", 3, upper) }
            if !rest.isEmpty { table("Library and view", 0, rest) }
            if own, filter.isEmpty {
                Button { more.toggle() } label: {
                    HStack(spacing: 8) {
                        Text("Functions without a key")
                        Image(systemName: "chevron.right").font(.system(size: 10, weight: .semibold)).rotationEffect(.degrees(more ? 90 : 0))
                    }.outline()
                }.accessibilityValue(more ? "Open" : "Closed")
            }
            ForEach(Array(zip([("Decks", 1), ("Decks 3 and 4", 3), ("Library and view", 0)], idle)), id: \.0.1) { title, lines in
                if !lines.isEmpty { table(filter.isEmpty ? title.0 : title.0 + ", without a key", title.1, lines) }
            }
            if decks.isEmpty && upper.isEmpty && rest.isEmpty && idle.allSatisfy(\.isEmpty) && !filter.isEmpty { note("No matches") }
        }.animation(.easeInOut(duration: 0.2), value: more)
    }

    private func table(_ title: String, _ first: Int, _ lines: [Line]) -> some View {
        let columns = first > 0 ? 2 : 1
        return VStack(spacing: 0) {
            HStack(spacing: Self.apart) {
                Text(title).foregroundStyle(Theme.ink)
                Spacer(minLength: 0)
                if columns == 2 {
                    ForEach([first, first + 1], id: \.self) { deck in
                        HStack(spacing: 7) { DeckTile(deck: deck); Text("Deck \(deck)").foregroundStyle(Theme.ink) }.frame(width: Self.wide)
                    }
                }
            }.font(Theme.text(12.5, .medium)).frame(height: columns == 2 ? 38 : 28)
            Rule().padding(.trailing, columns == 2 ? 2 * (Self.wide + Self.apart) : 0)
            ForEach(lines) { line in
                HStack(spacing: Self.apart) {
                    mark(line).frame(width: 18)
                    Text(line.label)
                    Spacer(minLength: 0)
                    ForEach(Array(line.commands.enumerated()), id: \.offset) { _, at in cell(at, columns) }
                }.frame(height: 26).accessibilityElement(children: .contain).accessibilityLabel(line.label)
                if let pick = editor.pick, !pick.map, line.commands.contains(pick.command) {
                    ShortcutStrip().padding(.horizontal, 14).padding(.vertical, 9).background(RoundedRectangle(cornerRadius: 9, style: .continuous).fill(.black))
                        .overlay(RoundedRectangle(cornerRadius: 9, style: .continuous).strokeBorder(Theme.ink)).padding(.vertical, 5).zIndex(1)
                }
            }
        }
        .padding(.bottom, columns == 2 ? 6 : 0)
        .background(alignment: .trailing) {
            if columns == 2 { HStack(spacing: Self.apart) { ForEach(1...2, id: \.self) { _ in DeckPlate().frame(width: Self.wide) } } }
        }
    }

    @ViewBuilder private func mark(_ line: Line) -> some View {
        if let one = line.commands.compactMap({ $0 }).first.map({ plans.commands[$0] }) { KeyMark(act: one.act, badge: one.badge, ink: one.badge == nil ? Theme.secondary : Theme.tertiary) }
    }
    private func cell(_ at: Int?, _ columns: Int) -> some View {
        let keys = at.map(plans.keys) ?? []
        return HStack(spacing: 2) {
            if let at {
                ForEach(keys, id: \.self) { key in ShortcutKey(command: at, key: key, quiet: columns == 1) }
                if keys.isEmpty, plans.template == .user, !plans.commands[at].fixed { ShortcutKey(command: at, key: nil, quiet: true) }
            }
        }
        .frame(minWidth: Self.wide, maxWidth: columns == 2 ? Self.wide : nil, alignment: columns == 2 ? .center : .trailing)
        .onHover { if let at, !keys.isEmpty { KeyboardPoint.shared.hover(at, $0) } }
    }
}

private struct ShortcutKey: View {
    @ObservedObject var plans = KeyboardPlans.shared
    @ObservedObject var editor = ShortcutEditor.shared
    let command: Int
    let key: String?
    let quiet: Bool
    @State private var hover = false

    var body: some View {
        let one = plans.commands[command], on = editor.pick == .init(command: command, key: key, map: false)
        let shape = RoundedRectangle(cornerRadius: 5, style: .continuous)
        Button { editor.pick(command, key, map: false) } label: {
            Text(key.map { plans.symbols(plans.now(command, $0)) } ?? (hover || on ? "Add" : "–")).foregroundStyle(on ? Color.black : hover ? Theme.ink : key == nil ? Theme.tertiary : quiet ? Theme.secondary : Theme.ink)
                .lineLimit(1).fixedSize().padding(.horizontal, 6).frame(height: 22)
                .background(shape.fill(on ? Theme.ink : hover && !one.fixed ? StudioInk.hover : .clear)).contentShape(Rectangle())
        }
        .buttonStyle(.plain).disabled(one.fixed).onHover { hover = $0 }
        .accessibilityLabel(one.title).accessibilityValue(key.map { plans.symbols(plans.now(command, $0)) } ?? "No key")
    }
}
