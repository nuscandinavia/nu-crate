import AppKit
import SwiftUI
import StudioKit

@main struct ProfileRow {
    @MainActor static func main() throws {
        setvbuf(stdout, nil, _IOLBF, 0)
        let app = NSApplication.shared
        app.setActivationPolicy(.prohibited)
        app.appearance = NSAppearance(named: .darkAqua)
        precondition(CommandLine.arguments.contains("--preview"))
        let domain = ProcessInfo.processInfo.processName, saved = UserDefaults.standard
        saved.removePersistentDomain(forName: domain)
        defer { saved.removePersistentDomain(forName: domain) }
        Theme.registerFonts([studioURL("../Resources/NUS.woff2")])
        CodexLink.shared.show(.ready, "ChatGPT account")
        let out = CommandLine.arguments.last.flatMap { $0.hasPrefix("/") ? $0 : nil }
        var failed = 0
        for profile in CueProfile.all { failed += row(profile, out) }
        failed += try page(out)
        print("failed", failed)
        exit(failed == 0 ? 0 : 1)
    }

    @MainActor static func frame(_ d: Stand, _ hit: NSObject) -> CGRect {
        typealias Frame = @convention(c) (NSObject, Selector) -> NSRect
        let s = NSSelectorFromString("accessibilityFrame")
        return d.rig.window.convertFromScreen(unsafeBitCast(hit.method(for: s), to: Frame.self)(hit, s))
    }

    @MainActor static func row(_ profile: CueProfile, _ out: String?) -> Int {
        let track = ProfileTrack.example, plan = ProfilePlan(profile, on: track), places = plan.places(profile, on: track)
        let order = profile.id == "ZK" ? "ABCFDEGH" : "ABCDEFGH"
        var failed = 0
        for width in [632.0, 647, 900] {
            let view = Demo(profile: profile).padding(28).frame(width: width + 56, alignment: .topLeading)
                .background(.black).foregroundStyle(.white).buttonStyle(.plain).preferredColorScheme(.dark).font(.system(size: 13.5)).tint(.white)
            let d = Stand(view, NSHostingView(rootView: view).fittingSize), name = "\(profile.id) at \(Int(width))"
            d.pump(0.3)
            let cells = places.compactMap { place in d.find("Hot cue \(place.id), \(place.cue.title)").map { (place, frame(d, $0)) } }
            let boxes: [CGRect] = cells.map(\.1), apart = zip(boxes, boxes.dropFirst()).allSatisfy { $0.maxX <= $1.minX }
            let level = Set(boxes.map { $0.minY.rounded() }).count == 1 && Set(boxes.map { $0.height.rounded() }).count == 1
            d.expect("\(name): one line in order of time", places.map(\.id).joined() == order && boxes.count == 8 && apart && level, "\(places.map(\.id).joined()) \(boxes.map { Int($0.width) })")
            let left = 28.0, unit: Double = width / Double(track.bars)
            let off: [Double] = cells.map { place, box in abs(box.minX - left - unit * Double(place.at)) }
            d.expect("\(name): a box starts at its cue", off.allSatisfy { $0 < 1 }, "\(off.max() ?? -1)")
            let small: [NSAttributedString.Key: Any] = [.font: NSFont.systemFont(ofSize: 11.5)]
            let room: [Double] = cells.map { place, box in box.width - 6 - (place.cue.title as NSString).size(withAttributes: small).width }
            d.expect("\(name): every name has room", room.min() ?? 0 >= 5, "\(room.map { String(format: "%.1f", $0) })")
            if let out {
                d.shot(out, "\(profile.id)-\(Int(width))")
                if width == 647 {
                    for place in places { d.press("Hot cue \(place.id), \(place.cue.title)"); d.shot(out, "\(profile.id)-lit-\(place.id)"); d.press("Hot cue \(place.id), \(place.cue.title)") }
                }
            }
            failed += d.failed
        }
        let d = Stand(EmptyView(), NSSize(width: 10, height: 10))
        let free = places.filter { !$0.set }
        d.expect("\(profile.id): only G has no cue", free.map(\.id) == ["G"] && plan.hot["G"] == nil && plan.hot.count == 7)
        let names = Dictionary(uniqueKeysWithValues: places.map { ($0.id, $0.cue.title) }), change = profile.id == "ZK" ? "F" : "D"
        d.expect("\(profile.id): both changes share a name without a drop or break", names[change] == names["G"] && ["drop", "break", "extra"].allSatisfy { !names["G"]!.lowercased().contains($0) }, names["G"]!)
        let words = [profile.summary] + profile.steps.flatMap { [$0.title, $0.detail] } + places.map { profile.rule($0.cue) } + profile.tints.map(\.text)
        d.expect("\(profile.id): nothing talks to the user", words.allSatisfy { text in !text.lowercased().contains("your") && !text.contains("free") && !text.contains("by hand") }, words.joined(separator: " | "))
        for place in places {
            let bold: [NSAttributedString.Key: Any] = [.font: NSFont.systemFont(ofSize: 13, weight: .medium)], plain: [NSAttributedString.Key: Any] = [.font: NSFont.systemFont(ofSize: 13)]
            let title = "\(place.id)  \(place.cue.title)" as NSString, rule = profile.rule(place.cue) as NSString
            let wide: Double = title.size(withAttributes: bold).width + 10 + rule.size(withAttributes: plain).width
            d.expect("\(profile.id): the line for \(place.id) fits", wide < 632, "\(Int(wide)) \(profile.rule(place.cue))")
        }
        return failed + d.failed
    }

