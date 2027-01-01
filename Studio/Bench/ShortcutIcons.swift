import AppKit
import SwiftUI
import StudioKit

@main struct ShortcutIcons {
    @MainActor static func main() throws {
        setvbuf(stdout, nil, _IOLBF, 0)
        let app = NSApplication.shared
        app.setActivationPolicy(.prohibited)
        app.appearance = NSAppearance(named: .darkAqua)
        precondition(CommandLine.arguments.contains("--preview"))
        Theme.registerFonts([studioURL("../Resources/NUS.woff2")])
        let out = CommandLine.arguments.last!, plans = KeyboardPlans.shared, editor = ShortcutEditor.shared
        var failed = 0
        func check(_ name: String, _ ok: Bool, _ note: String = "") { print(ok ? "ok  " : "FAIL", name, ok ? "" : note); if !ok { failed += 1 } }
        plans.arrange(KeyboardLayout.types("com.apple.keylayout.US"))
        plans.rest("stem", false)
        let size = NSSize(width: 688, height: 400)
        func picture<V: View>(_ view: V, _ size: NSSize, _ name: String?, _ before: (Rig) -> Void = { _ in }) throws -> Rig {
            let rig = Rig(view.background(.black).preferredColorScheme(.dark).buttonStyle(.plain).environmentObject(StudioTiming()), size)
            func settle(_ time: Double) {
                let end = Date().addingTimeInterval(time)
                while Date() < end {
                    if let next = app.nextEvent(matching: .any, until: Date(timeIntervalSinceNow: 0.004), inMode: .default, dequeue: true) { app.sendEvent(next) }
                    rig.root.layoutSubtreeIfNeeded(); CATransaction.flush()
                }
            }
            settle(0.3)
            before(rig)
            settle(0.3)
            guard let name else { return rig }
            let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: Int(size.width * 2), pixelsHigh: Int(size.height * 2), bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
            rep.size = size
            rig.root.cacheDisplay(in: rig.root.bounds, to: rep)
            try rep.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: "\(out)/\(name).png"))
            return rig
        }
        let bare = Set(plans.commands.filter { $0.badge == nil && KeyIcon.image($0.act, 11) == nil }.map(\.act))
        check("each of \(plans.commands.count) functions has a sign", bare.isEmpty, bare.sorted().joined(separator: ", "))
        let wide = Set(plans.commands.filter { $0.badge == nil && (KeyIcon.image($0.act, KeyMark.size($0.act))?.size.width ?? 0) > 19 }.map(\.act))
        check("every sign fits its column", wide.isEmpty, wide.sorted().joined(separator: ", "))
        check("a hot cue has its letter, an effect FX, a headphone key headphones", KeyIcon.letter("hotcue.a") == "A" && KeyIcon.letter("hotcue.clear.a") == nil && KeyIcon.image("headphone.toggle", 11) != nil && KeyIcon.image("effect.toggle", 11) != nil)
        plans.decks(4)
        let layers: [(String, NSEvent.ModifierFlags)] = [("plain", []), ("shift", .shift), ("control", .control), ("option", .option), ("command", .command), ("control-shift", [.control, .shift]), ("shift-command", [.shift, .command]), ("option-shift", [.option, .shift]), ("option-command", [.option, .command])]
        for template in KeyTemplate.allCases {
            editor.choose(template)
            for (name, flags) in layers {
                if name == "shift" { check("\(template.title): Shift is \(KeyboardPlan.decks(plans.uses, flags))", KeyboardPlan.decks(plans.uses, flags) == (template == .zk ? [3, 4] : [1, 2])) }
                _ = try picture(KeyboardMap(layer: flags).padding(20).frame(width: size.width, height: size.height), size, "map-\(template.rawValue)-\(name)")
            }
            let tall = CGFloat(ShortcutTables.decks.count + ShortcutTables.upper.count + ShortcutTables.rest.count) * 26 + 200
            _ = try picture(ShortcutTables(filter: "").padding(20).frame(width: 688, height: tall, alignment: .top), NSSize(width: 688, height: tall), "table-\(template.rawValue)")
        }
        editor.choose(.zk)
        _ = try picture(KeyboardMap(pinned: "w").padding(20).frame(width: size.width, height: size.height), size, "state-lit")
        for key in ["w", "`", "j"] {
            _ = try picture(KeyboardMap().padding(20).frame(width: size.width, height: size.height), size, "state-pressed-\(key == "`" ? "corner" : key)") { rig in
                let event = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: rig.window.windowNumber, context: nil, characters: "", charactersIgnoringModifiers: "", isARepeat: false, keyCode: plans.codes[key]!)!
                app.postEvent(event, atStart: false)
            }
        }
        editor.choose(.user)
        editor.start(.zk)
        editor.pick(plans.at("loop.1")!, "t", map: true)
        _ = try picture(KeyboardMap().padding(20).frame(width: size.width, height: size.height), size, "state-picked")
        editor.cancel()
        plans.tell(["ask": "set", "command": "quantize.1", "key": "d", "how": "ask"])
        plans.tell(["ask": "set", "command": "bend.faster.2", "key": "b", "how": "ask"])
        plans.tell(["ask": "set", "command": "sync.2", "key": "c", "how": "ask"])
        plans.tell(["ask": "set", "command": "hotcue.f.1", "key": "[", "how": "ask"])
        _ = try picture(KeyboardMap().padding(20).frame(width: size.width, height: size.height), size, "state-edited")
        print(failed == 0 ? "PASS" : "FAILED \(failed)")
        exit(failed == 0 ? 0 : 1)
    }
}
