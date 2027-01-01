import AppKit

struct IntroKeys {
    static let layers: [NSEvent.ModifierFlags] = [[], .shift]
    var json = [[String: Any]]()
    var codes = [UInt16: Int]()
    var template = KeyTemplate.zk

    @MainActor init() {
        let plans = KeyboardPlans.shared, four = plans.four
        plans.decks(4)
        defer { if !four { plans.decks(2) } }
        let uses = KeyboardPlan.uses
        template = plans.template
        let home = KeyboardPlan.home
        func icon(_ use: KeyboardUse) -> String {
            let act = plans.commands[use.command].act
            return KeyIcon.letter(act) == nil && KeyIcon.image(act, 15) != nil ? act : ""
        }
        func add(_ name: String, _ side: Int, _ row: Int, _ wide: Bool = false, _ cap: String? = nil, _ held: Int = 0) {
            var one: [String: Any] = ["name": name, "side": side, "row": row, "wide": wide, "cap": cap ?? plans.cap(name), "held": held, "home": home.contains(name)]
            one["uses"] = held > 0 ? [] : Self.layers.map { flags -> [String: Any] in
                guard let use = uses[KeyboardPlan.slot(name, flags)] else { return [:] }
                return ["code": use.code, "deck": use.deck ?? 0, "short": use.short, "long": use.long.components(separatedBy: " · ")[0], "badge": use.badge ?? "", "icon": icon(use)]
            }
            if let code = plans.codes[name] { codes[code] = json.count }
            json.append(one)
        }
        let slim = KeyboardPlan.slim
        for row in 0..<4 { for side in 0..<2 { for name in KeyboardPlan.row(row, side) {
            add(name, side, row, slim.contains(name))
        } } }
        for (mark, held) in [("⇧", 1), ("⌃", 4), ("⌥", 2), ("⌘", 3)] { add(mark, 0, 4, false, mark, held) }
        add("spacebar", 0, 4)
        for name in ["cursor left", "cursor right"] { add(name, 1, 4) }
        for (mark, held) in [("⌘", 3), ("⌥", 2), ("⇧", 1)] { add(mark, 1, 4, false, mark, held) }
    }
}
