import AVFoundation

@_silgen_name("nu_loud_new") private func loudNew(_ rate: Double) -> OpaquePointer?
@_silgen_name("nu_loud_feed") private func loudFeed(_ meter: OpaquePointer?, _ left: UnsafePointer<Float>, _ right: UnsafePointer<Float>, _ count: Int)
@_silgen_name("nu_loud_done") private func loudDone(_ meter: OpaquePointer?, _ out: UnsafeMutablePointer<Double>) -> Bool
@_silgen_name("nu_loud_open") private func loudOpen(_ path: UnsafePointer<UInt8>?, _ length: Int)
@_silgen_name("nu_loud_key") private func loudKey(_ path: UnsafePointer<UInt8>, _ length: Int, _ size: UInt64, _ changed: Double) -> UInt64
@_silgen_name("nu_loud_find") private func loudFind(_ key: UInt64, _ out: UnsafeMutablePointer<Double>) -> Bool
@_silgen_name("nu_loud_keep") private func loudKeep(_ key: UInt64, _ level: Double, _ peak: Double)
@_silgen_name("nu_loud_gain") private func loudGain(_ level: Double, _ peak: Double, _ headroom: Double) -> Double

struct Loudness: Equatable, Sendable {
    static let key = "studio.autoGain"
    let level, peak: Double

    static var on: Bool { UserDefaults.standard.bool(forKey: key) }
    static var headroom: Double { UserDefaults.standard.object(forKey: "studio.headroom") as? Double ?? 6 }

    static func open(_ url: URL?) {
        guard let url else { return loudOpen(nil, 0) }
        var path = url.path
        path.withUTF8 { loudOpen($0.baseAddress, $0.count) }
    }
    private static func mark(_ url: URL) -> UInt64? {
        guard let stamp = try? url.resourceValues(forKeys: [.contentModificationDateKey, .fileSizeKey]),
              let size = stamp.fileSize, let changed = stamp.contentModificationDate else { return nil }
        var path = url.path
        return path.withUTF8 { $0.baseAddress.map { [count = $0.count] in loudKey($0, count, UInt64(size), changed.timeIntervalSince1970) } }
    }
    private static func read(_ body: (UnsafeMutablePointer<Double>) -> Bool) -> Loudness? {
        var pair = (0.0, 0.0)
        let found = withUnsafeMutablePointer(to: &pair) { $0.withMemoryRebound(to: Double.self, capacity: 2, body) }
        return found ? Loudness(level: pair.0, peak: pair.1) : nil
    }
    static func known(_ url: URL) -> Loudness? {
        guard let key = mark(url) else { return nil }
        return read { loudFind(key, $0) }
    }
    static let queue = DispatchQueue(label: "nu.studio.loudness", qos: .userInitiated)
    static func measure(_ url: URL) -> Loudness? {
        known(url) ?? (try? AVAudioFile(forReading: url)).flatMap { PlainSound($0)?.loudness()?.finish(url) }
    }
    func gain(headroom: Double = Loudness.headroom) -> Double { loudGain(level, peak, headroom) }

    final class Meter {
        private var meter: OpaquePointer?
        init(_ rate: Double) { meter = loudNew(rate) }
        deinit { finish() }
        func feed(_ left: UnsafePointer<Float>, _ right: UnsafePointer<Float>, _ count: Int) { loudFeed(meter, left, right, count) }
        @discardableResult func finish(_ url: URL? = nil) -> Loudness? {
            guard let meter else { return nil }
            self.meter = nil
            guard let value = Loudness.read({ loudDone(meter, $0) }) else { return nil }
            if let url, let key = Loudness.mark(url) { loudKeep(key, value.level, value.peak) }
            return value
        }
    }
}
