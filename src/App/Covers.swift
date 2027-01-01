import AppKit
import ImageIO
import StudioKit
import SwiftUI
import UniformTypeIdentifiers

@_silgen_name("nu_studio_covers")
private func studioCovers(_ folder: UnsafePointer<UInt8>?, _ count: Int, _ request: UnsafePointer<UInt8>?, _ length: Int, _ size: UnsafeMutablePointer<Int>) -> UnsafeMutableRawPointer?
@_silgen_name("nu_studio_cover_keep")
private func studioCoverKeep(_ folder: UnsafePointer<UInt8>?, _ count: Int, _ data: UnsafePointer<UInt8>?, _ length: Int, _ size: UnsafeMutablePointer<Int>) -> UnsafeMutableRawPointer?
@_silgen_name("nu_studio_cover_sent")
private func studioCoverSent(_ folder: UnsafePointer<UInt8>?, _ count: Int, _ request: UnsafePointer<UInt8>?, _ length: Int, _ size: UnsafeMutablePointer<Int>) -> UnsafeMutableRawPointer?
@_silgen_name("nu_studio_cover_shape")
private func studioCoverShape(_ data: UnsafePointer<UInt8>?, _ length: Int) -> UInt64
@_silgen_name("nu_studio_artwork_release")
private func studioCoverRelease(_ bytes: UnsafeMutableRawPointer, _ size: Int)

struct CoverSend: @unchecked Sendable {
    static let row = "changed covers"
    var folder = "", ids = [String](), wishes = [[String: String]](), songs = [[String: Any]]()
    var plan: [String: Any]? { songs.isEmpty ? nil : ["version": 1, "folder": folder, "songs": songs] }
}

@MainActor final class Covers {
    struct Picture: Sendable { let full, medium, small: Data }
    enum Fault: Int, Sendable {
        case missing = 1, kind, tag, denied, changed, image, disk
        case conflict = 9
        var reason: String {
            switch self {
            case .missing: "The track file was not found."
            case .kind: "NU CRATE cannot write covers into this kind of file."
            case .tag: "The metadata in the file could not be read."
            case .denied: "The file is read-only."
            case .changed: "The file is in use. Try again."
            case .image: "The picture could not be used."
            case .disk: "The disk is full or not available."
            case .conflict: "The track file or its cover changed. Choose the cover again."
            }
        }
    }
    private struct Reply: Decodable, Sendable {
        struct Failure: Decodable, Sendable { let path: String, fault: Int }
        let failed: [Failure], changed, loose: [String]
    }
    nonisolated static let side = 1280

    let folder: URL
    private let allowed: @Sendable (String) -> Bool
    private let queue = DispatchQueue(label: "local.nucrate.covers", qos: .userInitiated)
    private var pending = [String](), failures = [(String, Fault)](), task: Task<Void, Never>?
    private(set) var saved = 0
    var busy: Bool { task != nil }

    init(folder: URL = studioURL("Data/covers"), allowed: @escaping @Sendable (String) -> Bool = { _ in true }) {
        (self.folder, self.allowed) = (folder, allowed)
    }

    nonisolated private static func shape(_ data: Data) -> (width: Int, height: Int, parts: Int)? {
        let found = data.withUnsafeBytes { studioCoverShape($0.bindMemory(to: UInt8.self).baseAddress, $0.count) }
        return found == 0 ? nil : (Int(found >> 32), Int(found >> 8 & 0xFFFFFF), Int(found & 0xFF))
    }

