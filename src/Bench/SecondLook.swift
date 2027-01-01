import AppKit
import SwiftUI
import StudioKit

@main struct SecondLook {
    @MainActor static func main() throws {
        setvbuf(stdout, nil, _IOLBF, 0)
        let app = NSApplication.shared
        app.setActivationPolicy(.prohibited)
        app.appearance = NSAppearance(named: .darkAqua)
        precondition(CommandLine.arguments.contains("--preview"))
        let domain = ProcessInfo.processInfo.processName, saved = UserDefaults.standard
        saved.removePersistentDomain(forName: domain)
        defer { saved.removePersistentDomain(forName: domain) }
        Theme.registerFonts([Edition.parts.appendingPathComponent("../Resources/NUS.woff2")])
        let words = Array(CommandLine.arguments.drop { $0 != "--preview" }.dropFirst())
        let f = try Fixture(8), out = words.first ?? "."
        try FileManager.default.createDirectory(atPath: out, withIntermediateDirectories: true)

        f.check("off until it is turned on", !SecondPass.shared.on && !SecondPass.shared.allowed)
        f.check("nothing goes to Codex by itself", !CodexLink.on && CodexAsk.current == .manual)

        let states: [(String, SecondPass.State, Bool, Bool, Bool, Bool, [String], [String])] = [
            ("off", .found, false, false, false, false, [], ["Usage", "Sign in to Codex", "Get Codex"]),
            ("missing", .missing, false, false, false, false, ["Get Codex"], ["Usage"]),
            ("ready", .ready, true, false, false, false, ["Usage"], ["Allow paid Codex use"]),
            ("signedout", .signedOut, true, false, false, false, ["Sign in to Codex"], ["Usage"]),
            ("signing", .signedOut, true, false, false, true, ["Cancel sign-in"], ["Sign in to Codex"]),
            ("key", .key, true, true, false, false, ["Allow paid Codex use"], ["Usage"]),
            ("paid", .key, true, true, true, false, [], ["Allow paid Codex use"]),
            ("credits", .ready, true, true, false, false, ["Allow paid Codex use"], ["Usage"]),
            ("old", .old, true, false, false, false, ["Update Codex"], []),
        ]
        let soon = Int(Date().timeIntervalSince1970) + 9_000
        let told = CodexPlan(name: "ChatGPT Plus", plan: "plus", windows: [.init(name: "5 hours", used: 4, minutes: 300, resets: soon), .init(name: "Week", used: 15, minutes: 10_080, resets: soon + 400_000)], efforts: ["medium", "high"], pause: nil)
        CodexMeter.shared.take(told)
        for (name, state, on, costs, paid, signing, here, gone) in states {
            let pass = SecondPass()
            saved.set(on, forKey: CodexLink.key)
            saved.set(paid, forKey: SecondPass.paid)
            let bare = CodexPlan(name: state == .key ? "API key" : told.name, plan: state == .key ? "" : told.plan, windows: [], efforts: told.efforts, pause: nil)
            CodexMeter.shared.take(state == .key || costs ? bare : state == .ready ? told : nil)
            pass.show(state, costs: costs, signing: signing)
            let d = Stand(CodexOffer(pass: pass).padding(24).frame(width: 695, height: 440, alignment: .top).background(.black).foregroundStyle(Theme.ink).buttonStyle(.plain).font(Theme.text(14)), NSSize(width: 695, height: 440))
            d.pump(0.2)
            f.check("\(name) offers one thing", here.allSatisfy { d.find($0) != nil } && gone.allSatisfy { d.find($0) == nil }, "\(here) \(gone)")
            f.check("\(name) shows the levels only where Codex can be used", (d.find(CodexLevels.name) != nil) == (state != .missing))
            f.check("\(name) focuses nothing", !(d.rig.window.firstResponder is NSText))
            d.shot(out + "/offer", name)
        }
        CodexMeter.shared.take(told)
        saved.removeObject(forKey: CodexLink.key)
        saved.removeObject(forKey: SecondPass.paid)

        f.change("1000", ["hot": ["A": 0, "C": 16, "G": 50], "memory": [0, 16]])
        f.change("1002", ["protected": true])
        f.change("1003", ["genre": "", "key": "4A"])
        f.change("1004", ["hot": ["C": 9]])
        try f.write()
        let lib = try f.library()
        let was = { (id: String) -> [String: Any] in
            let song = lib.tracks[id]!
            return ["bpm": song.bpm, "first": song.first, "hot": song.hot, "memory": song.memory, "key": song.key]
        }
        func change(_ id: String, _ more: [String: Any] = [:]) -> [String: Any] {
            let plan: [String: Any] = ["bpm": 120, "first": 0, "hot": ["A": 0, "C": 32, "G": 1], "memory": [0, 32], "pinkHot": ["C"], "pinkMemory": [32]]
            return ["event": "change", "mark": "m" + id, "id": id, "uuid": "u" + id, "pending": false, "was": was(id), "plan": plan,
                    "parts": ["grid": true, "hot": true, "memory": true], "personal": ["G"], "key": NSNull(), "genre": NSNull()].merging(more) { $1 }
        }
        func moved(_ id: String) -> [String: Any] { var old = was(id); old["hot"] = ["C": 77]; return old }
        let events: [[String: Any]] = [
            ["event": "start", "left": 5], ["event": "asked", "songs": 5],
            change("1000"), change("1002"), change("1003", ["plan": NSNull(), "key": "5A", "genre": "House"]), change("1004", ["was": moved("1004")]), change("1005", ["uuid": "other"]),
            ["event": "done", "state": "idle", "next": 60, "left": 0],
        ]
        let room = f.folder.appendingPathComponent("tool", isDirectory: true)
        try FileManager.default.createDirectory(at: room, withIntermediateDirectories: true)
        try events.map { String(decoding: try JSONSerialization.data(withJSONObject: $0), as: UTF8.self) }.joined(separator: "\n").appending("\n").write(to: room.appendingPathComponent("events"), atomically: true, encoding: .utf8)
        let tool = room.appendingPathComponent("tool")
        try """
        #!/bin/bash
        cd "$(dirname "$0")"
        echo "$*" >> words
        case "$2" in
          look) echo '{"state":"found"}';;
          state) echo '{"state":"ready","plan":"plus","costs":false,"told":{"name":"ChatGPT Plus","plan":"plus","windows":[{"name":"Week","used":31,"minutes":10080,"resets":4102444800}],"efforts":["medium"]}}';;
          run) read -r line; echo "$line" > asked; if [[ -f slow ]]; then cat > /dev/null; echo '{"event":"done","state":"canceled","next":60,"left":1}'; touch ended; else cat events; cat > taken; fi;;
        esac
        """.write(to: tool, atomically: true, encoding: .utf8)
        try FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: tool.path)
        func text(_ name: String) -> String { (try? String(contentsOf: room.appendingPathComponent(name), encoding: .utf8)) ?? "" }

