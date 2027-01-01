import AppKit
import AVFoundation
import StudioKit
import SwiftUI

@main struct FileTagging {
    @MainActor static func main() async throws {
        setvbuf(stdout, nil, _IOLBF, 0)
        let app = NSApplication.shared
        app.setActivationPolicy(.prohibited)
        app.appearance = NSAppearance(named: .darkAqua)
        precondition(CommandLine.arguments.contains("--preview"))
        let domain = ProcessInfo.processInfo.processName, saved = UserDefaults.standard
        saved.removePersistentDomain(forName: domain)
        defer { saved.removePersistentDomain(forName: domain) }
        try Edition.prepare(making: false)
        Theme.registerFonts([studioURL("../Resources/NUS.woff2")])
        let out = CommandLine.arguments.last!, box = try Fixture(8), disk = FileManager.default
        let home = box.folder.path + "/"
        let kinds: [(String, [String: Any])] = [
            ("aiff", [AVFormatIDKey: kAudioFormatLinearPCM, AVLinearPCMBitDepthKey: 16, AVLinearPCMIsBigEndianKey: true, AVLinearPCMIsFloatKey: false]),
            ("wav", [AVFormatIDKey: kAudioFormatLinearPCM, AVLinearPCMBitDepthKey: 24, AVLinearPCMIsBigEndianKey: false, AVLinearPCMIsFloatKey: false]),
            ("m4a", [AVFormatIDKey: kAudioFormatMPEG4AAC, AVEncoderBitRateKey: 128_000]),
            ("flac", [AVFormatIDKey: kAudioFormatFLAC, AVLinearPCMBitDepthKey: 16]),
        ]
        for (kind, settings) in kinds {
            let format = AVAudioFormat(standardFormatWithSampleRate: 44_100, channels: 2)!
            let file = try AVAudioFile(forWriting: box.folder.appendingPathComponent("song.\(kind)"), settings: settings.merging([AVSampleRateKey: 44_100, AVNumberOfChannelsKey: 2]) { $1 })
            let block = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: 44_100)!
            block.frameLength = 44_100
            for n in 0..<20 {
                for i in 0..<44_100 { for c in 0...1 { block.floatChannelData![c][i] = 0.4 * sin(Float(i) * Float(220 + n * 10) * 2 * .pi / 44_100) } }
                try file.write(from: block)
            }
        }
        func give(_ id: String, _ kind: String) throws -> String {
            let path = box.folder.appendingPathComponent("\(id).\(kind)")
            try? disk.removeItem(at: path)
            try disk.copyItem(at: box.folder.appendingPathComponent("song.\(kind)"), to: path)
            return path.path
        }
        for (n, track) in box.tracks.enumerated() {
            let id = track["id"] as! String
            box.change(id, ["path": try give(id, kinds[n % 4].0)])
        }
        box.change("1007", ["genre": "TECHNO"])
        try box.write()
        let known = box.tracks[0]["path"] as! String
        var info = stat()
        precondition(stat(known, &info) == 0)
        let stamp = [Int64(info.st_dev), Int64(info.st_ino), Int64(info.st_size), Int64(info.st_mtimespec.tv_sec) * 1_000_000_000 + Int64(info.st_mtimespec.tv_nsec),
                     Int64(info.st_ctimespec.tv_sec) * 1_000_000_000 + Int64(info.st_ctimespec.tv_nsec)]
        try JSONSerialization.data(withJSONObject: ["version": 1, "tracks": ["1000": ["uuid": "u1000", "path": known, "stamp": stamp, "revision": "s1", "intervals": [[1000, 2000]]] as [String: Any]]] as [String: Any],
                                   options: .withoutEscapingSlashes).write(to: box.folder.appendingPathComponent("intervals.json"))
        let lib = try box.library()
        let files = FileTags(folder: box.folder.appendingPathComponent("filetags"), allowed: { $0.hasPrefix(home) })
        lib.files = files
        func bytes(_ id: String, _ from: Library? = nil) -> Data { (try? Data(contentsOf: URL(fileURLWithPath: (from ?? lib).tracks[id]!.path))) ?? Data() }
        func done(_ files: FileTags) async { while files.busy { try? await Task.sleep(for: .milliseconds(5)) } }
        func shown(_ id: String) async -> [String: String] {
            let items = (try? await AVURLAsset(url: URL(fileURLWithPath: lib.tracks[id]!.path)).load(.metadata)) ?? []
            var found = [String: String]()
            for item in items { if let key = item.commonKey?.rawValue ?? (item.key as? String), let value = try? await item.load(.stringValue) { found[key] = value } }
            return found
        }
        func sound(_ path: String) -> [Float] {
            guard let file = try? AVAudioFile(forReading: URL(fileURLWithPath: path)), let block = AVAudioPCMBuffer(pcmFormat: file.processingFormat, frameCapacity: AVAudioFrameCount(file.length)) else { return [] }
            try? file.read(into: block)
            return Array(UnsafeBufferPointer(start: block.floatChannelData![0], count: Int(block.frameLength)))
        }
        func alike(_ a: [Float], _ b: [Float], _ kind: String) -> Bool {
            !a.isEmpty && (a == b || kind == "m4a" && a.count == b.count && zip(a, b).allSatisfy { abs($0 - $1) < 0.000_002 })
        }

