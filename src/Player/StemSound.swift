import Foundation

enum StemPart: Int, CaseIterable, Identifiable {
    case vocals, melody, bass, drums
    var id: Int { rawValue }
    var name: String { ["Vocals", "Inst", "Bass", "Drums"][rawValue] }
    var spoken: String { self == .melody ? "Instruments" : name }
    var inSentence: String { self == .melody ? name : name.lowercased() }
    var short: String { ["Voc", "Inst", "Bass", "Drum"][rawValue] }
    // Stable identifiers for existing keyboard and controller mappings.
    var word: String { ["vocals", "melody", "bass", "drums"][rawValue] }
}

typealias StemLevels = SIMD4<Float>

extension StemLevels {
    static let full = StemLevels(repeating:1)
}

private typealias StemSamples = UnsafeMutablePointer<Int16>

@_silgen_name("nu_stems_open") private func stemsOpen(_ reel: StudioCore)
@_silgen_name("nu_stems_fill")
private func stemsFill(_ reel: StudioCore, _ chunk: Int, _ vocals: StemSamples, _ bass: StemSamples, _ drums: StemSamples)
@_silgen_name("nu_stems_ready") private func stemsReady(_ reel: StudioCore, _ chunk: Int) -> Bool
@_silgen_name("nu_stems_evict") private func stemsEvict(_ reel: StudioCore, _ chunk: Int)
@_silgen_name("nu_stems_wake") private func stemsWake(_ reel: StudioCore, _ chunk: Int)
@_silgen_name("nu_stems_copy") private func stemsCopy(_ from: StudioCore, _ to: StudioCore, _ chunk: Int) -> Bool
@_silgen_name("nu_stems_bend")
private func stemsBend(_ reel: StudioCore, _ start: Int, _ count: Int, _ levels: UnsafePointer<Float>, _ left: StudioSamples, _ right: StudioSamples)
@_silgen_name("nu_rack_room") private func rackRoom() -> StudioCore

@_silgen_name("nu_book_open") private func bookOpen(_ path: UnsafePointer<UInt8>?, _ length: Int) -> OpaquePointer?
@_silgen_name("nu_book_close") private func bookClose(_ book: OpaquePointer)
@_silgen_name("nu_book_size") private func bookSize(_ book: OpaquePointer, _ rate: UnsafeMutablePointer<Double>) -> Int
@_silgen_name("nu_book_refresh") private func bookRefresh(_ book: OpaquePointer) -> Int
@_silgen_name("nu_book_has") private func bookHas(_ book: OpaquePointer, _ chunk: Int) -> Bool
@_silgen_name("nu_book_load")
private func bookLoad(_ book: OpaquePointer, _ chunk: Int, _ vocals: StemSamples, _ bass: StemSamples, _ drums: StemSamples) -> Bool
@_silgen_name("nu_book_wave")
private func bookWave(_ book: OpaquePointer, _ pixels: UnsafeMutablePointer<UInt32>, _ raster: UnsafePointer<WaveRaster>, _ bins: UnsafePointer<UInt8>,
                      _ count: Int, _ wide: Double, _ levels: UnsafePointer<Float>, _ soft: Bool, _ gray: UInt8) -> Bool

@_silgen_name("nu_book_outline")
private func bookOutline(_ book: OpaquePointer, _ part: Int, _ bins: UnsafePointer<UInt8>, _ count: Int, _ wide: Double,
                         _ from: Double, _ step: Double, _ out: UnsafeMutablePointer<Float>, _ columns: Int) -> Bool

final class StemBook: @unchecked Sendable {
    static let chunk = 65_536
    private let core: OpaquePointer
    let path: String, frames: Int, rate: Double

    init?(_ path: String) {
        var text = path, rate = 0.0
        guard let core = text.withUTF8({ bookOpen($0.baseAddress, $0.count) }) else { return nil }
        self.core = core
        self.path = path
        frames = bookSize(core, &rate)
        self.rate = rate
    }
    deinit { bookClose(core) }

    var chunks: Int { (frames + Self.chunk - 1) / Self.chunk }
    func refresh() -> Int { bookRefresh(core) }
    func has(_ chunk: Int) -> Bool { bookHas(core, chunk) }
    func has(_ seconds: Double, _ long: Double) -> Bool {
        let last = chunks - 1, spot = { (t: Double) in min(last, max(0, Int(t * self.rate) / Self.chunk)) }
        return (spot(seconds)...spot(seconds + long)).allSatisfy(has)
    }
    fileprivate func load(_ chunk: Int, _ out: StemSamples) -> Bool {
        let size = Self.chunk * 2
        return bookLoad(core, chunk, out, out + size, out + 2 * size)
    }
    func outline(_ part: StemPart, _ bands: WaveBands, from: Double, step: Double, columns: Int) -> [Float]? {
        guard let level = bands.levels.last(where:{ $0.rate * step >= 2 }) ?? bands.levels.first, level.count > 0 else { return nil }
        var out = [Float](repeating:0, count:columns)
        let done = bands.data.withUnsafeBytes {
            bookOutline(core, part.rawValue, $0.bindMemory(to:UInt8.self).baseAddress! + level.start, level.count, rate / level.rate, from * level.rate, step * level.rate, &out, columns)
        }
        return done ? out : nil
    }
    func paint(_ pixels: UnsafeMutablePointer<UInt32>, _ raster: inout WaveRaster, _ bins: UnsafePointer<UInt8>, _ count: Int,
               wide: Double, soft: Bool, _ levels: StemLevels) -> Bool {
        withUnsafeBytes(of:levels) {
            bookWave(core, pixels, &raster, bins, count, wide, $0.bindMemory(to:Float.self).baseAddress!, soft, StemLook.ghost)
        }
    }
}