    nonisolated private static func jpeg(_ image: CGImage, fit side: Int, quality: Double) -> Data? {
        let scale = min(1, Double(side) / Double(max(image.width, image.height)))
        let width = max(1, Int((Double(image.width) * scale).rounded())), height = max(1, Int((Double(image.height) * scale).rounded()))
        guard let space = CGColorSpace(name: CGColorSpace.sRGB),
              let context = CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0, space: space,
                                      bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue) else { return nil }
        context.interpolationQuality = .high
        context.setFillColor(CGColor(red: 0, green: 0, blue: 0, alpha: 1))
        context.fill(CGRect(x: 0, y: 0, width: width, height: height))
        context.draw(image, in: CGRect(x: 0, y: 0, width: width, height: height))
        let out = NSMutableData()
        guard let flat = context.makeImage(), let target = CGImageDestinationCreateWithData(out, UTType.jpeg.identifier as CFString, 1, nil) else { return nil }
        CGImageDestinationAddImage(target, flat, [kCGImageDestinationLossyCompressionQuality: quality,
                                                  kCGImagePropertyJFIFDictionary: [kCGImagePropertyJFIFIsProgressive: false]] as CFDictionary)
        return CGImageDestinationFinalize(target) && shape(out as Data) != nil ? out as Data : nil
    }

    nonisolated static func convert(_ data: Data) -> Picture? {
        guard let source = CGImageSourceCreateWithData(data as CFData, nil), CGImageSourceGetCount(source) > 0 else { return nil }
        let facts = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any]
        let options: [CFString: Any] = [kCGImageSourceCreateThumbnailFromImageAlways: true, kCGImageSourceCreateThumbnailWithTransform: true,
                                        kCGImageSourceThumbnailMaxPixelSize: side, kCGImageSourceShouldCacheImmediately: true]
        guard let image = CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary) else { return nil }
        let profile = facts?[kCGImagePropertyProfileName] as? String, turn = facts?[kCGImagePropertyOrientation] as? Int ?? 1
        let ready = shape(data).map { max($0.width, $0.height) <= side && $0.parts == 3 } ?? false
        let plain = ready && turn == 1 && profile?.contains("sRGB") != false && data.count < 4 << 20
        guard let full = plain ? data : jpeg(image, fit: side, quality: 0.92),
              let medium = jpeg(image, fit: 240, quality: 0.9), let small = jpeg(image, fit: 80, quality: 0.9) else { return nil }
        return Picture(full: full, medium: medium, small: small)
    }

    nonisolated static func keep(_ picture: Picture, in folder: URL) -> URL? {
        var path = folder.path, size = 0
        let raw = path.withUTF8 { at in
            picture.full.withUnsafeBytes { studioCoverKeep(at.baseAddress, at.count, $0.bindMemory(to: UInt8.self).baseAddress, $0.count, &size) }
        }
        guard let raw else { return nil }
        defer { studioCoverRelease(raw, size) }
        let name = String(decoding: UnsafeRawBufferPointer(start: raw, count: size), as: UTF8.self), stem = String(name.dropLast(4))
        do {
            for (part, data) in [("_m", picture.medium), ("_s", picture.small)] {
                let file = folder.appendingPathComponent(stem + part + ".jpg")
                if !FileManager.default.fileExists(atPath: file.path) { try data.write(to: file, options: .atomic) }
            }
        } catch { return nil }
        return folder.appendingPathComponent(name)
    }

    nonisolated static func staged(_ path: String, in room: URL) -> String? {
        let file = URL(fileURLWithPath: path), stem = file.deletingPathExtension(), home = room.appendingPathComponent(stem.lastPathComponent), disk = FileManager.default
        let full = home.appendingPathComponent("artwork.jpg")
        guard disk.fileExists(atPath: path) else { return nil }
        if disk.fileExists(atPath: full.path) { return full.path }
        do {
            try disk.createDirectory(at: home, withIntermediateDirectories: true)
            for part in ["_m", "_s"] where disk.fileExists(atPath: stem.path + part + ".jpg") {
                try disk.copyItem(atPath: stem.path + part + ".jpg", toPath: home.appendingPathComponent("artwork\(part).jpg").path)
            }
            try disk.copyItem(at: file, to: full)
        } catch { return nil }
        return full.path
    }

    @discardableResult func set(_ data: Data, for ids: [String], in lib: Library) async -> Bool {
        let folder = folder
        let made = await Task.detached(priority: .userInitiated) { Self.convert(data).map { Self.keep($0, in: folder) } }.value
        guard let kept = made else {
            lib.hint("This picture could not be read. Choose another file.")
            return false
        }
        guard let kept else {
            lib.hint("The cover could not be saved. " + Fault.disk.reason)
            return false
        }
        lib.patchInfo(ids: ids.filter { lib.tracks[$0] != nil }) { $0.artOverride = kept.path }
        return true
    }

    func follow(_ ids: [String], in lib: Library) {
        pending += ids.filter { id in !pending.contains(id) && lib.tracks[id].map { allowed($0.path) } == true }
        guard task == nil, !pending.isEmpty else { return }
        task = Task { [weak self, weak lib] in
            while let self, let lib, !self.pending.isEmpty {
                let ready = Array(self.pending.lazy.filter { !Analyses.shared.reads($0) }.prefix(20))
                if ready.isEmpty {
                    try? await Task.sleep(for: .milliseconds(400))
                    continue
                }
                self.pending.removeAll(where: ready.contains)
                self.take(await self.settle(ready.compactMap { lib.tracks[$0] }, resume: false))
            }
            self?.task = nil
            if let self, let lib { self.report(lib) }
        }
    }

    func resume(in lib: Library) {
        let songs = lib.catalog.tracks.compactMap { lib.tracks[$0.id] }.filter { $0.artOverride != nil }
        guard !songs.isEmpty || FileManager.default.fileExists(atPath: folder.appendingPathComponent("covers.json").path) else { return }
        Task { [weak lib] in
            let reply = await settle(songs, resume: true)
            guard let lib else { return }
            take(reply)
            report(lib)
            guard let reply, !reply.loose.isEmpty else { return }
            let loose = Set(reply.loose)
            follow(lib.catalog.tracks.filter { loose.contains($0.uuid) && lib.tracks[$0.id]?.artOverride == nil }.map(\.id), in: lib)
        }
    }

    private func settle(_ songs: [Song], resume: Bool) async -> Reply? {
        let home = folder.path + "/", proofs = folder.deletingLastPathComponent().appendingPathComponent("analysis/proof")
        let wishes = songs.filter { allowed($0.path) }.map { song in
            ["uuid": song.uuid, "path": song.path, "proof": proofs.appendingPathComponent(song.id + ".json").path,
             "want": song.artOverride.flatMap { $0.hasPrefix(home) ? String($0.dropFirst(home.count)) : nil } ?? ""]
        }
        guard let request = try? JSONSerialization.data(withJSONObject: ["songs": wishes, "resume": resume]) else { return nil }
        let folder = folder.path
        return await withCheckedContinuation { done in
            queue.async {
                var path = folder, size = 0
                let raw = path.withUTF8 { at in
                    request.withUnsafeBytes { studioCovers(at.baseAddress, at.count, $0.bindMemory(to: UInt8.self).baseAddress, $0.count, &size) }
                }
                guard let raw else { return done.resume(returning: nil) }
                defer { studioCoverRelease(raw, size) }
                done.resume(returning: try? JSONDecoder().decode(Reply.self, from: Data(bytes: raw, count: size)))
            }
        }
    }

    private func sent(_ request: [String: Any]) -> Any? {
        guard let request = try? JSONSerialization.data(withJSONObject: request) else { return nil }
        var path = folder.path, size = 0
        let raw = path.withUTF8 { at in
            request.withUnsafeBytes { studioCoverSent(at.baseAddress, at.count, $0.bindMemory(to: UInt8.self).baseAddress, $0.count, &size) }
        }
        guard let raw else { return nil }
        defer { studioCoverRelease(raw, size) }
        return try? JSONSerialization.jsonObject(with: Data(bytes: raw, count: size), options: .fragmentsAllowed)
    }
    func unsent(in lib: Library) -> CoverSend {
        let home = folder.path + "/", known = Set(sent(["do": "known"]) as? [String] ?? [])
        let wishes = lib.catalog.tracks.compactMap { song -> [String: String]? in
            let chosen = lib.tracks[song.id]?.artOverride
            guard chosen != nil || known.contains(song.uuid) else { return nil }
            return ["id": song.id, "uuid": song.uuid, "want": chosen.map { $0.hasPrefix(home) ? String($0.dropFirst(home.count)) : "/" } ?? ""]
        }
        guard !wishes.isEmpty, let songs = sent(["do": "plan", "songs": wishes]) as? [[String: Any]] else { return CoverSend() }
        let ids = songs.compactMap { $0["id"] as? String }, open = Set(ids)
        return CoverSend(folder: folder.path, ids: ids, wishes: wishes.filter { open.contains($0["id"]!) }, songs: songs)
    }
    func published(_ send: CoverSend, _ images: [String: String], _ turn: String) { _ = sent(["do": "sent", "songs": send.wishes, "images": images, "turn": turn]) }
    func back(_ request: [String: Any]) { _ = sent(request) }
    func unpublished() { _ = sent(["do": "restored"]) }

    private func take(_ reply: Reply?) {
        guard let reply else { return failures.append(("", .disk)) }
        saved += reply.changed.count
        failures += reply.failed.map { ($0.path, Fault(rawValue: $0.fault) ?? .disk) }
    }

    private func report(_ lib: Library) {
        guard let (path, fault) = failures.first else { return }
        let name = path.isEmpty ? "" : " in “" + URL(fileURLWithPath: path).deletingPathExtension().lastPathComponent + "”"
        let more = failures.count == 1 ? name : " in \(failures.count.formatted()) files"
        lib.hint("The cover could not be saved" + more + ". " + fault.reason)
        failures = []
    }
}

