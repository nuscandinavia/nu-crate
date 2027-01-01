import AppKit
import SwiftUI
import StudioKit

@main struct StemsLook {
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
        let out = CommandLine.arguments.last!, lib = try Library()
        let sheet = StudioSheet(lib: lib, panel: .settings).environmentObject(StudioTiming())
        let d = Stand(sheet, NSHostingView(rootView: sheet).fittingSize)
        d.open(.stems, wait: 1.5)
        d.shot(out, "off")
        saved.set(true, forKey: Stems.key)
        d.pump(0.6); d.shot(out, "on")
        saved.set(true, forKey: StemGlue.key); d.pump(0.8); d.shot(out, "on-dips"); d.shot(out, "on-dips-1x", scale: 1)
        saved.set(12.0, forKey: StemGlue.depthKey); d.pump(0.8); d.shot(out, "on-deep")
        saved.set(false, forKey: Stems.key)
        for (name, on) in [("turn", true), ("back", false)] {
            for frame in 1...8 {
                saved.set(!on, forKey: Stems.key); d.pump(0.6)
                saved.set(on, forKey: Stems.key); d.pump(0.02 * Double(frame)); d.shot(out, "\(name)-\(frame)")
            }
        }
        let tiles = VStack(alignment: .leading, spacing: 24) {
            StemChoice(missing: { _ in nil }, seconds: { $0 == .demucs ? 104 : 9 })
            StemChoice(missing: { $0 == .demucs ? "Not on this Mac yet" : nil })
        }.padding(20).frame(width: 676).background(.black).foregroundStyle(.white).buttonStyle(.plain).preferredColorScheme(.dark)
        let models = Stand(tiles, NSHostingView(rootView: tiles).fittingSize)
        models.pump(0.4); models.shot(out, "models")
        print("failed", d.failed)
    }
}