        for (n, (kind, _)) in kinds.enumerated() {
            let id = "\(1000 + n)", first = bytes(id), heard = sound(lib.tracks[id]!.path)
            lib.patchInfo(id: id) { $0.title = "Nordlys – Ærlig 夜"; $0.artist = "Made Up"; $0.genre = "DNB"; $0.key = "4A"; $0.released = "2026-05-08"; $0.comment = "peak time" }
            await done(files)
            let now = bytes(id), tags = await shown(id)
            box.check("\(kind) gets the edit", now != first && now.count > 0 && lib.message.isEmpty, lib.message)
            if kind != "flac" && kind != "wav" { box.check("\(kind) shows it in macOS", tags["title"] == "Nordlys – Ærlig 夜" && tags["artist"] == "Made Up", "\(tags)") }
            box.check("\(kind) sounds the same", alike(sound(lib.tracks[id]!.path), heard, kind))
            lib.undoBrowserEdit()
            await done(files)
            box.check("\(kind) is back byte for byte after undo", bytes(id) == first && lib.tracks[id]!.title == "Track \(n)")
        }
        box.check("eight writes counted", files.written == 8, "\(files.written)")
        box.check("nothing waits", files.waiting == 0 && files.job == nil)
        func voices() -> Bool { lib.evidence.intervals(id: "1000", uuid: "u1000", path: known) != nil }
        _ = Loudness.measure(URL(fileURLWithPath: known))
        let loud = Loudness.known(URL(fileURLWithPath: known))
        func heard() -> String { "voices \(voices()), loudness \(Loudness.known(URL(fileURLWithPath: known)).map { "\($0.level)" } ?? "none") for \(loud.map { "\($0.level)" } ?? "none")" }
        lib.patchInfo(id: "1000") { $0.title = "Another date" }
        await done(files)
        for _ in 0..<100 where !voices() { try? await Task.sleep(for: .milliseconds(10)) }
        box.check("voices and loudness follow the file", voices() && loud != nil && Loudness.known(URL(fileURLWithPath: known)) == loud, heard())
        lib.undoBrowserEdit()
        await done(files)
        for _ in 0..<100 where !voices() { try? await Task.sleep(for: .milliseconds(10)) }
        box.check("and follow it back", voices() && Loudness.known(URL(fileURLWithPath: known)) == loud, heard())
        let one = "1000", two = "1001", three = "1002", four = "1003"

        let plain = bytes(one)
        for n in 1...6 { lib.patchInfo(id: one) { $0.title = "Fast \(n)" } }
        lib.undoBrowserEdit()
        await done(files)
        box.check("quick edits end with the last one", (await shown(one))["title"] == "Fast 5")
        for _ in 0..<5 { lib.undoBrowserEdit() }
        await done(files)
        box.check("and all of them go back", bytes(one) == plain)
        lib.patchInfo(id: one) { $0.rating = 4; $0.color = 3 }
        await done(files)
        box.check("rating and color stay out of the file", bytes(one) == plain && !files.busy)

        saved.set(false, forKey: FileTags.key)
        lib.patchInfo(id: one) { $0.title = "Only here" }
        await done(files)
        box.check("with the setting off the file stays", bytes(one) == plain && !files.busy)
        saved.set(true, forKey: FileTags.key)
        lib.patchInfo(id: two) { $0.artist = "Someone" }
        await done(files)
        box.check("an edit from before is not written later", bytes(one) == plain)
        saved.set(false, forKey: FileTags.notes)
        let keyless = bytes(two)
        lib.patchInfo(id: two) { $0.key = "9A" }
        await done(files)
        box.check("the key stays out with its setting off", bytes(two) == keyless)
        lib.patchInfo(id: two) { $0.key = "10A"; $0.title = "With key" }
        await done(files)
        box.check("but the title goes in", bytes(two) != keyless && String(decoding: bytes(two), as: UTF8.self).contains("With key") && bytes(two).range(of: Data("TKEY".utf8)) == nil)
        lib.undoBrowserEdit()
        await done(files)
        box.check("and undo is still exact", bytes(two) == keyless)
        saved.removeObject(forKey: FileTags.notes)