struct CoverButton<Art: View>: View {
    let lib: Library
    let song: Song
    let ids: [String]
    var lit = false
    var edge = HorizontalAlignment.leading
    @ViewBuilder let art: Art
    @State private var hover = false
    @State private var over = false

    private var name: String { ids.count == 1 ? "Change cover" : "Change cover for \(ids.count.formatted()) tracks" }
    private func choose() { TrackArt.choose(for: song, in: lib, ids: ids) }

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: 4)
        Button(action: choose) {
            art
                .overlay {
                    if hover || over || lit {
                        ZStack {
                            Color.black.opacity(0.62)
                            Image(systemName: "photo").font(Theme.text(17, .medium)).foregroundStyle(Theme.ink)
                        }
                    }
                }
                .clipShape(shape)
                .overlay(shape.strokeBorder(over ? Theme.ink : .clear, lineWidth: 1.5))
                .contentShape(shape)
        }
        .buttonStyle(.plain).onHover { hover = $0 }
        .onDrop(of: [.fileURL, .image], isTargeted: $over) { found in
            guard let found = found.first else { return false }
            let ids = ids
            Task { @MainActor in
                if let data = await Self.read(found) { await TrackArt.take(data, for: ids, in: lib) }
                else { lib.hint("This picture could not be read. Choose another file.") }
            }
            return true
        }
        .contextMenu {
            Button(name + "…", action: choose)
            let changed = ids.filter { lib.tracks[$0]?.artOverride != nil }
            if !changed.isEmpty {
                Button(ids.count == 1 ? "Restore original cover" : "Restore cover for " + trackCount(changed.count)) {
                    lib.patchInfo(ids: changed) { $0.artOverride = nil }
                }
            }
        }
        .overlay(alignment: edge == .leading ? .bottomLeading : .bottomTrailing) {
            if over || lit {
                Text("Writes to supported files").font(Theme.text(12, .medium)).foregroundStyle(Theme.ink).fixedSize()
                    .padding(.horizontal, 9).frame(height: 24)
                    .background(RoundedRectangle(cornerRadius: 6, style: .continuous).fill(.black))
                    .overlay(RoundedRectangle(cornerRadius: 6, style: .continuous).strokeBorder(StudioInk.edge))
                    .offset(y: 28).allowsHitTesting(false).accessibilityHidden(true)
            }
        }
        .zIndex(over ? 1 : 0)
        .help(name + ". Covers are saved in supported track files even when metadata writing is off.").accessibilityLabel(name).accessibilityHint("The picture is written into supported track files")
    }

    private static func read(_ found: NSItemProvider) async -> Data? {
        if found.canLoadObject(ofClass: URL.self) {
            let file: URL? = await withCheckedContinuation { done in _ = found.loadObject(ofClass: URL.self) { url, _ in done.resume(returning: url) } }
            if let file, file.isFileURL { return await Task.detached { try? Data(contentsOf: file) }.value }
        }
        return await withCheckedContinuation { done in _ = found.loadDataRepresentation(for: .image) { data, _ in done.resume(returning: data) } }
    }
}
