import AppKit
import StudioKit
import SwiftUI

enum ShipCheck {
    static let helpers = ["Kernel/target/release/studio_tempo", "Kernel/target/release/studio_review",
                          "Kernel/target/release/studio_analyse", "Kernel/target/release/studio_stems", "Kernel/target/release/studio_output", "Export/target/release/nu-studio-export", "Rekordbox/target/release/studio_library"]
    static let engine = ["Analyse/ship.sb", "Analyse/models/cues.pak", "Analyse/models/voice.mlmodelc/model.mil", "Analyse/models/rest.mlmodelc/model.mil", "Analyse/models/stems/recipe.json"]
    static let parts = ["Controllers/generic.json", "Profiles/ZK.json", "Profiles/Keyboard/rekordbox.json",
                        "Profiles/Keyboard/ZK_Split_Qwerty.mappings", "Licenses/Licenses.json", "../Resources/NUS.woff2", "../Resources/OFL.txt"]

    @MainActor static func run() -> Int32 {
        var missing = [String]()
        let whole = AnalysisEngine.included
        for name in helpers + (whole ? ["Kernel/target/release/studio_engine"] : []) where !FileManager.default.isExecutableFile(atPath: studioHelper(name).path) { missing.append("helper " + name.split(separator: "/").last!) }
        for name in parts + (whole ? engine : []) where !FileManager.default.isReadableFile(atPath: studioURL(name).path) { missing.append("file " + name) }
        if !SplitKeys().list.contains(where: { $0.id == "3045" }) { missing.append("keyboard ZK SPLIT") }
        if whole, let problem = AnalysisEngine.missing(.spleeter) { missing.append(problem) }
        if CueProfile.current == nil { missing.append("cue profile") }
        print(RekordboxHome.now.state == .here ? "Rekordbox library found" : "Rekordbox library: " + RekordboxHome.now.state.rawValue)
        if let catalog = try? Library.readCatalog() { print("Catalog: \(catalog.tracks.count) tracks, \(catalog.lists.count) playlists and folders") } else { print("Catalog: none yet") }
        guard missing.isEmpty else {
            print("Missing: " + missing.joined(separator: ", "))
            return 1
        }
        let own = Updates.App.here
        guard own.repository.isEmpty || Updates.shared.now.on else {
            print("Check NUReleases, version and build in Info.plist.")
            return 1
        }
        print("\(own.version), build \(own.build). " + (Updates.shared.now.on ? "Updates come from \(own.repository)" : "No update checks. NUReleases is empty."))
        print(whole ? "NU CRATE is complete" : "NU CRATE is complete without the analysis")
        return 0
    }

    @MainActor static func picture(_ lib: Library, _ root: NSView, _ window: NSWindow) throws {
        let words = CommandLine.arguments
        func pump(_ time: Double) { RunLoop.main.run(until: Date().addingTimeInterval(time)) }
        func draw(_ name: String) throws {
            window.setContentSize(NSSize(width: 1480, height: 946))
            root.layoutSubtreeIfNeeded()
            pump(0.4)
            guard let at = words.firstIndex(of: "--picture"), at + 1 < words.count, let image = root.bitmapImageRepForCachingDisplay(in: root.bounds) else { return }
            root.cacheDisplay(in: root.bounds, to: image)
            try image.representation(using: .png, properties: [:])?.write(to: URL(fileURLWithPath: words[at + 1]).appendingPathComponent(name + ".png"))
        }
        window.setContentSize(NSSize(width: 1480, height: 946))
        root.layoutSubtreeIfNeeded()
        pump(0)
        print("First window", String(format: "%.2f s", ProcessInfo.processInfo.systemUptime - began()))
        try draw("first")
        let refresh = LibraryRefresh(lib)
        lib.stick.look()
        let start = Date()
        refresh.check()
        while refresh.running || refresh.runs == 0 && refresh.outdated, Date().timeIntervalSince(start) < 900 { pump(0.05) }
        let took = Date().timeIntervalSince(start)
        pump(0.5)
        try draw("ready")
        var usage = rusage_info_v4()
        withUnsafeMutablePointer(to: &usage) { $0.withMemoryRebound(to: rusage_info_t?.self, capacity: 1) { _ = proc_pid_rusage(getpid(), RUSAGE_INFO_V4, $0) } }
        print("Library", lib.tracks.count, "tracks after", String(format: "%.2f s", took), "· state \(FirstNews.shared.phase) · memory \(usage.ri_phys_footprint >> 20) MB, peak \(usage.ri_lifetime_max_phys_footprint >> 20) MB")
    }

    private static func began() -> Double {
        var info = kinfo_proc(), size = MemoryLayout<kinfo_proc>.stride, path = [CTL_KERN, KERN_PROC, KERN_PROC_PID, getpid()]
        sysctl(&path, 4, &info, &size, nil, 0)
        let time = info.kp_proc.p_un.__p_starttime
        return ProcessInfo.processInfo.systemUptime - Date().timeIntervalSince1970 + Double(time.tv_sec) + Double(time.tv_usec) / 1e6
    }
}
