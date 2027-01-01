import AppKit
import Carbon
import SwiftUI

@_silgen_name("nu_keys_ask")
private func keysAsk(_ ask: UnsafePointer<UInt8>?, _ count: Int, _ size: UnsafeMutablePointer<Int>) -> UnsafePointer<UInt8>?

enum KeyTemplate: String, CaseIterable, Decodable {
    case zk, rekordbox, user
    var title: String {
        switch self {
        case .zk: "ZK SPLIT"
        case .rekordbox: "REKORDBOX"
        case .user: "USER"
        }
    }
}

struct KeyStroke: Hashable {
    static let marks: [(name: String, flag: NSEvent.ModifierFlags)] = [("ctrl", .control), ("shift", .shift), ("option", .option), ("command", .command)]
    static let all: NSEvent.ModifierFlags = [.control, .shift, .option, .command]
    let raw: UInt, key: String
    var flags: NSEvent.ModifierFlags { NSEvent.ModifierFlags(rawValue: raw) }

    init(_ flags: NSEvent.ModifierFlags, _ key: String) { (raw, self.key) = (flags.intersection(Self.all).rawValue, key) }
    init(_ text: String) {
        var parts = text.components(separatedBy: " + ")
        let last = parts.removeLast()
        self.init(parts.reduce(into: []) { flags, part in if let mark = Self.marks.first(where: { $0.name == part }) { flags.insert(mark.flag) } }, last == "+" ? "=" : last)
    }
    var text: String {
        (Self.marks.filter { flags.contains($0.flag) }.map(\.name) + [flags.contains(.command) && key == "=" ? "+" : key]).joined(separator: " + ")
    }
    var plainer: KeyStroke? {
        if key.hasPrefix("numpad ") { return KeyStroke(flags, key.hasSuffix("+") ? "=" : String(key.dropFirst(7))) }
        return flags == [.shift, .command] && ["=", "-"].contains(key) ? KeyStroke(.command, key) : nil
    }
}

enum KeyboardLayout {
    private static let typing = (UInt16(0)...50).filter { ![36, 48, 49].contains($0) }

    static func types(_ id: String? = nil) -> [String: String] {
        let source = id.map { id in
            (TISCreateInputSourceList([kTISPropertyInputSourceID: id] as CFDictionary, true)?.takeRetainedValue() as? [TISInputSource])?.first
        } ?? TISCopyCurrentASCIICapableKeyboardLayoutInputSource()?.takeRetainedValue()
        guard let source, let raw = TISGetInputSourceProperty(source, kTISPropertyUnicodeKeyLayoutData) else { return [:] }
        let data = Unmanaged<CFData>.fromOpaque(raw).takeUnretainedValue() as Data, board = UInt32(LMGetKbdType())
        return data.withUnsafeBytes { bytes in
            guard let layout = bytes.bindMemory(to: UCKeyboardLayout.self).baseAddress else { return [:] }
            return typing.reduce(into: [:]) { found, code in
                var dead = UInt32(0), count = 0, units = [UniChar](repeating: 0, count: 4)
                let failed = UCKeyTranslate(layout, code, UInt16(kUCKeyActionDown), 0, board, OptionBits(kUCKeyTranslateNoDeadKeysMask), &dead, 4, &count, &units)
                if failed == 0, count > 0 { found[String(code)] = String(utf16CodeUnits: units, count: count) }
            }
        }
    }
}

@MainActor final class KeyboardPlans: ObservableObject {
    static let shared = KeyboardPlans()

    struct Command: Decodable, Identifiable {
        let name, act, id, group: String
        let deck: Int
        let short, long, label: String
        let badge: String?
        let apart, repeats, anywhere, fixed: Bool
        var code: String { apart ? id : String(id.dropFirst(2)) }
        var title: String {
            let words = apart ? label : BeatJump.words(code)?.label ?? label
            return apart ? words : words + ", deck \(deck)"
        }
    }
    struct State: Decodable {
        var template = KeyTemplate.zk, undo = false, mine = false, note = "", moved = [Int](), keys = [[String]]()
        var live = [[String?]]()
        var error, refused, taken, said: String?
    }
    private struct Table: Decodable { let commands: [Command] }
    private struct Layout: Decodable { let names, caps: [String: String] }

    @Published private(set) var revision = 0
    private(set) var state = State()
    private(set) var commands = [Command]()
    private(set) var entries = [SplitKeys.Entry]()
    private(set) var uses = [String: KeyboardUse]()
    private(set) var named = [String: KeyboardUse]()
    private(set) var codes = [String: UInt16]()
    private(set) var used = Set<String>()
    private var asleep = Set<String>()
    private(set) var four = false
    private var index = [String: Int](), owner = [KeyStroke: Int](), names = [UInt16: String](), caps = [String: String](), types = [String: String]()
    private var items = [(item: NSMenuItem, command: String)](), watch: NSObjectProtocol?

    var template: KeyTemplate { state.template }
    var moved: Set<Int> { Set(state.moved) }

    private init() {
        commands = ask(["ask": "commands"], as: Table.self)?.commands ?? []
        index = Dictionary(uniqueKeysWithValues: commands.enumerated().map { ($1.name, $0) })
        arrange()
        let quiet = !Set(CommandLine.arguments).isDisjoint(with: ["--preview", "--check-studio"])
        open(quiet ? nil : studioURL("Data/keyboard.json"))
        watch = DistributedNotificationCenter.default().addObserver(forName: Notification.Name(kTISNotifySelectedKeyboardInputSourceChanged as String), object: nil, queue: .main) { _ in
            MainActor.assumeIsolated { KeyboardPlans.shared.arrange() }
        }
    }

