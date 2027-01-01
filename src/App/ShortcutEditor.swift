import AppKit
import SwiftUI
import StudioKit
import UniformTypeIdentifiers

@MainActor final class ShortcutEditor: ObservableObject {
    static let shared = ShortcutEditor()

    struct Pick: Equatable {
        var command: Int?
        var key: String?
        let map: Bool
    }

    private let plans = KeyboardPlans.shared
    @Published private(set) var pick: Pick?
    @Published private(set) var adding = false
    @Published private(set) var heard: String?
    @Published private(set) var owner: Int?
    @Published private(set) var problem = ""
    @Published private(set) var said = ""
    private var quiet: DispatchWorkItem?

    var busy: Bool { pick != nil }
    var listening: Bool { pick?.command != nil && plans.template == .user }

    func pick(_ command: Int?, _ key: String?, map: Bool) {
        let next = Pick(command: command, key: key, map: map)
        let same = pick == next
        cancel()
        if !same, command.map({ !plans.commands[$0].fixed }) ?? (plans.template == .user) { pick = next }
    }
    func cancel() {
        (pick, adding, heard, owner, problem) = (nil, false, nil, nil, "")
        quiet?.cancel()
        said = ""
    }
    func say(_ text: String) {
        cancel()
        guard !text.isEmpty else { return }
        said = text
        let end = DispatchWorkItem { [weak self] in self?.said = "" }
        quiet = end
        DispatchQueue.main.asyncAfter(deadline: .now() + 4, execute: end)
    }
    private func done(_ state: KeyboardPlans.State, _ text: String = "") { say(state.error ?? state.refused ?? state.said ?? text) }

    func choose(_ template: KeyTemplate) {
        guard template != plans.template else { return }
        done(plans.tell(["ask": "choose", "template": template.rawValue]))
    }
    func start(_ template: KeyTemplate) { done(plans.tell(["ask": "start", "template": template.rawValue])) }
    func undo() { done(plans.tell(["ask": "undo"])) }

    func change(copying: Bool) {
        guard let now = pick, let command = now.command else { return }
        let from = plans.template
        if copying { start(from) } else { choose(.user) }
        guard plans.template == .user else { return }
        let keys = plans.keys(command)
        pick = Pick(command: command, key: keys.first { $0 == now.key } ?? keys.first, map: now.map)
    }

    func another() {
        adding.toggle()
        (heard, owner, problem) = (nil, nil, "")
    }
    func hear(_ stroke: KeyStroke) {
        guard let pick, let command = pick.command else { return }
        send(stroke.text, "ask", pick, command)
    }
    func settle(_ how: String) {
        guard let pick, let command = pick.command, let heard else { return }
        send(heard, how, pick, command)
    }
    private func send(_ key: String, _ how: String, _ pick: Pick, _ command: Int) {
        var words: [String: Any] = ["ask": "set", "command": plans.commands[command].name, "key": key, "how": how]
        if !adding { words["old"] = pick.key }
        let state = plans.tell(words)
        (heard, owner, problem) = (nil, nil, "")
        if let why = state.refused { problem = why }
        else if let name = state.taken { (heard, owner) = (key, plans.at(name)) }
        else { done(state, "\(plans.symbols(key)) → \(plans.commands[command].title)") }
    }
    func assign(_ command: Int) {
        guard let key = pick?.key else { return }
        done(plans.tell(["ask": "set", "command": plans.commands[command].name, "key": key, "how": "replace"]), "\(plans.symbols(key)) → \(plans.commands[command].title)")
    }
    func remove() {
        guard let pick, let command = pick.command, let key = pick.key else { return }
        done(plans.tell(["ask": "clear", "command": plans.commands[command].name, "key": key]), "\(plans.symbols(key)) cleared")
    }
    func reset() {
        guard let command = pick?.command else { return }
        done(plans.tell(["ask": "reset", "command": plans.commands[command].name]), "\(plans.commands[command].title) · default restored")
    }

    func bring() {
        cancel()
        let panel = NSOpenPanel()
        panel.title = "Choose a shortcut file"
        panel.allowedContentTypes = [.json] + [UTType(filenameExtension: "mappings")].compactMap { $0 }
        if panel.runModal() == .OK, let file = panel.url { done(plans.tell(["ask": "import", "path": file.path])) }
    }
    func export() {
        cancel()
        let panel = NSSavePanel()
        panel.title = "Export the shortcuts"
        panel.allowedContentTypes = [.json]
        panel.nameFieldStringValue = "NU CRATE shortcuts.json"
        if panel.runModal() == .OK, let file = panel.url { done(plans.tell(["ask": "export", "path": file.path])) }
    }
}

@MainActor final class KeyboardPoint: ObservableObject {
    static let shared = KeyboardPoint()
    @Published private(set) var command: Int?

    func hover(_ at: Int, _ inside: Bool) {
        if inside { command = at } else if command == at { command = nil }
    }
    func rest() { command = nil }
}

private struct ShortcutMenu<Items: View>: View {
    let name: String
    @ViewBuilder let items: Items