        files.write([one], in: lib)
        await done(files)
        box.check("write by hand", (await shown(one))["title"] == "Only here" && lib.message == "Metadata written to 1 file.", lib.message)
        let full = bytes(one), depth = lib.undoDepth
        files.write([one], in: lib)
        await done(files)
        box.check("a second time changes nothing", bytes(one) == full && lib.message == "The files already have this metadata." && lib.undoDepth == depth, "\(lib.message) \(lib.undoDepth) \(depth)")
        lib.undoBrowserEdit()
        await done(files)
        box.check("undo takes it out of the file only", bytes(one) == plain && lib.tracks[one]!.title == "Only here" && lib.message == "The earlier metadata is back in 1 file.", lib.message)

        let other = try box.library(), outside = FileTags(folder: box.folder.appendingPathComponent("elsewhere"), allowed: { $0.hasPrefix(home) })
        other.files = outside
        other.patchInfo(id: three) { $0.title = "From another program"; $0.genre = "techno"; $0.key = "2B"; $0.comment = "new" }
        await done(outside)
        let changed = bytes(three)
        files.reload([three], in: lib)
        await done(files)
        let read = lib.tracks[three]!
        box.check("reload brings the tags in", read.title == "From another program" && read.genre == "TECHNO" && read.key == "2B" && read.comment == "new" && read.artist == "Artist 2", "\(read.title) \(read.genre) \(read.key) \(lib.message)")
        box.check("reload leaves the file", bytes(three) == changed && lib.message == "Metadata reloaded for 1 track.", lib.message)
        lib.undoBrowserEdit()
        await done(files)
        box.check("undo of a reload leaves the file too", bytes(three) == changed && lib.tracks[three]!.title == "Track 2")
        files.reload([three], in: lib); await done(files)
        files.reload([three], in: lib); await done(files)
        box.check("nothing new to read", lib.message == "The track already has the metadata of its file.", lib.message)
        saved.set(false, forKey: FileTags.key)
        lib.patchInfo(id: three) { $0.title = "Library title"; $0.comment = "Local" }
        files.reload([three], in: lib)
        lib.patchInfo(id: three) { $0.title = "Newer title" }
        await done(files)
        box.check("reload keeps newer edits and takes unrelated fields", lib.tracks[three]?.title == "Newer title" && lib.tracks[three]?.comment == "new" && lib.message.contains("newer"), lib.message)
        lib.patchInfo(id: three) { $0.title = "Before reload" }
        saved.set(true, forKey: FileTags.key)
        let thirdPath = lib.tracks[three]!.path
        try disk.setAttributes([.posixPermissions: 0o444], ofItemAtPath: thirdPath)
        lib.patchInfo(id: three) { $0.artist = "Pending artist"; $0.title = "Superseded title" }
        await done(files)
        files.reload([three], in: lib)
        await done(files)
        box.check("reload leaves unrelated writes pending", lib.tracks[three]?.title == "From another program" && files.waiting == 1)
        try disk.setAttributes([.posixPermissions: 0o644], ofItemAtPath: thirdPath)
        files.again(in: lib)
        await done(files)
        box.check("the pending artist still reaches the file", (await shown(three))["artist"] == "Pending artist")
        let moved = try box.library()
        moved.patchInfo(id: three) { $0.title = "Local title" }
        files.reload([three], in: moved)
        box.change(three, ["path": known])
        var update = try LibraryUpdate(LibrarySource.read(box.bytes())!, moved.history)
        update.compare(moved.tracks)
        precondition(moved.adopt(update))
        let replacement = moved.tracks[three]
        box.change(three, ["path": thirdPath])
        await done(files)
        box.check("a changed path rejects the entire stale read", replacement?.path == known && moved.tracks[three] == replacement, moved.message)

