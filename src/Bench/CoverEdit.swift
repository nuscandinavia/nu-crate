import AppKit
import ImageIO
import StudioKit
import SwiftUI
import UniformTypeIdentifiers

@main struct CoverEdit {
    @MainActor static func main() async throws {
        setvbuf(stdout, nil, _IOLBF, 0)
        let app = NSApplication.shared
        app.setActivationPolicy(.prohibited)
        app.appearance = NSAppearance(named: .darkAqua)
        precondition(CommandLine.arguments.contains("--preview"))
        Theme.registerFonts([studioURL("../Resources/NUS.woff2")])
        let out = CommandLine.arguments.last!, box = try Fixture(8)
        let home = box.folder.path + "/"

        func picture(_ width: Int, _ height: Int, _ hue: CGFloat, clear: Bool = false, space: CFString = CGColorSpace.sRGB) -> CGImage {
            let context = CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0, space: CGColorSpace(name: space)!,
                                    bitmapInfo: clear ? CGImageAlphaInfo.premultipliedLast.rawValue : CGImageAlphaInfo.noneSkipLast.rawValue)!
            if !clear { context.setFillColor(NSColor(hue: hue, saturation: 0.7, brightness: 0.75, alpha: 1).cgColor); context.fill(CGRect(x: 0, y: 0, width: width, height: height)) }
            context.setFillColor(NSColor(hue: hue + 0.12, saturation: 0.5, brightness: 1, alpha: 1).cgColor)
            context.fillEllipse(in: CGRect(x: width / 5, y: height / 5, width: width * 3 / 5, height: height * 3 / 5))
            return context.makeImage()!
        }
        func encode(_ image: CGImage, _ type: UTType, _ extra: [CFString: Any] = [:]) -> Data {
            let data = NSMutableData(), target = CGImageDestinationCreateWithData(data, type.identifier as CFString, 1, nil)!
            CGImageDestinationAddImage(target, image, extra as CFDictionary)
            CGImageDestinationFinalize(target)
            return data as Data
        }
        func size(_ data: Data) -> [Int] {
            let facts = CGImageSourceCreateWithData(data as CFData, nil).flatMap { CGImageSourceCopyPropertiesAtIndex($0, 0, nil) } as? [CFString: Any]
            return [facts?[kCGImagePropertyPixelWidth], facts?[kCGImagePropertyPixelHeight]].map { $0 as? Int ?? 0 }
        }
        func marker(_ data: Data) -> UInt8 {
            let bytes = [UInt8](data)
            var at = 2
            while at + 4 < bytes.count, bytes[at] == 0xFF {
                if (0xC0...0xC3).contains(bytes[at + 1]) { return bytes[at + 1] }
                at += 2 + Int(bytes[at + 2]) << 8 + Int(bytes[at + 3])
            }
            return 0
        }
        func corner(_ data: Data) -> [Int] {
            let rep = NSBitmapImageRep(data: data)!, color = rep.colorAt(x: 1, y: 1)!.usingColorSpace(.sRGB)!
            return [color.redComponent, color.greenComponent, color.blueComponent].map { Int(($0 * 255).rounded()) }
        }

        let ready = encode(picture(600, 600, 0.55), .jpeg)
        let progressive = encode(picture(600, 600, 0.55), .jpeg, [kCGImagePropertyJFIFDictionary: [kCGImagePropertyJFIFIsProgressive: true]])
        box.check("the test has a progressive picture", marker(progressive) == 0xC2, "\(marker(progressive))")
        for (name, data, wanted) in [
            ("ready", ready, [600, 600]), ("progressive", progressive, [600, 600]),
            ("large", encode(picture(3000, 3000, 0.1), .jpeg), [1280, 1280]), ("wide", encode(picture(2560, 1280, 0.1), .png), [1280, 640]),
            ("small", encode(picture(300, 300, 0.1), .png), [300, 300]), ("clear", encode(picture(700, 700, 0.1, clear: true), .png), [700, 700]),
            ("heic", encode(picture(900, 900, 0.8), .heic), [900, 900]), ("tiff", encode(picture(900, 900, 0.8), .tiff), [900, 900]),
            ("turned", encode(picture(800, 400, 0.3), .jpeg, [kCGImagePropertyOrientation: 6]), [400, 800]),
            ("p3", encode(picture(500, 500, 0.3, space: CGColorSpace.displayP3), .jpeg), [500, 500]),
            ("gray", encode({ let c = CGContext(data: nil, width: 400, height: 400, bitsPerComponent: 8, bytesPerRow: 0, space: CGColorSpaceCreateDeviceGray(), bitmapInfo: 0)!; return c.makeImage()! }(), .jpeg), [400, 400]),
        ] as [(String, Data, [Int])] {
            guard let made = Covers.convert(data) else { box.check(name + " converts", false); continue }
            box.check(name + " is a baseline JPEG of the right size", marker(made.full) == 0xC0 && size(made.full) == wanted, "\(marker(made.full)) \(size(made.full))")
            box.check(name + " has both Rekordbox sizes", size(made.medium).max() == min(240, wanted.max()!) && size(made.small).max() == 80 && marker(made.small) == 0xC0 && marker(made.medium) == 0xC0)
            if name == "clear" { box.check("clear becomes black", corner(made.full).allSatisfy { $0 < 6 }, "\(corner(made.full))") }
            box.check(name + (name == "ready" ? " is used as it is" : " is made new"), (made.full == data) == (name == "ready"))
        }
        box.check("text is no picture", Covers.convert(Data("hello".utf8)) == nil)