struct StemLook {
    let book: StemBook
    let levels: StemLevels
    static let ghost: UInt8 = 58
}

final class StemReel: @unchecked Sendable {
    private static let ahead = 24, behind = 6
    let book: StemBook
    private let core: StudioCore
    private weak var owner: StudioReel?
    private let last: Int
    private let queue = DispatchQueue(label:"nu.studio.stems", qos:.userInitiated)
    private let lock = NSLock()
    private var focus = 0
    private var cues = Set<Int>()
    private var loop = 0..<0, silent = 0..<0
    private var bad = Set<Int>()
    private var closed = false
    private var room = [Int16]()
    var damaged: (() -> Void)?

    init?(_ reel: StudioReel, _ book: StemBook) {
        guard book.frames == reel.frames, book.frames > 0 else { return nil }
        self.book = book
        core = reel.core
        owner = reel
        last = book.chunks - 1
        stemsOpen(core)
    }

    private func wanted(_ chunk: Int) -> Bool {
        (focus - Self.behind...focus + Self.ahead).contains(chunk) || cues.contains(chunk) || loop.contains(chunk) || silent.contains(chunk)
    }
    func follow(_ focus: Int, _ cues: Set<Int>, _ loop: Range<Int>, _ silent: Range<Int>) {
        lock.withLock { (self.focus, self.cues, self.loop, self.silent) = (focus, cues, loop, silent) }
        work()
    }
    func work() {
        guard let owner else { return }
        queue.async { [self] in withExtendedLifetime(owner) { while let chunk = next() { fill(chunk) } } }
    }
    private func next() -> Int? {
        lock.withLock {
            guard !closed else { return nil }
            func distance(_ chunk: Int) -> Int {
                let far = chunk - focus, near = chunk - silent.lowerBound
                if silent.contains(chunk), near < 4 { return near }
                return cues.contains(chunk) && !(0...1).contains(far) ? 2 : far >= 0 ? far : 4 - 3 * far
            }
            return (0...last).filter { wanted($0) && !bad.contains($0) && !stemsReady(core, $0) && book.has($0) }.min { distance($0) < distance($1) }
        }
    }
    private func fill(_ chunk: Int) {
        if room.isEmpty { room = [Int16](repeating:0, count:StemBook.chunk * 6) }
        room.withUnsafeMutableBufferPointer { data in
            let base = data.baseAddress!, size = StemBook.chunk * 2
            guard book.load(chunk, base) else {
                lock.withLock { _ = bad.insert(chunk) }
                DispatchQueue.main.async { [weak self] in self?.damaged?() }
                return
            }
            lock.withLock {
                guard !closed, !stemsReady(core, chunk) else { return }
                stemsFill(core, chunk, base, base + size, base + 2 * size)
            }
        }
    }
    func require(_ chunks: [Int]) {
        guard chunks.contains(where:{ !ready($0) && book.has($0) }) else { return chunks.forEach { stemsWake(core, $0) } }
        queue.sync { for chunk in chunks where !ready(chunk) && book.has(chunk) && !bad.contains(chunk) { fill(chunk) } }
    }
    func ready(_ chunk: Int) -> Bool { stemsReady(core, chunk) }
    func ready(at seconds: Double) -> Bool { ready(min(last, max(0, Int(seconds * book.rate) / StemBook.chunk))) }
    func trim() {
        lock.withLock {
            for chunk in 0...last where !wanted(chunk) && stemsReady(core, chunk) { stemsEvict(core, chunk) }
            for chunk in max(0, focus)...min(last, focus + 3) where stemsReady(core, chunk) { stemsWake(core, chunk) }
            for chunk in silent.prefix(4) where stemsReady(core, chunk) { stemsWake(core, chunk) }
        }
    }
    func again() {
        lock.withLock { bad.removeAll() }
        work()
    }
    func copy(from other: StemReel) {
        guard book.path == other.book.path else { return }
        lock.withLock { for chunk in 0...last where !stemsReady(core, chunk) { _ = stemsCopy(other.core, core, chunk) } }
    }
    func close() {
        lock.withLock { closed = true }
    }
    func empty() {
        lock.withLock {
            closed = true
            for chunk in 0...last where stemsReady(core, chunk) { stemsEvict(core, chunk) }
        }
    }
    func bend(_ start: Int, _ levels: StemLevels, _ left: inout [Float], _ right: inout [Float]) {
        withUnsafeBytes(of:levels) { stemsBend(core, start, left.count, $0.bindMemory(to:Float.self).baseAddress!, &left, &right) }
    }
}

extension StudioTransport {
    func setPart(_ part: Int, _ gain: Double, quick: Bool) { StudioRack.shared.send(slot, .part, gain, Double(part), quick ? 1 : 0) }
    func setPartEffect(_ mask: UInt8) { StudioRack.shared.sendParts(slot, mask) }
}

extension StudioRack {
    private static var rooms = Set<Int>()
    func sendParts(_ slot: Int, _ mask: UInt8) {
        var room: StudioCore?
        if mask != 0, Self.rooms.insert(slot).inserted { room = rackRoom() }
        send(slot, .partEffect, Double(mask), room:room)
    }
}