    var body: some View {
        Menu { items } label: {
            HStack(spacing: 6) {
                Text(name).font(.system(size: 12.5, weight: .medium))
                Image(systemName: "chevron.down").font(.system(size: 10, weight: .medium)).foregroundStyle(Theme.secondary)
            }.foregroundStyle(Theme.ink).padding(.horizontal, 14).frame(height: 34).contentShape([.interaction, .focusEffect], Capsule(style: .circular))
                .overlay(Capsule(style: .circular).strokeBorder(StudioInk.edge))
        }.menuStyle(.button).menuIndicator(.hidden).buttonStyle(.plain).fixedSize().accessibilityLabel(name)
    }
}

struct ShortcutPicker: View {
    @ObservedObject private var plans = KeyboardPlans.shared
    private let editor = ShortcutEditor.shared

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 10) {
                StudioSegments(label: "Shortcuts", values: KeyTemplate.allCases, value: Binding(get: { plans.template }, set: { editor.choose($0) }), height: 34) { $0.title }.fixedSize()
                Spacer(minLength: 0)
                if plans.template == .user {
                    if plans.state.undo { Button { editor.undo() } label: { Text("Undo").outline() } }
                    ShortcutMenu(name: "More") {
                        Button("Reset to REKORDBOX") { editor.start(.rekordbox) }
                        Button("Start from ZK SPLIT") { editor.start(.zk) }
                        Divider()
                        Button("Import…") { editor.bring() }
                        Button("Export…") { editor.export() }
                    }
                }
            }
            if !plans.state.note.isEmpty { Text(plans.state.note).font(Theme.text(13)).foregroundStyle(Theme.tertiary).fixedSize(horizontal: false, vertical: true) }
        }
    }
}

struct ShortcutStrip: View {
    @ObservedObject private var plans = KeyboardPlans.shared
    @ObservedObject private var editor = ShortcutEditor.shared
    private var command: KeyboardPlans.Command? { editor.pick?.command.map { plans.commands[$0] } }
    private var title: String {
        if let command { return command.title }
        return editor.pick?.key.map { plans.symbols($0) } ?? ""
    }
    private var prompt: String {
        if command == nil { return "Unassigned" }
        if plans.template != .user { return "\(plans.template.title) is read-only · edit in USER" }
        if let owner = editor.owner, let heard = editor.heard { return "\(plans.symbols(heard)) assigned to \(plans.commands[owner].title)" }
        if !editor.problem.isEmpty { return editor.problem + " Press other keys" }
        return editor.adding ? "Press an additional key" : "Press new keys"
    }

    var body: some View {
        HStack(spacing: 8) {
            VStack(alignment: .leading, spacing: 3) {
                HStack(spacing: 8) {
                    Text(title).font(.system(size: 13.5, weight: .semibold))
                    if command != nil, let key = editor.pick?.key { Text(plans.symbols(editor.pick?.command.map { plans.now($0, key) } ?? key)).font(.system(size: 13.5)).foregroundStyle(Theme.tertiary) }
                }
                Text(prompt).font(Theme.text(12.5, .medium)).foregroundStyle(editor.listening ? Theme.ink : Theme.secondary)
            }.lineLimit(1).minimumScaleFactor(0.85).accessibilityElement(children: .combine)
            Spacer(minLength: 0)
            Button { editor.cancel() } label: { Text("Cancel").outline() }
            if command == nil { choices }
            else if plans.template != .user {
                Button { editor.change(copying: true) } label: { Text("Copy all to USER").outline() }
                Button { editor.change(copying: false) } label: { Text("Change in USER").outline(true) }
            } else if editor.owner != nil {
                let swaps = editor.pick?.key != nil && !editor.adding
                Button { editor.settle("replace") } label: { Text("Replace").outline(!swaps) }
                if swaps { Button { editor.settle("swap") } label: { Text("Swap").outline(true) } }
            } else if let at = editor.pick?.command {
                if plans.moved.contains(at) { Button { editor.reset() } label: { Text("Reset").outline() } }
                if editor.pick?.key != nil {
                    Button { editor.remove() } label: { Text("Remove").outline() }
                    Button { editor.another() } label: { Text("Add key").outline(lit: editor.adding) }
                }
            }
        }.fixedSize(horizontal: false, vertical: true)
    }

    private var choices: some View {
        ShortcutMenu(name: "Choose function") {
            ForEach(MidiSettings.groups, id: \.0) { group, name in
                let list = plans.commands.filter { $0.group == group && plans.at($0.name).map(plans.awake) == true && !$0.fixed && ($0.apart || $0.deck == 1) }
                if !list.isEmpty { Menu(name) { items(list) } }
            }
        }
    }
    private func items(_ list: [KeyboardPlans.Command]) -> some View {
        ForEach(list) { command in
            if command.apart { entry(command, command.label) }
            else {
                Menu(command.title.components(separatedBy: ", deck").first ?? command.label) {
                    ForEach(1...4, id: \.self) { deck in
                        if let at = plans.at("\(command.act).\(deck)") { entry(plans.commands[at], "Deck \(deck)") }
                    }
                }
            }
        }
    }
    @ViewBuilder private func entry(_ command: KeyboardPlans.Command, _ words: String) -> some View {
        if let at = plans.at(command.name) { Button(words) { editor.assign(at) } }
    }
}