    func open(_ file: URL?) {
        let split = "Profiles/Keyboard/ZK_Split_Qwerty.mappings"
        var words = ["ask": "open", "zk": studioURL(split).path, "rekordbox": studioURL("Profiles/Keyboard/rekordbox.json").path]
        words["file"] = file?.path
        tell(words)
    }
    func arrange(_ next: [String: String] = KeyboardLayout.types()) {
        KeyboardPlan.iso = KBGetLayoutType(Int16(LMGetKbdType())) == UInt32(kKeyboardISO)
        guard next != types || names.isEmpty, let made = ask(["ask": "layout", "types": next], as: Layout.self) else { return }
        types = next
        caps = made.caps
        names = made.names.reduce(into: [:]) { found, pair in found[UInt16(pair.key) ?? 0] = pair.value }
        codes = names.reduce(into: [:]) { $0[$1.value] = $1.key }
        if !state.keys.isEmpty { rebuild() }
    }

    @discardableResult func tell(_ words: [String: Any]) -> State {
        guard let next = ask(words, as: State.self) else { return state }
        let same = next.template == state.template && next.keys == state.keys && next.live == state.live && next.undo == state.undo && next.note == state.note
        state = next
        if !same { rebuild() }
        return next
    }
    private func ask<Reply: Decodable>(_ words: [String: Any], as: Reply.Type) -> Reply? {
        guard let bytes = try? JSONSerialization.data(withJSONObject: words) else { return nil }
        var size = 0
        guard let reply = bytes.withUnsafeBytes({ keysAsk($0.bindMemory(to: UInt8.self).baseAddress, $0.count, &size) }), size > 0 else { return nil }
        return try? JSONDecoder().decode(Reply.self, from: Data(bytes: reply, count: size))
    }

    private func rebuild() {
        (entries, uses, named, owner, used) = ([], [:], [:], [:], [])
        for (at, command) in commands.enumerated() where state.live.indices.contains(at) && awake(at) {
            for text in live(at) {
                let stroke = KeyStroke(text), use = KeyboardUse(at, command, text)
                owner[stroke] = at
                used.insert(stroke.key)
                entries.append(SplitKeys.Entry(id: command.id, label: command.label, key: text))
                uses[KeyboardPlan.slot(stroke.key, stroke.flags)] = use
                if named[command.id] == nil { named[command.id] = use }
            }
        }
        for (item, command) in items { dress(item, command) }
        revision += 1
    }

    func rest(_ group: String, _ on: Bool) {
        guard asleep.contains(group) != on else { return }
        if on { asleep.insert(group) } else { asleep.remove(group) }
        rebuild()
    }
    func awake(_ at: Int) -> Bool { !asleep.contains(commands[at].group) }

    func at(_ name: String) -> Int? { index[name] }
    func keys(_ command: Int) -> [String] { state.keys.indices.contains(command) ? state.keys[command] : [] }
    func live(_ command: Int) -> [String] { state.live.indices.contains(command) ? state.live[command].compactMap { $0 } : [] }
    func now(_ command: Int, _ key: String) -> String {
        guard let at = keys(command).firstIndex(of: key), state.live.indices.contains(command), state.live[command].indices.contains(at) else { return key }
        return state.live[command][at] ?? key
    }
    func decks(_ count: Int) {
        guard four != (count > 2) else { return }
        four.toggle()
        tell(["ask": "decks", "count": count])
    }
    func stroke(_ event: NSEvent) -> KeyStroke? { names[event.keyCode].map { KeyStroke(event.modifierFlags, $0) } }
    func command(_ stroke: KeyStroke) -> Int? { owner[stroke] ?? stroke.plainer.flatMap { owner[$0] } }
    func name(_ code: UInt16) -> String { names[code] ?? "" }

    func cap(_ key: String) -> String {
        KeyboardPlan.marks[key] ?? caps[key] ?? (key.hasPrefix("numpad ") ? key.dropFirst(7) + " (pad)" : key.count == 1 ? key.uppercased() : key.prefix(1).uppercased() + key.dropFirst())
    }
    func symbols(_ text: String, tight: Bool = false) -> String {
        let stroke = KeyStroke(text), order: [(NSEvent.ModifierFlags, String)] = [(.control, "⌃"), (.option, "⌥"), (.shift, "⇧"), (.command, "⌘")]
        return (order.filter { stroke.flags.contains($0.0) }.map(\.1) + [cap(stroke.key)]).joined(separator: tight ? "" : " ")
    }
    func mark(_ name: String, _ deck: Int = 0) -> String {
        guard let at = index[deck == 0 ? name : "\(name).\(deck)"], let key = live(at).first else { return "" }
        return symbols(key, tight: true)
    }
    func hint(_ name: String, _ deck: Int = 0) -> String {
        let mark = mark(name, deck)
        return mark.isEmpty ? "" : "  " + mark
    }

    func follow(_ item: NSMenuItem, _ command: String) {
        items.append((item, command))
        dress(item, command)
    }
    private func dress(_ item: NSMenuItem, _ command: String) {
        let stroke = index[command].flatMap { live($0).map(KeyStroke.init).first { $0.flags.contains(.command) && $0.key.count == 1 } }
        item.keyEquivalent = stroke.map { $0.key == "=" ? "+" : caps[$0.key]?.lowercased() ?? $0.key } ?? ""
        item.keyEquivalentModifierMask = stroke?.flags ?? .command
    }
}