        let locked = lib.tracks[four]!.path, original = bytes(four)
        try disk.setAttributes([.posixPermissions: 0o444], ofItemAtPath: locked)
        lib.patchInfo(id: four) { $0.title = "Waits" }
        await done(files)
        box.check("a read-only file is named", lib.message == "The metadata could not be saved in “1003”. The file is read-only." && files.waiting == 1, lib.message)
        box.check("the edit stays in the app", lib.tracks[four]!.title == "Waits" && bytes(four) == original)
        lib.files = files
        let panel = StudioSheet(lib: lib, panel: .settings).environmentObject(StudioTiming())
        let page = Stand(panel, NSHostingView(rootView: panel).fittingSize)
        page.open(.data, wait: 0.6)
        page.shot(out, "settings")
        page.expect("the page is whole", page.cut().isEmpty, page.cut().joined(separator: ", "))
        page.expect("the setting is there", page.find("Write edits into the files") != nil && page.find("Write the key too") != nil)
        page.press("Try again", wait: 0.5)
        await done(files)
        box.check("a failed second try says so", lib.message.hasSuffix("The file is read-only.") && files.waiting == 1, lib.message)
        saved.set(false, forKey: FileTags.key)
        lib.patchInfo(id: four) { $0.comment = "Private note" }
        files.again(in: lib)
        box.check("try again waits while file writing is off", !files.busy && files.waiting == 1)
        await done(files)
        try disk.setAttributes([.posixPermissions: 0o644], ofItemAtPath: locked)
        saved.set(true, forKey: FileTags.key)

        let later = try box.library(), next = FileTags(folder: files.folder, allowed: { $0.hasPrefix(home) })
        later.files = next
        next.resume(in: later)
        for _ in 0..<400 where bytes(four) == original { try? await Task.sleep(for: .milliseconds(10)) }
        await done(next)
        box.check("it is written at the next start", (await shown(four))["title"] == "Waits" || String(decoding: bytes(four), as: UTF8.self).contains("Waits"))
        box.check("the pending write excludes the private comment after restart", later.tracks[four]?.comment == "Private note" && !bytes(four).contains(Data("Private note".utf8)))
        box.check("and no longer waits", next.waiting == 0, "\(next.waiting)")
        files.again(in: lib); await done(files)
        page.press("Audio", wait: 0.3); page.open(.data, wait: 0.4)
        page.expect("the row is gone", files.waiting == 0 && page.find("Try again") == nil, "\(files.waiting)")

        let gone = lib.tracks[two]!.path
        try disk.moveItem(atPath: gone, toPath: gone + ".away")
        lib.patchInfo(id: two) { $0.title = "Missing" }
        await done(files)
        box.check("a missing file is named", lib.message == "The metadata could not be saved in “1001”. The track file was not found.", lib.message)
        saved.set(false, forKey: FileTags.key)
        lib.patchInfo(id: two) { $0.comment = "Private words" }
        saved.set(true, forKey: FileTags.key)
        lib.patchInfo(id: two) { $0.artist = "Another artist" }
        await done(files)
        try disk.moveItem(atPath: gone + ".away", toPath: gone)
        files.again(in: lib)
        await done(files)
        box.check("and written when it is back", String(decoding: bytes(two), as: UTF8.self).contains("Missing") && files.waiting == 0)
        box.check("only enabled edits merge on retry", bytes(two).contains(Data("Another artist".utf8)) && !bytes(two).contains(Data("Private words".utf8)))
        let prior = bytes(two)
        lib.patchInfo(id: two) { $0.title = "In queue" }
        saved.set(false, forKey: FileTags.key)
        lib.patchInfo(id: two) { $0.title = "Private title" }
        await done(files)
        box.check("queued writes stop when writing is switched off", bytes(two) == prior)
        saved.set(true, forKey: FileTags.key)
        files.again(in: lib)
        await done(files)
        box.check("a conflicting title waits for review", bytes(two) == prior && files.waiting == 1)
        lib.patchInfo(id: two) { $0.title = "Approved title" }
        await done(files)
        box.check("an enabled edit resolves that conflict", bytes(two).contains(Data("Approved title".utf8)) && files.waiting == 0)

        for id in ["1004", "1005", "1006", "1007"] {
            let path = lib.tracks[id]!.path, open = try AVAudioFile(forReading: URL(fileURLWithPath: path)), heard = sound(path)
            let reel = try StudioReel(open)
            let part = AVAudioPCMBuffer(pcmFormat: open.processingFormat, frameCapacity: 30_000)!
            var joined = [Float]()
            open.framePosition = 0
            for n in 0..<40 {
                if n % 4 == 1 { lib.patchInfo(id: id) { $0.title = String(repeating: "Long title \(n) ", count: 40 * n) } }
                try open.read(into: part, frameCount: 30_000)
                joined += UnsafeBufferPointer(start: part.floatChannelData![0], count: Int(part.frameLength))
                if n % 4 == 3 { await done(files) }
                if joined.count >= heard.count { break }
            }
            reel.require(15)
            box.check("a \(URL(fileURLWithPath: path).pathExtension) on a deck reads on while its file changes", alike(joined, heard, URL(fileURLWithPath: path).pathExtension) && reel.trim(12), "\(joined.count) \(heard.count)")
            await done(files)
        }

