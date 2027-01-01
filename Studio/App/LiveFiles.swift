import AppKit

private typealias Heard = @convention(c) (UnsafeMutableRawPointer?, UInt32, UnsafePointer<UInt8>?, Int) -> Void
@_silgen_name("nu_watch_start")
private func watchStart(_ songs: UnsafePointer<UInt8>?, _ count: Int, _ folders: UnsafePointer<UInt8>?, _ size: Int, _ latency: Double,
                        _ heard: Heard, _ context: UnsafeMutableRawPointer?) -> OpaquePointer?
@_silgen_name("nu_watch_stop")
private func watchStop(_ watch: OpaquePointer)

/// Shows new covers as soon as a song file changes on disk, and passes on edits made in Rekordbox.
@MainActor final class LiveFiles {
    private final class Ear: @unchecked Sendable {
        weak var owner: LiveFiles?
        init(_ owner: LiveFiles) { self.owner = owner }
    }
    private struct Handle: @unchecked Sendable { let watch: OpaquePointer?, ear: Unmanaged<Ear> }
    private weak var lib: Library?
    private let library: URL
    private let stirred: () -> Void
    private var paths = [String]()
    private var handle: Handle?
    private let queue = DispatchQueue(label: "local.nucrate.live", qos: .utility)
    private(set) var renewed = 0

    init(_ lib: Library, library: URL = LibraryRefresh.home, stirred: @escaping () -> Void) {
        self.lib = lib
        self.library = library
        self.stirred = stirred
    }

    /// Call again when the library has new songs.
    func follow() {
        guard let lib else { return }
        let next = lib.catalog.tracks.map(\.path)
        guard handle == nil || next != paths else { return }
        paths = next
        let old = handle, ear = Unmanaged.passRetained(Ear(self)), folder = library.path
        handle = Handle(watch: nil, ear: ear)
        queue.async { [weak self] in
            Self.end(old)
            var songs = next.joined(separator: "\0"), folders = folder
            let watch = songs.withUTF8 { a in
                folders.withUTF8 { b in
                    watchStart(a.baseAddress, a.count, b.baseAddress, b.count, 0.3, { context, kind, bytes, count in
                        guard let context else { return }
                        let ear = Unmanaged<Ear>.fromOpaque(context).takeUnretainedValue()
                        let found = String(decoding: UnsafeBufferPointer(start: bytes, count: count), as: UTF8.self).split(separator: "\0").map(String.init)
                        DispatchQueue.main.async { MainActor.assumeIsolated { ear.owner?.heard(kind, found) } }
                    }, ear.toOpaque())
                }
            }
            let made = Handle(watch: watch, ear: ear)
            DispatchQueue.main.async {
                MainActor.assumeIsolated {
                    if let self, self.handle?.ear.toOpaque() == ear.toOpaque() { self.handle = made } else { DispatchQueue.global(qos: .utility).async { Self.end(made) } }
                }
            }
        }
    }

    nonisolated private static func end(_ handle: Handle?) {
        guard let handle, let watch = handle.watch else { return }
        watchStop(watch)
        handle.ear.release()
    }

    private func heard(_ kind: UInt32, _ found: [String]) {
        guard let lib else { return }
        switch kind {
        case 3: stirred()
        case 2:
            let files = Set(found), songs = Set(lib.tracks.values.lazy.filter { $0.artOverride.map(files.contains) == true }.map(\.path))
            guard !songs.isEmpty else { return }
            renewed += songs.count
            Task { await TrackArt.renew(songs, pictures: found) }
        default:
            renewed += found.count
            Task { await TrackArt.renew(Set(found)) }
        }
    }
}