        let pass = SecondPass(tool: tool, pause: .milliseconds(50), calm: .milliseconds(300))
        let work = Task { await pass.follow(lib) }
        f.wait(1.2) { false }
        f.check("nothing starts while it is off", text("words").isEmpty, text("words"))
        Task { await pass.look() }
        f.wait { pass.state == .found }
        f.check("looking starts no Codex", text("words") == "second look\n", text("words"))
        let before = lib.tracks, steps = lib.history.count
        pass.turn(true)
        f.wait { !text("taken").isEmpty }
        f.check("turning it on asks for the account", text("words").contains("second state") && pass.state == .ready)
        f.check("the plan arrives with the account", CodexMeter.shared.plan?.windows.first?.used == 31 && CodexMeter.shared.stops.count == 5)
        f.check("the request names the level", text("asked").contains("\"level\":\"\(CodexAsk.usual.rawValue)\""), text("asked"))
        f.check("the request holds places and choices only", !text("asked").contains("Track") && !text("asked").contains(".wav") && text("asked").contains("\"paid\":false"), text("asked"))
        let one = lib.tracks["1000"]!, three = lib.tracks["1003"]!
        f.check("better cues arrive in place", one.hot["C"] == 32 && one.memory == [0, 32] && one.pinkHot.contains("C"), "\(one.hot) \(one.pinkHot)")
        f.check("your G stays", one.hot["G"] == 50)
        f.check("a key and a missing genre arrive", three.key == "5A" && three.genre == "House", three.key + three.genre)
        f.check("protected, changed and replaced songs stay", ["1002", "1004", "1005"].allSatisfy { lib.tracks[$0] == before[$0] })
        f.check("all of them are settled", ["m1000", "m1002", "m1003", "m1004", "m1005"].allSatisfy(text("taken").contains), text("taken"))
        f.check("the journal calls it an analysis", lib.history.dropFirst(steps).map(\.action) == ["Analyze", "Key analyzed", "Genre analyzed"], "\(lib.history.dropFirst(steps).map(\.action))")
        f.check("one undo takes all of it back", lib.undoBrowserEdit() && ["1000", "1003"].allSatisfy { lib.tracks[$0] == before[$0] }, "\(lib.tracks["1003"]!.key)")
        f.check("the saved journal agrees", try f.library().tracks["1000"]?.hot == before["1000"]?.hot)