        let many = try Fixture(0)
        many.tracks = try (0..<360).map { n in
            var track = many.track("\(3000 + n)", n)
            let path = many.folder.appendingPathComponent("\(3000 + n).\(kinds[n % 4].0)")
            try disk.copyItem(at: box.folder.appendingPathComponent("song.\(kinds[n % 4].0)"), to: path)
            track["path"] = path.path
            return track
        }
        many.lists = [many.shelf("10", "all of them", many.tracks.map { $0["id"] as! String })]
        try many.write()
        let crowd = try many.library(), ids = crowd.catalog.tracks.map(\.id), work = FileTags(folder: many.folder.appendingPathComponent("filetags"), allowed: { $0.hasPrefix(many.folder.path) })
        crowd.files = work
        crowd.choose("all")
        func all() -> [Data] { ids.map { bytes($0, crowd) } }
        let before = all(), window = Stand(StudioHome(lib: crowd), NSSize(width: 1500, height: 900))
        var start = Date()
        crowd.patchInfo(ids: ids) { $0.genre = "TECHNO"; $0.comment = "set of the night" }
        box.check("the app answers at once", Date().timeIntervalSince(start) < 0.25, "\(Date().timeIntervalSince(start))")
        while (work.job?.done ?? 0) < 40 { window.pump(0.01); try? await Task.sleep(for: .milliseconds(1)) }
        window.shot(out, "progress")
        box.check("the header shows the work", window.find("Writing metadata") != nil, "\(String(describing: work.job))")
        window.press("Stop writing metadata", wait: 0.05)
        await done(work)
        let half = all(), wrote = zip(before, half).filter { $0 != $1 }.count
        box.check("stop leaves the rest", wrote > 30 && wrote < 360 && work.waiting == 360 - wrote, "\(wrote) \(work.waiting) \(crowd.message)")
        window.pump(0.2)
        window.shot(out, "stopped")
        let narrow = Stand(StudioHome(lib: crowd), NSSize(width: 1120, height: 760))
        work.again(in: crowd)
        start = Date()
        while (work.job?.done ?? 0) < 60 { narrow.pump(0.01); try? await Task.sleep(for: .milliseconds(1)) }
        narrow.shot(out, "narrow")
        await done(work)
        print("     \(360 - wrote) files in \(String(format: "%.2f", Date().timeIntervalSince(start))) s")
        box.check("try again writes the rest", zip(before, all()).allSatisfy { $0 != $1 } && work.waiting == 0, "\(work.waiting) \(crowd.message)")
        start = Date()
        crowd.undoBrowserEdit()
        await done(work)
        print("     360 undone in \(String(format: "%.2f", Date().timeIntervalSince(start))) s")
        box.check("one undo brings every file back", all() == before)
        work.write(ids, in: crowd)
        while (work.job?.done ?? 0) < 60 { try? await Task.sleep(for: .milliseconds(1)) }
        crowd.undoBrowserEdit()
        await done(work)
        box.check("undo in the middle of a write by hand", all() == before && work.job == nil && crowd.message.hasPrefix("The earlier metadata is back in "), crowd.message)
        work.reload(ids, in: crowd)
        await done(work)
        box.check("several hundred read", crowd.message == "The tracks already have the metadata of their files.", crowd.message)
        box.check("no spare is left", try disk.contentsOfDirectory(atPath: many.folder.path).allSatisfy { !$0.hasPrefix(".nu-crate") })
        let menu = TrackMenu(lib: crowd, song: crowd.tracks[ids[0]]!, ids: Array(ids.prefix(3))).build().items.map(\.title)
        box.check("the menu has both", menu.contains("Write metadata for 3 tracks") && menu.contains("Reload metadata for 3 tracks"), "\(menu)")
        let single = TrackMenu(lib: crowd, song: crowd.tracks[ids[0]]!, ids: [ids[0]]).build().items.map(\.title)
        box.check("one track too", single.contains("Write metadata to file") && single.contains("Reload metadata from file"), "\(single)")
        try? disk.removeItem(at: many.folder)
        box.check("the settings page passed", page.failed == 0 && window.failed == 0)
        box.finish()
    }
}
