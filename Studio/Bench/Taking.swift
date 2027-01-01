import AppKit
import SwiftUI
import StudioKit

@main struct Taking {
    @MainActor static func picture(_ view: some View, _ width: CGFloat, _ file: URL) {
        let host = NSHostingView(rootView: view.environment(\.colorScheme, .dark).padding(24).frame(width: width, alignment: .topLeading).background(Color.black))
        host.frame = NSRect(origin: .zero, size: NSSize(width: width, height: host.fittingSize.height))
        let window = NSWindow(contentRect: host.frame, styleMask: .borderless, backing: .buffered, defer: false)
        window.appearance = NSAppearance(named: .darkAqua)
        window.contentView = host
        host.layoutSubtreeIfNeeded()
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.1))
        let bits = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: Int(host.bounds.width) * 2, pixelsHigh: Int(host.bounds.height) * 2, bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
                                    colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
        bits.size = host.bounds.size
        host.cacheDisplay(in: host.bounds, to: bits)
        try? bits.representation(using: .png, properties: [:])!.write(to: file)
        print("wrote", file.path)
    }

    static func settings(_ rows: [String: String], _ more: String = "") -> Data {
        Data(("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<PROPERTIES>\n" + rows.map { "<VALUE name=\"\($0)\" val=\"\($1)\"/>\n" }.joined() + more + "</PROPERTIES>\n").utf8)
    }

    @MainActor static func main() async throws {
        setvbuf(stdout, nil, _IOLBF, 0)
        let app = NSApplication.shared
        app.setActivationPolicy(.prohibited)
        app.appearance = NSAppearance(named: .darkAqua)
        precondition(CommandLine.arguments.contains("--preview"))
        Theme.registerFonts([studioURL("../Resources/NUS.woff2")])
        let words = CommandLine.arguments.drop { $0 != "--preview" }.dropFirst(), shots = URL(fileURLWithPath: words.first ?? CommandLine.arguments.last!)
        try FileManager.default.createDirectory(at: shots, withIntermediateDirectories: true)
        let saved = UserDefaults.standard, domain = ProcessInfo.processInfo.processName
        saved.removePersistentDomain(forName: domain)
        let f = try Fixture(60), lib = try f.library(), home = f.folder.appendingPathComponent("home")
        let base = home.appendingPathComponent("Library/Application Support/Pioneer/rekordbox6")
        func put(_ name: String, _ data: Data) throws {
            let file = base.appendingPathComponent(name)
            try FileManager.default.createDirectory(at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
            try data.write(to: file)
        }
        let plans = KeyboardPlans.shared
        plans.open(f.folder.appendingPathComponent("keyboard.json"))
        plans.arrange(KeyboardLayout.types("com.apple.keylayout.German"))
        let programs = f.folder.appendingPathComponent("none").path

        let empty = TakeOver(lib, home: home, programs: programs, saved: saved)
        await empty.look()
        f.check("an empty Mac has nothing to take", empty.found?.library.state == TakeOver.Place.State.none && empty.found?.lines.isEmpty == true)
        empty.take()
        f.check("taking nothing changes nothing", !empty.taken && saved.data(forKey: TakeOver.key) == nil)

        try put("rekordbox3.settings", settings([
            "DjLayout": "20", "EqualizerMode": "1", "DeckLoadLock": "2", "CrossFaderCurve": "8", "AutoGain": "0", "WholeWaveType": "2", "ColorTypeV600": "1", "KeyStringSetting": "1",
            "playedTime": "30", "Player0_MasterTempo": "0", "Player1_MasterTempo": "0", "Player1_BeatJumpBeat": "11", "Player2_BeatJumpBeat": "11", "performaceKeyMapping": "1700000000001", "writeMytag": "1", "TrackSeparationEnable": "1"],
            "<VALUE name=\"audioDeviceManager_PerformanceMode_7\"><DEVICESETUP audioOutputDeviceName=\"Mix Box 2\"/></VALUE>"))
        try put("PlaySettings.xml", settings(["TempoRange0": "6", "TempoRange1": "6"]))
        let ids = [58, 68, 60, 21, 22, 31, 29, 34, 70, 25, 1]
        try put("browseSetting.xml", settings(["TrafficLightKeyEnabled": "1"], "<VALUE name=\"TableHeader-PlaylistTracks\"><TABLELAYOUT>" + ids.map { "<COLUMN id=\"\($0)\" visible=\"1\" width=\"90\"/>" }.joined() + "</TABLELAYOUT></VALUE>"))
        try put("KeyMappings/rekordbox_1700000000001.mappings", settings(["keyMappingName": "Meine Tasten"], """
            <VALUE name="keyMappingXml"><KEYMAPPINGS basedOnDefaults="0"><MAPPING commandId="b129" description="Load track to Deck 1" key="shift + ü"/>
            <MAPPING commandId="b12a" description="Load track to Deck 2" key="shift + cursor right"/><MAPPING commandId="zzzz" description="Etwas" key="F9"/></KEYMAPPINGS></VALUE>
            """))
        try put("MidiMappings/Mix Box 2.midi.csv", Data("@file,1,Mix Box 2\nPlayPause,PlayPause,Button,900B\n".utf8))
        try FileManager.default.createDirectory(at: home.appendingPathComponent("Library/Pioneer/rekordbox"), withIntermediateDirectories: true)
        try Data("x".utf8).write(to: home.appendingPathComponent("Library/Pioneer/rekordbox/master.db"))

        let over = TakeOver(lib, home: home, programs: programs, saved: saved)
        saved.set("STEMS", forKey: EQMode.key)
        await over.look()
        f.check("the library is found", over.found?.library.state == .ready && over.found?.library.title == "Your Rekordbox library")
        f.check("looking changes nothing", saved.object(forKey: "studio.keyLock") == nil && saved.object(forKey: Stems.key) == nil && lib.count == 2 && plans.template == .zk && AudioOutputs.shared.chosen.isEmpty)
        picture(TakeOverList(takeOver: over), 620, shots.appendingPathComponent("found.png"))
        let pane = BrowserPane(lib)
        if lib.units[0].id.isEmpty { _ = lib.load("1000", to: 1) }
        if !lib.units[1].id.isEmpty { _ = lib.eject(2) }
        let playingChoice = lib.units[0].keyLock
        over.take()
        f.check("the open list changes at once", pane.rows.shape.columns.contains(.myTag) && !pane.rows.shape.columns.contains(.genre))
        f.check("import changes the default and empty decks, preserving a loaded deck", lib.count == 2 &&
                saved.object(forKey: "studio.keyLock") as? Bool == false && !lib.units[0].id.isEmpty &&
                lib.units[0].keyLock == playingChoice && lib.units[1].id.isEmpty && !lib.units[1].keyLock)
        f.check("the master output stays the system default", AudioOutputs.shared.chosen.isEmpty && !Headphones.shared.active)
        f.check("plain settings follow", saved.integer(forKey: Deck.tempoRangeKey) == 6 && BeatJump.bars == 4 && saved.object(forKey: CueKernel.notation) as? Bool == false
                && saved.bool(forKey: "studio.protectPlaying") && CrossCurve.saved == 0.25 && saved.object(forKey: WaveShape.key) == nil && (saved.object(forKey: MyTags.comments) as? Bool ?? MyTags.commented) && saved.integer(forKey: "studio.playDelay") == 30,
                "\(saved.integer(forKey: Deck.tempoRangeKey)) \(BeatJump.bars) \(saved.object(forKey: CueKernel.notation) ?? "-") \(saved.bool(forKey: "studio.protectPlaying")) \(CrossCurve.saved) \(saved.object(forKey: WaveShape.key) ?? "-") \(saved.bool(forKey: MyTags.comments)) \(saved.integer(forKey: "studio.playDelay"))")
        let stemLine = over.found?.lines.first { $0.name == "Stems" }
        f.check("stems follow their switch", over.found?.stems == true && saved.bool(forKey: Stems.key) && stemLine?.text == "On")
        f.check("the person's own choice stays", saved.string(forKey: EQMode.key) == "STEMS")
        f.check("what is as usual is not written", saved.object(forKey: Loudness.key) == nil && saved.object(forKey: "studio.keyHighlights") == nil)
        let shape = BrowserArrangement(saved.data(forKey: BrowserArrangement.key))
        f.check("the columns come in their order", shape.columns == [.position, .preview, .art, .title, .artist, .bpm, .key, .myTag, .comments, .added, .tag], "\(shape.columns)")
        f.check("the shortcuts wait for a click", plans.template == .zk && !over.theirKeys)
        picture(TakeOverList(takeOver: over), 620, shots.appendingPathComponent("taken.png"))
        over.useKeys(true)
        f.check("one click brings their keys", plans.template == .user && plans.keys(plans.at("load.1")!).contains { $0.hasPrefix("shift + ") } && over.theirKeys, "\(plans.state.error ?? "") \(plans.at("load.1").map(plans.keys) ?? [])")
        picture(TakeOverList(takeOver: over), 620, shots.appendingPathComponent("keys.png"))
        picture(TakeOverList(takeOver: over), 420, shots.appendingPathComponent("narrow.png"))
        let kept = plans.state.keys
        over.useKeys(false)
        f.check("one click goes back", plans.template == .zk)
        over.useKeys(true)
        f.check("coming back does not bring them in again", plans.template == .user && plans.state.keys == kept)
        over.useKeys(false)

        let later = TakeOver(lib, home: home, programs: programs, saved: saved)
        saved.set(16, forKey: Deck.tempoRangeKey)
        await later.look()
        later.take()
        f.check("it is taken once", later.taken && saved.integer(forKey: Deck.tempoRangeKey) == 16)
        later.undo()
        f.check("undo puts the old values back", lib.count == 2 && lib.units.allSatisfy(\.keyLock) && AudioOutputs.shared.chosen.isEmpty && saved.object(forKey: "studio.playDelay") == nil && saved.object(forKey: Stems.key) == nil && saved.object(forKey: BrowserArrangement.key) == nil)
        f.check("without stems the mixer leaves their mode", saved.string(forKey: EQMode.key) == EQMode.standard.rawValue)
        f.check("undo leaves what changed since", saved.integer(forKey: Deck.tempoRangeKey) == 16 && !later.taken && saved.data(forKey: TakeOver.key) == nil)

        try put("rekordbox3.settings", settings(["masterDbDirectory": "/Volumes/NU TEST NOT THERE/PIONEER/Master"]))
        let away = TakeOver.find(home)
        f.check("a drive that is away is named", away?.state == .away && away?.title == "Your Rekordbox library is on NU TEST NOT THERE." && away?.help == "Connect that drive.")
        try put("rekordbox3.settings", Data(repeating: 0xff, count: 9000))
        try put("browseSetting.xml", Data("<PROPERTIES><VALUE name=\"TableHeader-Pl".utf8))
        let broken = TakeOver(lib, home: home, programs: programs, saved: saved)
        await broken.look()
        f.check("damaged files give no settings", broken.found?.stems == nil && broken.found?.library.state == .ready && broken.found?.lines.contains { $0.name == "Track list" } == false && broken.found?.keys.kind == "standard")
        let gone = LibraryRefresh(lib, library: f.folder.appendingPathComponent("gone"))
        gone.check(asked: true)
        f.check("a library that is gone is not called up to date", lib.message == "The Rekordbox library is not there. NU CRATE shows it as it was.", lib.message)
        let clock = ContinuousClock(), time = await clock.measure { for _ in 0..<20 { await over.look() } } / 20
        print("ok a look takes", time)
        if words.contains("real") {
            let real = TakeOver(lib, saved: saved)
            let time = await clock.measure { await real.look() }
            let found = real.found
            print("ok real: state", found?.library.state.rawValue ?? "-", "lines", found?.lines.count ?? 0, "columns", found?.columns.count ?? 0, "keys", found?.keys.kind ?? "-", "maps", found?.midi.count ?? 0, "time", time)
        }
        saved.removePersistentDomain(forName: domain)
        f.finish()
    }
}