    @MainActor static func page(_ out: String?) throws -> Int {
        let lib = try Library(), files = FileManager.default
        let home = files.temporaryDirectory.appendingPathComponent("profile-row-\(ProcessInfo.processInfo.processIdentifier)"), folder = home.appendingPathComponent("Library/Application Support/Pioneer/rekordbox6")
        try files.createDirectory(at: folder, withIntermediateDirectories: true)
        defer { TempoRange.home = nil; try? files.removeItem(at: home) }
        try "<PROPERTIES><VALUE name=\"trackAnalysisBpmRange\" val=\"7\"/></PROPERTIES>".write(to: folder.appendingPathComponent("rekordbox3.settings"), atomically: true, encoding: .utf8)
        var failed = 0
        for (name, source, range) in [("Standard", nil, "70 to 180"), ("Rekordbox", home, "98 to 195")] as [(String, URL?, String)] {
            TempoRange.home = source
            let sheet = StudioSheet(lib: lib, panel: .settings).environmentObject(StudioTiming())
            let d = Stand(sheet, NSHostingView(rootView: sheet).fittingSize)
            d.pump(9)
            d.scroll(0)
            let marks = ["Local analysis", "Hot cue A, Intro", "BPM range \(name) \(range)", "Lower BPM limit"].map { label in d.find(label).map { frame(d, $0).minY } ?? .nan }
            d.expect("\(name): Cue profile, then BPM range", zip(marks, marks.dropFirst()).allSatisfy { $0 > $1 }, "\(marks)")
            let high = frame(d, d.find("BPM range \(name) \(range)")!), plain = (name.capitals as NSString).size(withAttributes: [.font: NSFont.systemFont(ofSize: 12.5, weight: .medium)]).width
            d.expect("\(name): the choice shows the name only", abs(high.width - plain - 24) < 2, "\(high.width) \(plain)")
            if let out { d.shot(out, "page-\(name.lowercased())"); d.scroll(440); d.shot(out, "page-\(name.lowercased())-lower") }
            failed += d.failed
        }
        return failed
    }

    struct Demo: View {
        let profile: CueProfile
        @State private var caption = ProfileCaption()
        var body: some View {
            VStack(alignment: .leading, spacing: 12) {
                HStack(spacing: 10) {
                    if !caption.name.isEmpty { Text(caption.name).fontWeight(.medium).foregroundStyle(Theme.ink) }
                    Text(caption.text.isEmpty ? profile.summary : caption.text).foregroundStyle(Theme.secondary)
                }.font(Theme.text(13)).lineLimit(1).frame(height: 18)
                ProfileDemo(profile: profile, hot: true, memory: true, running: false, caption: $caption)
            }
        }
    }
}