        try "".write(to: room.appendingPathComponent("slow"), atomically: true, encoding: .utf8)
        try FileManager.default.removeItem(at: room.appendingPathComponent("asked"))
        lib.patchInfo(id: "1006") { $0.rating = 3 }
        f.wait { !text("asked").isEmpty }
        f.check("a new change starts another look", !text("asked").isEmpty)
        saved.set(CodexAsk.thorough.rawValue, forKey: CodexAsk.key); pass.again()
        f.wait { text("asked").contains("thorough") }
        f.check("another level stops the running look and starts its own", text("asked").contains("thorough") && FileManager.default.fileExists(atPath: room.appendingPathComponent("ended").path), text("asked"))
        try FileManager.default.removeItem(at: room.appendingPathComponent("ended"))
        saved.set(CodexAsk.manual.rawValue, forKey: CodexAsk.key); pass.again()
        f.wait { FileManager.default.fileExists(atPath: room.appendingPathComponent("ended").path) }
        f.wait(0.5) { false }
        try FileManager.default.removeItem(at: room.appendingPathComponent("asked"))
        f.wait(1) { false }
        f.check("on request looks at nothing by itself", text("asked").isEmpty, text("asked"))
        saved.removeObject(forKey: CodexAsk.key); pass.again()
        f.wait { !text("asked").isEmpty }
        try FileManager.default.removeItem(at: room.appendingPathComponent("ended"))
        pass.allow()
        pass.turn(false)
        f.check("turning it off clears approval for paid reviews", !pass.allowed)
        f.wait { FileManager.default.fileExists(atPath: room.appendingPathComponent("ended").path) }
        f.check("turning it off stops it at once", FileManager.default.fileExists(atPath: room.appendingPathComponent("ended").path))
        f.wait(0.5) { false }
        try FileManager.default.removeItem(at: room.appendingPathComponent("asked"))
        f.wait(1) { false }
        f.check("and it stays off", text("asked").isEmpty)
        work.cancel()

        SecondPass.shared.show(.ready)
        saved.set(true, forKey: CodexLink.key)
        let sheet = StudioSheet(lib: lib, panel: .settings).environmentObject(StudioTiming())
        let d = Stand(sheet, NSHostingView(rootView: sheet).fittingSize)
        d.press("Analysis", wait: 0.6)
        f.check("Settings shows one slider", d.find("Usage") != nil && d.find(CodexLevels.name) != nil && d.find(CodexOffer.name) != nil && d.find("Queued for review") == nil)
        d.shot(out + "/settings", "top")
        d.scroll(700)
        d.shot(out + "/settings", "codex")
        d.scroll(5000)
        d.shot(out + "/settings", "end")
        let panel = Stand(ChangesPanel(lib: lib, timing: StudioTiming()).background(.black).foregroundStyle(Theme.ink).buttonStyle(.plain), NSSize(width: 600, height: 420))
        panel.pump(0.4)
        f.check("Changes never speaks of Codex", !says("Codex", in: panel.rig.root) && !says("not checked", in: panel.rig.root))
        panel.shot(out + "/changes", "ship")
        f.finish()
    }
}