        do {
            let fixture = try Fixture(5)
            defer { try? FileManager.default.removeItem(at: fixture.folder) }
            func square(_ color: NSColor) -> Data {
                let c = CGContext(data: nil, width: 60, height: 60, bitsPerComponent: 8, bytesPerRow: 0,
                                  space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
                c.setFillColor(color.cgColor)
                c.fill(CGRect(x: 0, y: 0, width: 60, height: 60))
                return encode(c.makeImage()!, .png)
            }
            for (index, color) in [(0, NSColor.blue), (2, .white), (3, .green), (4, .black)] {
                let url = fixture.folder.appendingPathComponent("art\(index).png")
                try square(color).write(to: url)
                fixture.change("100\(index)", ["artwork":url.path])
            }
            try fixture.write()
            let songs = try fixture.library()
            songs.choose("10")
            let initial = songs.entries
            songs.lead(0)
            songs.toggleSelection(5)
            func settled() async {
                for _ in 0..<500 where songs.coverOrder.percent != nil { try? await Task.sleep(for: .milliseconds(10)) }
            }
            box.check("Cover has its own sort, separate from the color tag", BrowserColumn.art.sort == "Cover" && BrowserColumn.color.sort == "Color")
            songs.arrange("Cover")
            songs.arrange("Order")
            await settled()
            box.check("leaving Cover cancels a pending sort", songs.entries == initial && songs.coverOrder.percent == nil)
            songs.arrange("Cover")
            await settled()
            func positions() -> [Int] { songs.entries.map(\.position) }
            box.check("dark to light then hue, missing last and ties stable", positions() == [4,9,2,7,3,8,0,5,1,6], "\(positions())")
            box.check("both copies stay selected", Set(songs.selection.rows) == [6,7])
            songs.arrange("Cover")
            box.check("reverse leaves missing covers last", positions() == [0,5,3,8,2,7,4,9,1,6], "\(positions())")
            try square(.black).write(to: fixture.folder.appendingPathComponent("art0.png"))
            await TrackArt.renew([songs.tracks["1000"]!.path])
            await settled()
            box.check("new cover changes the cached order", positions() == [3,8,2,7,0,4,5,9,1,6], "\(positions())")
            songs.arrange("Order")
            box.check("playlist order is unchanged", songs.entries == initial)
        }

        let lib = try box.library()
        let covers = Covers(folder: box.folder.appendingPathComponent("covers"), allowed: { $0.hasPrefix(home) })
        lib.covers = covers
        let one = "1000", two = "1001"
        func inside(_ id: String) -> Data? { CueKernel.artwork(lib.tracks[id]!.path) }
        func done() async { while covers.busy { try? await Task.sleep(for: .milliseconds(10)) } }
        let sound = { (id: String) -> Int in (try? Data(contentsOf: URL(fileURLWithPath: lib.tracks[id]!.path)))?.count ?? 0 }
        let plain = try Data(contentsOf: URL(fileURLWithPath: lib.tracks[one]!.path))
        box.check("no cover yet", inside(one) == nil)
        await covers.set(ready, for: [one], in: lib); await done()
        box.check("the file has the cover", inside(one) == ready && sound(one) > plain.count)
        box.check("the app shows it", lib.tracks[one]!.artOverride?.hasPrefix(covers.folder.path) == true)
        box.check("one entry named Cover", lib.history.last?.action == "Cover" && lib.history.count == 1)
        await covers.set(progressive, for: [one], in: lib); await done()
        let second = inside(one)
        box.check("a second cover takes its place", second != nil && second != ready && marker(second!) == 0xC0)
        let room = box.folder.appendingPathComponent("usb"), staged = Covers.staged(lib.tracks[one]!.artOverride!, in: room)
        box.check("a USB stick gets all three sizes", staged != nil && ["artwork.jpg", "artwork_m.jpg", "artwork_s.jpg"].allSatisfy {
            (try? Data(contentsOf: URL(fileURLWithPath: staged!).deletingLastPathComponent().appendingPathComponent($0))).map { $0.count > 100 } == true } && Covers.staged(lib.tracks[one]!.artOverride!, in: room) == staged)
        lib.undoBrowserEdit(); await done()
        box.check("undo brings back the first", inside(one) == ready)
        lib.undoBrowserEdit(); await done()
        box.check("undo again leaves the file as it was", try Data(contentsOf: URL(fileURLWithPath: lib.tracks[one]!.path)) == plain)
        await covers.set(ready, for: [one, two], in: lib)
        lib.undoBrowserEdit(); await done()
        box.check("a quick undo wins", inside(one) == nil && inside(two) == nil)
        await covers.set(ready, for: [one, two], in: lib); await done()
        box.check("several at once", inside(one) == ready && inside(two) == ready && lib.history.last?.action == "Cover")
        lib.patchInfo(ids: [two]) { $0.artOverride = nil }; await done()
        box.check("restore one", inside(two) == nil && inside(one) == ready)
        box.check("nothing left over", (try FileManager.default.contentsOfDirectory(atPath: box.folder.path)).filter { $0.hasPrefix(".nu") }.isEmpty)

        let locked = lib.tracks[two]!.path
        try FileManager.default.setAttributes([.posixPermissions: 0o444], ofItemAtPath: locked)
        await covers.set(ready, for: [two], in: lib); await done()
        box.check("a read-only file is named", lib.message == "The cover could not be saved in “two”. The file is read-only.", lib.message)
        box.check("and still has the cover in the app", lib.tracks[two]!.artOverride != nil && inside(two) == nil)
        try FileManager.default.setAttributes([.posixPermissions: 0o644], ofItemAtPath: locked)
        await covers.set(Data("hello".utf8), for: [two], in: lib)
        box.check("a wrong file is named", lib.message == "This picture could not be read. Choose another file.", lib.message)

        let again = try box.library(), next = Covers(folder: covers.folder, allowed: { $0.hasPrefix(home) })
        again.covers = next
        next.resume(in: again)
        for _ in 0..<200 where inside(two) == nil { try? await Task.sleep(for: .milliseconds(10)) }
        box.check("a missed cover is written at the next start", inside(two) == ready)
        try FileManager.default.setAttributes([.posixPermissions: 0o444], ofItemAtPath: locked)
        await covers.set(progressive, for: [two], in: lib); await done()
        let retry = try box.library(), retryCovers = Covers(folder: covers.folder, allowed: { $0.hasPrefix(home) })
        retry.covers = retryCovers
        retryCovers.resume(in: retry)
        for _ in 0..<200 where retry.message.isEmpty { try? await Task.sleep(for: .milliseconds(10)) }
        box.check("a failed cover replacement is reported on restart", retry.message.contains("read-only") && inside(two) == ready, retry.message)
        try FileManager.default.setAttributes([.posixPermissions: 0o644], ofItemAtPath: locked)
        retryCovers.resume(in: retry)
        for _ in 0..<200 where inside(two) == ready { try? await Task.sleep(for: .milliseconds(10)) }
        box.check("the replacement is saved once the file is writable", inside(two) == second)

        for (name, ids, width) in [("one", [one], 292.0), ("several", [one, two, "1002", "1003"], 292.0)] {
            lib.message = ""
            lib.selected = ids[0]
            let track = lib.tracks[ids[0]]!
            for hover in [false, true] {
                let view = HStack(spacing: 11) {
                    CoverButton(lib: lib, song: track, ids: ids, lit: hover) {
                        if ids.count == 1 { InspectorCover(track: track) } else { CoverGrid(songs: ids.compactMap { lib.tracks[$0] }) }
                    }
                    VStack(alignment: .leading, spacing: 3) {
                        Text(ids.count == 1 ? track.title : "\(ids.count) tracks").font(Theme.text(14, .semibold))
                        Text(ids.count == 1 ? track.artist : "Changes apply to all of them.").foregroundStyle(Theme.secondary)
                    }
                    Spacer()
                }.font(Theme.text(13)).foregroundStyle(Theme.ink).padding(14).frame(width: width, height: 124, alignment: .top).background(Theme.paper)
                let rig = Rig(view, NSSize(width: width, height: 124))
                for _ in 0..<40 { rig.settle(4); try? await Task.sleep(for: .milliseconds(10)) }
                let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: Int(width) * 3, pixelsHigh: 124 * 3, bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
                rep.size = NSSize(width: width, height: 124)
                rig.root.cacheDisplay(in: rig.root.bounds, to: rep)
                try rep.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: "\(out)-\(name)\(hover ? "-hover" : "").png"))
            }
        }
        box.finish()
    }
}
