import AVFoundation
import Combine
import Foundation

struct StudioEQ: Equatable {
    var high = 0.0, mid = 0.0, low = 0.0
    static let range = -24.0...6.0
}

enum EQMode: String, CaseIterable {
    case eq = "EQ", iso = "ISO", stems = "STEMS"
    static let key = "studio.eqMode"
    static let standard = EQMode.iso
    static var saved: Self { choices.first { $0.rawValue == UserDefaults.standard.string(forKey: key) } ?? standard }
    static var choices: [Self] { Stems.wanted ? allCases : [.eq, .iso] }
    var knobs: [String] { self == .stems ? ["Vocals", "Music", "Drums"] : ["High", "Mid", "Low"] }
    func stamp(_ knob: Double) -> String { decibels(self == .eq ? knob : isoDecibels(knob)) }
}

final class StudioReel: @unchecked Sendable {
    private static let chunk = 65_536, ahead = 64, behind = 16
    let core: StudioCore
    let frames: Int
    private let rate: Double
    private let last: Int
    private let url: URL
    private let original: stat
    private var file: AVAudioFile?
    private let readerLock = NSLock()
    private let queue = DispatchQueue(label:"nu.studio.reel", qos:.userInitiated)
    private let lock = NSLock()
    private var focus = 0
    private var handled = false
    private var turned = false
    private var cues = Set<Int>()
    private var loop = 0..<0
    private var silent = 0..<0
    private var closed = false
    private var failed = [Int:Int]()
    private var offline = false, scheduled = false
    private var delay = 0.25
    var stems: StemReel? { didSet { stems?.follow(focus, cues, loop, silent) } }

    init(_ file: AVAudioFile) throws {
        let format = file.processingFormat
        guard file.length > 0, format.channelCount <= 2, format.sampleRate > 0 else {
            throw CocoaError(.fileReadCorruptFile)
        }
        let source = file.fileFormat.streamDescription.pointee
        let short: Bool
        switch source.mFormatID {
        case kAudioFormatLinearPCM:
            short = source.mBitsPerChannel <= 16 && source.mFormatFlags & kAudioFormatFlagIsFloat == 0
        case kAudioFormatAppleLossless, kAudioFormatFLAC:
            short = source.mFormatFlags == kAppleLosslessFormatFlag_16BitSourceData
        default:
            short = false
        }
        self.file = file
        url = file.url
        var info = stat()
        guard stat(url.path, &info) == 0 else { throw CocoaError(.fileReadUnknown) }
        original = info
        frames = Int(file.length)
        rate = format.sampleRate
        last = (frames - 1) / Self.chunk
        core = reelNew(frames, rate, !short)
    }

    deinit { reelRelease(core) }

    private func index(_ seconds: Double) -> Int { min(last, max(0, Int(seconds * rate) / Self.chunk)) }
    private func wanted(_ chunk: Int) -> Bool {
        (focus - Self.behind...focus + Self.ahead).contains(chunk) || cues.contains(chunk) || loop.contains(chunk) || silent.contains(chunk)
    }

    func follow(_ seconds: Double) { change { focus = index(seconds) } }
    func follow(hand seconds: Double) {
        let now = index(seconds)
        guard !lock.withLock({ handled && focus == now }) else { return }
        change { (focus, handled) = (now, true) }
        queue.async { [self] in for chunk in max(0, now - 3)...min(last, now + 3) where reelReady(core, chunk) { reelWake(core, chunk) } }
    }
    func letGo() { lock.withLock { handled = false } }
    func turn(_ back: Bool) { if lock.withLock({ turned != back }) { change { turned = back } } }
    func pin(_ times: [Double]) { change { cues = Set(times.flatMap { [index($0), min(last, index($0) + 1)] }) } }
    func hold(_ range: Range<Double>?) {
        change { loop = range.map { index($0.lowerBound)..<index($0.upperBound) + 1 } ?? 0..<0 }
    }
    func watch(_ seconds: Double?) {
        let next = seconds.map { max(0, index($0) - 1)..<min(last, index($0) + Self.behind) + 1 } ?? 0..<0
        if lock.withLock({ silent != next }) { change { silent = next } }
    }
    func require(_ seconds: Double) {
        follow(seconds)
        for chunk in Set([index(seconds - (turned ? 0.6 : 0.2)), index(seconds + 0.5)]).sorted() {
            readerLock.withLock { read(chunk, &file) }
            reelWake(core, chunk)
        }
        stems?.require(Set([index(seconds - 0.2), index(seconds + 0.5)]).sorted())
    }
    func trim(_ seconds: Double) -> Bool {
        follow(seconds)
        stems?.trim()
        return lock.withLock {
            for chunk in 0...last where !wanted(chunk) {
                if reelReady(core, chunk) || failed.removeValue(forKey:chunk) != nil { reelEvict(core, chunk) }
            }
            let near = turned ? index(seconds - 4)...index(seconds + 0.2) : index(seconds - 0.2)...index(seconds + 4)
            for chunk in near where reelReady(core, chunk) { reelWake(core, chunk) }
            if !loop.isEmpty, reelReady(core, loop.lowerBound) { reelWake(core, loop.lowerBound) }
            for chunk in silent.prefix(4) where reelReady(core, chunk) { reelWake(core, chunk) }
            return !offline && failed.isEmpty
        }
    }
    func close() {
        lock.withLock { closed = true }
        stems?.close()
    }

    private func change(_ body: () -> Void) {
        lock.withLock(body)
        queue.async { [self] in fill() }
        stems?.follow(focus, cues, loop, silent)
    }
    private func fill(retry: Bool = false) {
        var again = Set<Int>()
        if retry {
            lock.withLock {
                scheduled = false
                offline = false
                again = Set(failed.keys)
            }
        }
        var file: AVAudioFile?
        while let chunk = next(again) {
            // An atomic tag edit leaves the loaded reader on the original audio.
            // Never open the replacement or use this shortcut for a failed read.
            if file == nil, !retry, lock.withLock({ failed.isEmpty }), replaced() {
                readerLock.withLock { read(chunk, &self.file) }
            } else {
                read(chunk, &file, retry:again.remove(chunk) != nil)
            }
        }
    }
    #if STUDIO_PLAYER_TESTS
    nonisolated(unsafe) static var stalled = false
    func holds(_ seconds: Double) -> Bool {
        let t = loop.isEmpty || index(seconds) < loop.upperBound ? index(seconds) : loop.lowerBound
        return reelReady(core, t)
    }
    func ready(_ seconds: Double) -> Bool { reelReady(core, index(seconds)) }
    #else
    private static let stalled = false
    #endif
    private func next(_ again: Set<Int>) -> Int? {
        lock.withLock {
            guard !closed, !offline, !Self.stalled else { return nil }
            func distance(_ chunk: Int) -> Int {
                let far = chunk - focus, near = chunk - silent.lowerBound
                if silent.contains(chunk), near < 4 { return near }
                if handled || turned, abs(far) <= Self.behind { return far >= 0 ? far * 2 : -far * 2 - 1 }
                if (0...1).contains(far) { return far }
                return cues.contains(chunk) ? 2 : far > 0 ? far + 1 : Self.ahead - far
            }
            return (0...last).filter { wanted($0) && !reelReady(core, $0) && (failed[$0] == nil || again.contains($0)) }.min { distance($0) < distance($1) }
        }
    }
    private func replaced() -> Bool {
        var info = stat()
        return stat(url.path, &info) == 0 && info.st_ino != original.st_ino
    }
    private func matches() -> Bool {
        var info = stat()
        return stat(url.path, &info) == 0 && info.st_ino == original.st_ino && info.st_size == original.st_size
            && info.st_mtimespec.tv_sec == original.st_mtimespec.tv_sec && info.st_mtimespec.tv_nsec == original.st_mtimespec.tv_nsec
    }
    private func read(_ chunk: Int, _ file: inout AVAudioFile?, retry: Bool = false) {
        guard !reelReady(core, chunk), lock.withLock({ !closed && !offline && (retry || failed[chunk] == nil) }) else { return }
        let start = chunk * Self.chunk, count = min(Self.chunk, frames - start)
        var left = [Float](repeating:0, count:count), right = left
        var done = 0
        autoreleasepool {
            if file == nil {
                guard matches(), let fresh = try? AVAudioFile(forReading:url),
                      fresh.length == frames, fresh.processingFormat.sampleRate == rate, matches() else { return }
                file = fresh
            }
            guard let source = file,
                  let part = AVAudioPCMBuffer(pcmFormat:source.processingFormat, frameCapacity:AVAudioFrameCount(count)),
                  let data = part.floatChannelData else { return }
            source.framePosition = AVAudioFramePosition(start)
            while done < count {
                do { try source.read(into:part, frameCount:AVAudioFrameCount(count - done)) } catch { return }
                if part.frameLength == 0 {
                    if chunk == last, done > 0 || source.fileFormat.streamDescription.pointee.mFormatID != kAudioFormatLinearPCM, matches() { done = count }
                    return
                }
                let size = Int(part.frameLength)
                left.withUnsafeMutableBufferPointer { $0.baseAddress!.advanced(by:done).update(from:data[0], count:size) }
                right.withUnsafeMutableBufferPointer {
                    $0.baseAddress!.advanced(by:done).update(from:data[Int(part.format.channelCount) - 1], count:size)
                }
                done += size
            }
        }
        let unavailable = file == nil
        if done < count { file = nil }
        lock.withLock {
            guard !closed, !reelReady(core, chunk) else { return }
            if done > (failed[chunk] ?? 0) { reelFill(core, chunk, &left, &right, done) }
            if done == count {
                failed[chunk] = nil
                if failed.isEmpty { delay = 0.25 }
                return
            }
            failed[chunk] = max(done, failed[chunk] ?? 0)
            offline = offline || unavailable
            guard !scheduled else { return }
            scheduled = true
            queue.asyncAfter(deadline:.now() + delay) { [weak self] in self?.fill(retry:true) }
            delay = min(8, delay * 2)
        }
    }
}

enum PitchEngine: Int, CaseIterable {
    case one = 1, two = 2
    static let key = "studio.pitchEngine"
    static let standard = PitchEngine.one
    static var saved: Self { Self(rawValue: UserDefaults.standard.integer(forKey: key)) ?? standard }
}

@MainActor final class StudioRack {
    static let shared = StudioRack()
    enum Order: UInt32 {
        case play, stop, seek, shift, tempo, keyLock, loop, align, mirror, trim, fader, reel, filter, key, hop, lean, pitchEngine, tone, isolate
        case grid, effect, engage, cue, phones, tag
        case active, plan
        case slip, away, back, stay
        case hold = 32, turn, release
        case reverse = 35, censor, forward
        case part = 48, partEffect
        case limiter = 64, resonance
        case preview = 72, taste, tasteLevel, hush, mic, booth, early, glue, master
        case map = 81, chase, meet, beatHop
    }
    private struct Slot {
        weak var owner: StudioTransport?
        var taken = false
        var fader = 1.0
        var cued = false
        var eq = StudioEQ()
        var metered = false
        var node: AVAudioUnitEQ?
        var meter: StudioMeter?
    }
    let core = rackNew()
    private(set) var rate = 44_100.0
    private var slots = [Slot](repeating:.init(), count:4)
    private var engine: AVAudioEngine?
    private var reroutes: NSObjectProtocol?
    private var settings: NSObjectProtocol?
    private(set) var headroom = StudioRack.savedHeadroom
    private var pitchEngine = PitchEngine.standard
    private var limiter: Bool?
    private var glue: StemGlue?
    private(set) var master = MasterLevel.standard
    private var resonance = 0.0
    private var eqMode = EQMode.standard
    private var output: AudioDeviceID?
    private var shifts = [TimeInterval]()
    private var retired: [(serial: UInt64, reel: StudioReel)] = []
    private var maps = [TempoMap?](repeating:nil, count:4), leaving: [(serial: UInt64, map: TempoMap)] = []
    private var depth = 0
    private var serial: UInt64 = 0
    private var idle: Task<Void, Never>?
    private var feeder: Timer?
    private var running: Bool { engine?.isRunning ?? false }

    private static var savedHeadroom: Double {
        let saved = UserDefaults.standard
        return MixKernel.gain(saved.object(forKey:"studio.headroom") == nil ? -6 : -saved.double(forKey:"studio.headroom"))
    }

    private init() {
        settings = NotificationCenter.default.addObserver(forName:UserDefaults.didChangeNotification, object:nil,
                                                          queue:.main) { [weak self] _ in
            MainActor.assumeIsolated { self?.refreshSettings() }
        }
        refreshSettings()
        AudioOutputs.shared.changed = { [weak self] in self?.refreshOutput() }
        AudioOutputs.shared.masterChanged = { [weak self] in
            if SongPreview.shared.song != nil { self?.reroute() }
        }
        if !AudioOutputs.shared.chosen.isEmpty { AudioOutputs.shared.watch() }
    }
    private func refreshOutput() {
        guard AudioOutputs.shared.wanted != output else { return }
        guard engine != nil else { SongPreview.shared.stop(); return }
        reroute()
    }
    var wearingHeadphones: Bool {
        guard let device = AudioOutputs.shared.playing, device.ears else { return false }
        guard let engine else { return true }
        guard engine.outputNode.auAudioUnit.deviceID == device.id else { return false }
        return AudioHardware.ears(device.id)
    }
    private func refreshSettings() {
        let selected = PitchEngine.saved
        if selected != pitchEngine {
            pitchEngine = selected
            rackWake(core, Double(selected.rawValue), true)
            // Rack-wide command. All four slots switch in the same render cycle.
            send(0, .pitchEngine, Double(selected.rawValue))
        }
        if EQMode.saved != eqMode { switchEQ(to:.saved) }
        if MasterLimiter.saved != limiter {
            limiter = MasterLimiter.saved
            send(0, .limiter, MasterLimiter.saved ? 1 : 0)
        }
        if StemGlue.saved != glue {
            let next = StemGlue.saved
            glue = next
            send(0, .glue, next.on ? 1 : 0, next.depth)
        }
        if MasterLevel.saved != master {
            master = MasterLevel.saved
            send(0, .master, MasterLevel.gain(master))
        }
        if FilterPeak.saved != resonance {
            resonance = FilterPeak.saved
            send(0, .resonance, resonance)
        }
        let next = Self.savedHeadroom
        guard next != headroom else { return }
        headroom = next
        batch { for i in slots.indices { setFader(slots[i].fader, i); setCue(slots[i].cued, i) } }
    }

    func claim() throws -> Int {
        guard let slot = slots.firstIndex(where:{ !$0.taken }) else { throw CocoaError(.featureUnsupported) }
        slots[slot].taken = true
        return slot
    }
    func own(_ slot: Int, _ owner: StudioTransport) { slots[slot].owner = owner }
    func vacate(_ slot: Int, _ reel: StudioReel?) {
        slots[slot].taken = false
        send(slot, .stop)
        retire(reel, after:send(slot, .reel))
        forget(slot)
        rest()
    }

    func batch(_ body: () -> Void) {
        depth += 1
        body()
        depth -= 1
        if depth == 0 { deliver() }
    }
    private func deliver() {
        exclusive {
            rackCommit(core)
            if !running { rackSettle(core, Self.host) }
        }
        let done = rackApplied(core)
        retired.removeAll { $0.serial <= done }
        leaving.removeAll { $0.serial <= done }
    }
    @discardableResult func send(_ slot: Int, _ order: Order, _ a: Double = 0, _ b: Double = 0, _ c: Double = 0,
                                 other: Int = 0, reel: StudioReel? = nil, room: StudioCore? = nil) -> UInt64 {
        func post() -> UInt64 { rackSend(core, UInt32(slot), order.rawValue, UInt32(other), a, b, c, reel?.core ?? room) }
        batch {
            serial = post()
            if serial == 0 { reroute(); serial = post() }
        }
        return serial
    }
    func keep(_ map: TempoMap?, _ slot: Int) {
        guard maps[slot] !== map else { return }
        let old = maps[slot]
        maps[slot] = map
        let serial = send(slot, .map, room:map?.core)
        if let old { leaving.append((serial, old)) }
    }
    func forget(_ slot: Int) {
        if let old = maps[slot] { leaving.append((serial, old)) }
        maps[slot] = nil
    }
    func retire(_ reel: StudioReel?, after serial: UInt64) {
        guard let reel else { return }
        reel.close()
        retired.append((serial, reel))
    }
    func passed(_ serial: UInt64) -> Bool { rackApplied(core) >= serial }
    func hopping(_ slot: Int) -> Bool { rackHopping(core, UInt32(slot)) }
    func handled(_ slot: Int) -> Bool { rackHand(core, UInt32(slot)) != 0 }
    func glued(_ slot: Int) -> Int? {
        let from = Int(rackGlued(core, UInt32(slot)))
        return from == 0 ? nil : from - 1
    }
    func head(_ slot: Int, _ host: UInt64, after serial: UInt64) -> Double? {
        var at = 0.0
        return rackHead(core, UInt32(slot), host, serial, &at) ? at : nil
    }

    func looping(_ slot: Int, _ host: UInt64, after serial: UInt64) -> Range<Double>? {
        var from = 0.0, to = 0.0
        return rackLooping(core, UInt32(slot), host, serial, &from, &to) ? from..<max(from, to) : nil
    }
    func under(_ slot: Int, _ host: UInt64, after serial: UInt64) -> Double? {
        var at = 0.0
        return rackUnder(core, UInt32(slot), host, serial, &at) ? at : nil
    }
    func home(_ slot: Int, _ host: UInt64, after serial: UInt64) -> Double? {
        var at = 0.0
        return rackHome(core, UInt32(slot), host, serial, &at) ? at : nil
    }

    func setFader(_ gain: Double, _ slot: Int) {
        slots[slot].fader = gain
        send(slot, .fader, gain * headroom)
    }
    func setCue(_ on: Bool, _ slot: Int) {
        slots[slot].cued = on
        send(slot, .cue, on ? headroom : 0)
    }
    func setMeter(_ on: Bool, _ slot: Int) {
        slots[slot].metered = on
        if let meter = slots[slot].meter, meter.enabled != on { meter.enabled = on }
    }
    func reading(_ slot: Int) -> MeterReading { slots[slot].meter?.snapshot ?? .init() }
    private func switchEQ(to mode: EQMode) {
        eqMode = mode
        for slot in slots.indices {
            if mode == .iso { isolate(slot) } else { equalize(slot) }
        }
        DispatchQueue.main.asyncAfter(deadline:.now() + 0.08) { [weak self] in
            guard let self, self.eqMode == mode else { return }
            for slot in self.slots.indices {
                if mode == .iso { self.equalize(slot) } else { self.isolate(slot) }
            }
        }
    }
    func setEQ(_ settings: StudioEQ, _ slot: Int) {
        slots[slot].eq = settings
        equalize(slot)
        isolate(slot)
    }
    private func isolate(_ slot: Int) {
        let settings = slots[slot].eq
        batch {
            send(slot, .tone, settings.high, settings.mid, settings.low)
            send(slot, .isolate, eqMode == .iso ? 1 : 0)
        }
    }
    private func equalize(_ slot: Int) {
        guard let bands = slots[slot].node?.bands else { return }
        let settings = eqMode == .eq ? slots[slot].eq : StudioEQ()
        for (band, value) in zip(bands, [settings.high, settings.mid, settings.low]) {
            let gain = Float(max(StudioEQ.range.lowerBound, min(StudioEQ.range.upperBound, value)))
            band.gain = gain
            band.bypass = gain == 0
        }
    }

    func prepare() throws {
        idle?.cancel()
        guard !running else { return }
        rackWake(core, Double(pitchEngine.rawValue), true)
        try exclusive {
            if engine == nil { try build() }
            try engine?.start()
        }
        feeder?.invalidate()
        let timer = Timer(timeInterval:1, repeats:true) { [weak self] _ in
            MainActor.assumeIsolated { self?.feed() }
        }
        RunLoop.main.add(timer, forMode:.common)
        feeder = timer
        for side in sides { side.engine(true) }
    }
    private func feed() {
        StayAwake.shared.look()
        if !running, held || slots.contains(where:{ $0.owner?.awake == true }) { reroute() }
        for side in sides { side.feed() }
        rackWake(core, Double(pitchEngine.rawValue), false)
        for slot in slots { slot.owner?.feed() }
        deliver()
    }
    func rest() {
        guard !slots.contains(where:{ $0.owner?.awake == true }) else { return }
        idle?.cancel()
        idle = Task { [weak self] in
            try? await Task.sleep(for:.seconds(8))
            if !Task.isCancelled { self?.sleep() }
        }
    }
    private var sides: [SideOutput] { [Headphones.shared, Booth.shared] }
    private var needed: Bool { Recorder.shared.running || SongPreview.shared.song != nil || Microphone.shared.on }
    private var held: Bool { needed || rackRinging(core) }
    private func sleep() {
        guard !held else { return rest() }
        feeder?.invalidate()
        feeder = nil
        engine?.pause()
        for side in sides { side.engine(false) }
        deliver()
    }

    private func build() throws {
        let engine = AVAudioEngine()
        #if STUDIO_PLAYER_TESTS
        let sampleRate = Self.deviceRate
        #else
        output = AudioOutputs.shared.route(engine)
        let hardware = engine.outputNode.outputFormat(forBus:0)
        guard hardware.sampleRate > 0, hardware.channelCount > 0 else { throw CocoaError(.featureUnsupported) }
        var sampleRate = hardware.sampleRate
        while sampleRate > 50_000 { sampleRate /= 2 }
        sampleRate = max(44_100, sampleRate)
        #endif
        guard let format = AVAudioFormat(standardFormatWithSampleRate:sampleRate, channels:2) else {
            throw CocoaError(.featureUnsupported)
        }
        #if STUDIO_PLAYER_TESTS
        try engine.enableManualRenderingMode(.offline, format:format, maximumFrameCount:2048)
        #endif
        for slot in slots.indices {
            let node = AVAudioUnitEQ(numberOfBands:3)
            node.bands[0].filterType = .highShelf
            node.bands[0].frequency = 4000
            node.bands[1].filterType = .parametric
            node.bands[1].frequency = 1000
            node.bands[1].bandwidth = 2
            node.bands[2].filterType = .lowShelf
            node.bands[2].frequency = 180
            let source = Self.source(core, UInt32(slot), format)
            engine.attach(source)
            engine.attach(node)
            engine.connect(source, to:node, format:format)
            engine.connect(node, to:engine.mainMixerNode, format:format)
            slots[slot].meter = try StudioMeter(node, core:core, slot:slot, sampleRate:sampleRate)
            slots[slot].node = node
            setMeter(slots[slot].metered, slot)
            setEQ(slots[slot].eq, slot)
        }
        let bus = SoundBus.source(core, format)
        engine.attach(bus)
        engine.connect(bus, to:engine.mainMixerNode, format:format)
        rackOpen(core, sampleRate)
        rate = sampleRate
        self.engine = engine
        let current = ObjectIdentifier(engine)
        reroutes = NotificationCenter.default.addObserver(forName:.AVAudioEngineConfigurationChange, object:engine,
                                                          queue:nil) { [weak self] _ in
            DispatchQueue.main.async {
                guard let self, self.engine.map(ObjectIdentifier.init) == current else { return }
                let now = ProcessInfo.processInfo.systemUptime
                self.shifts = self.shifts.filter { now - $0 < 3 } + [now]
                if self.shifts.count > 4, self.output != nil { AudioOutputs.shared.giveUp() }
                self.reroute()
            }
        }
        #if STUDIO_PLAYER_TESTS
        pump()
        #endif
    }
    nonisolated private static func source(_ core: StudioCore, _ slot: UInt32,
                                           _ format: AVAudioFormat) -> AVAudioSourceNode {
        AVAudioSourceNode(format:format) { silence, time, frames, data in
            let host = time.pointee.mFlags.contains(.hostTimeValid) ? time.pointee.mHostTime : cycle
            return withUnsafePointer(to:&data.pointee.mBuffers) { buffers in
                guard data.pointee.mNumberBuffers == 2,
                      let left = buffers[0].mData?.assumingMemoryBound(to:Float.self),
                      let right = buffers[1].mData?.assumingMemoryBound(to:Float.self) else { return kAudio_ParamError }
                if !rackRender(core, slot, host, frames, left, right) { silence.pointee = true }
                return noErr
            }
        }
    }

    private func reroute() {
        exclusive {
            engine?.stop()
            for i in slots.indices { slots[i].meter = nil; slots[i].node = nil }
            engine = nil
        }
        reroutes.map(NotificationCenter.default.removeObserver)
        reroutes = nil
        deliver()
        let preview = SongPreview.shared.stop()
        let decks = slots.compactMap(\.owner).filter(\.awake)
        guard !decks.isEmpty || needed else { return }
        do {
            try prepare()
            if preview, let engine, let device = AudioOutputs.shared.devices.first(where:{ $0.id == engine.outputNode.auAudioUnit.deviceID }) {
                SoundNotes.said.send("Preview stopped. The master output is now \(device.name).")
            }
        } catch { for deck in decks { deck.report?("No sound output. Check Settings › Audio", true) } }
    }

    #if STUDIO_PLAYER_TESTS
    static var deviceRate = 44_100.0
    static var stepping = false
    static var host: UInt64 { stepping ? cycle : mach_absolute_time() }
    nonisolated(unsafe) private static var cycle = mach_absolute_time()
    nonisolated private static let gate = NSRecursiveLock()
    private var clock: DispatchSourceTimer?

    private func exclusive(_ body: () throws -> Void) rethrows { try Self.gate.withLock(body) }
    func change(rate: Double) {
        Self.deviceRate = rate
        reroute()
    }
    nonisolated private static func render(_ engine: AVAudioEngine, _ buffer: AVAudioPCMBuffer, _ frames: Int) {
        for _ in 0..<200 {
            let made = try? engine.renderOffline(AVAudioFrameCount(frames), to:buffer)
            if made == .success {
                cycle += AVAudioTime.hostTime(forSeconds:Double(frames) / buffer.format.sampleRate)
                return
            }
            guard engine.isRunning else { return }
            guard made == .cannotDoInCurrentContext else { break }
            usleep(1_000)
        }
        fatalError("render")
    }
    func render(_ frames: Int, block: Int = 512) -> [[Float]] {
        guard let engine, running,
              let buffer = AVAudioPCMBuffer(pcmFormat:engine.manualRenderingFormat, frameCapacity:2048) else {
            return [[Float]](repeating:.init(repeating:0, count:frames), count:2)
        }
        var out = [[Float]](repeating:[], count:2)
        while out[0].count < frames {
            for slot in slots { slot.owner?.catchUp() }
            Self.gate.withLock { Self.render(engine, buffer, min(block, frames - out[0].count)) }
            for side in 0...1 {
                out[side] += UnsafeBufferPointer(start:buffer.floatChannelData![side], count:Int(buffer.frameLength))
            }
        }
        return out
    }
    private func pump() {
        clock?.cancel()
        guard !Self.stepping, let engine,
              let buffer = AVAudioPCMBuffer(pcmFormat:engine.manualRenderingFormat, frameCapacity:512) else { return }
        let timer = DispatchSource.makeTimerSource(queue:DispatchQueue(label:"nu.studio.pump", qos:.userInteractive))
        timer.schedule(deadline:.now(), repeating:.milliseconds(5))
        timer.setEventHandler {
            Self.gate.withLock {
                let now = mach_absolute_time()
                guard engine.isRunning else { Self.cycle = now; return }
                while engine.isRunning, Self.cycle < now { Self.render(engine, buffer, 512) }
            }
        }
        Self.cycle = mach_absolute_time()
        timer.resume()
        clock = timer
    }
    #else
    static var host: UInt64 { mach_absolute_time() }
    nonisolated private static let cycle: UInt64 = 0
    private func exclusive(_ body: () throws -> Void) rethrows { try body() }
    #endif
}

@MainActor final class StudioTransport {
    let rack = StudioRack.shared
    var chased: Chase?
    let slot: Int
    private(set) var reel: StudioReel?
    private var moved: UInt64 = 0
    private var touched: UInt64 = 0
    private var expected = 0.0
    private var looped: UInt64 = 0
    private var active: Range<Double>?
    private var drift: (after: UInt64, by: Double)?
    private(set) var playing = false
    private(set) var resting = false
    private var slid: UInt64 = 0
    static let readError = "The track file could not be read"
    private(set) var readIssue: String?
    var report: ((_ message: String?, _ stopped: Bool) -> Void)?

    init() throws {
        slot = try rack.claim()
        rack.own(slot, self)
    }
    deinit {
        let rack = rack, slot = slot, reel = reel
        if Thread.isMainThread { MainActor.assumeIsolated { rack.vacate(slot, reel) } }
        else { DispatchQueue.main.async { rack.vacate(slot, reel) } }
    }

    func load(_ file: AVAudioFile?) throws {
        let next = try file.map(StudioReel.init)
        rack.batch {
            if playing { stop() }
            rack.retire(reel, after:rack.send(slot, .reel, reel:next))
            chased = nil
            rack.forget(slot)
            moved = rack.send(slot, .seek)
        }
        active = nil
        reel = next
        readIssue = nil
        expected = 0
    }
    func pin(_ cues: [Double]) { reel?.pin(cues) }
    func feed() {
        guard let reel, settled else { return }
        reel.watch(home(at:StudioRack.host))
        let issue = reel.trim(moving ? seconds(at:StudioRack.host) : expected) ? nil : Self.readError
        if issue != readIssue {
            readIssue = issue
            report?(issue, false)
        }
    }
    func park(_ t: Double) {
        expected = t
        if settled { feed() } else { reel?.follow(t) }
    }

    #if STUDIO_PLAYER_TESTS
    func catchUp() {
        guard awake, let reel else { return }
        let t = seconds(at:StudioRack.host)
        if let low = home(at:StudioRack.host) {
            reel.watch(low)
            while !StudioReel.stalled, !reel.ready(low) || !reel.ready(low + 0.6) { usleep(50) }
        }
        if swinging { reel.follow(hand:t) }
        while !StudioReel.stalled, !reel.holds(t) || !reel.holds(t + 0.6) || (swinging || turned) && !reel.holds(max(0, t - 0.6)) { usleep(50) }
    }
    #endif
    var settled: Bool { rack.passed(moved) }
    func seconds(at host: UInt64) -> Double {
        if let at = rack.head(slot, host, after:moved) { return at }
        if let drift, let at = rack.head(slot, host, after:drift.after) { return at + drift.by }
        return expected
    }
    func past(at host: UInt64) -> Double? { rack.head(slot, host, after:moved) }
    func move(_ order: StudioRack.Order, to t: Double, _ a: Double, _ b: Double = 0, _ c: Double = 0,
                      other: Int = 0) {
        reel?.require(t)
        let before = moved, relative = playing && settled && (order == .shift || order == .lean)
        moved = rack.send(slot, order, a, b, c, other:other)
        drift = relative ? (before, a) : nil
        expected = t
    }

    func prepare() throws {
        guard reel != nil else { throw CocoaError(.fileNoSuchFile) }
        try rack.prepare()
    }
    func play() {
        rack.send(slot, .play)
        (playing, resting) = (true, false)
    }
    func stop() {
        moved = rack.send(slot, .stop)
        playing = false
        rack.rest()
    }
    var awake: Bool { moving || resting }
    func setSlip(_ on: Bool) { slid = rack.send(slot, .slip, on ? 1 : 0) }
    func away(_ part: SlipPart) { rack.send(slot, .away, part.rawValue) }
    func back(_ part: SlipPart, to t: Double) {
        move(.back, to:t, part.rawValue)
        slid = moved
    }
    func stay() {
        resting = false
        slid = rack.send(slot, .stay)
    }
    func rest() {
        resting = true
        rack.batch {
            away(.rest)
            stop()
        }
    }
    func under(at host: UInt64) -> Double? { rack.under(slot, host, after:slid) }
    func home(at host: UInt64) -> Double? { turned ? rack.home(slot, host, after:slid) : under(at:host) }
    var turned: Bool { rackTurned(rack.core, UInt32(slot)) }
    func watch(_ t: Double?) { reel?.watch(t) }
    func turn(_ order: StudioRack.Order, first: Double = 0, step: Double = 0, slack: Double = 0) {
        reel?.turn(order != .forward)
        slid = rack.send(slot, order, first, step, slack)
    }
    func forward(to t: Double) {
        reel?.turn(false)
        move(.forward, to:t, 0)
        slid = moved
    }
    func seek(_ t: Double) { move(.seek, to:t, t) }
    func shift(_ by: Double, to t: Double) { move(.shift, to:t, by) }
    func lean(_ by: Double, to t: Double) { move(.lean, to:t, by) }
    var hopping: Bool { rack.hopping(slot) }
    var glued: Int? { rack.glued(slot) }
    var swinging: Bool { !rack.passed(touched) || rack.handled(slot) }
    var moving: Bool { playing || swinging }
    func hold(at host: UInt64, from t: Double) {
        reel?.follow(hand:t)
        touched = rack.send(slot, .hold, Double(host))
    }
    func turn(_ by: Double, at host: UInt64) { rack.send(slot, .turn, by, Double(host)) }
    func release(throwing speed: Double, within slow: Double, at host: UInt64) {
        touched = rack.send(slot, .release, speed, slow, Double(host))
    }
    func swing(to t: Double) { reel?.follow(hand:t) }
    func settle(at t: Double) {
        reel?.letGo()
        park(t)
        rack.rest()
    }
    func hop(to t: Double, step: Double, slack: Double, from now: Double, loop: Range<Double>? = nil) {
        hop(.hop, to:t, step:step, slack:slack, from:now, loop:loop)
    }
    func hop(_ order: StudioRack.Order, to t: Double, step: Double, slack: Double, from now: Double, loop: Range<Double>?) {
        rack.batch {
            if let loop { rack.send(slot, .plan, loop.lowerBound, loop.upperBound) }
            move(order, to:t, t, step, slack)
        }
        expected = now
        reel?.follow(now)
    }
    func align(_ leader: StudioTransport, slope: Double, offset: Double, period: Double, to t: Double) {
        move(.align, to:t, slope, offset, period, other:leader.slot)
    }
    func mirror(_ source: StudioTransport, to t: Double) {
        move(.mirror, to:t, 0, other:source.slot)
    }
    func setLoop(_ range: Range<Double>?, soft: Bool = false) {
        reel?.hold(range)
        looped = rack.send(slot, .loop, range?.lowerBound ?? 0, range?.upperBound ?? 0, soft ? 1 : 0)
    }
    func setActive(_ range: Range<Double>?) {
        guard range != active else { return }
        active = range
        looped = rack.send(slot, .active, range?.lowerBound ?? 0, range?.upperBound ?? 0)
    }
    var looping: Range<Double>? { rack.looping(slot, StudioRack.host, after:max(moved, looped)) }
    func setTempo(_ rate: Double) { rack.send(slot, .tempo, rate) }
    func setKeyLock(_ on: Bool) { rack.send(slot, .keyLock, on ? 1 : 0) }
    func setKey(_ semitones: Double, formants: Bool) { rack.send(slot, .key, semitones, formants ? 1 : 0) }
    func setTrim(_ gain: Double) { rack.send(slot, .trim, gain) }
    func setFader(_ gain: Double) { rack.setFader(gain, slot) }
    func setFilter(_ position: Double) { rack.send(slot, .filter, position) }
    func setEQ(_ settings: StudioEQ) { rack.setEQ(settings, slot) }
    func setMeter(_ on: Bool) { rack.setMeter(on, slot) }
    var reading: MeterReading { rack.reading(slot) }
}

/// The memory list is sorted and contains stored cues only. Both the playhead
/// and beat length use source seconds, independent of the playback rate.
struct MemoryCountdown: Equatable {
    let slot: Int
    let at: Double
    let beats: Int
    var bars: Int { beats / 4 }
    var remainder: Int { beats % 4 }

    static func next(at head: Double, memory: [Double], beat: Double, tempo: TempoMap? = nil) -> Self? {
        // Cue stamps are rounded to milliseconds. Don't show an extra beat or
        // a one-frame countdown at an otherwise identical grid position.
        let tolerance = 0.0005
        guard let i = memory.firstIndex(where: { $0 > head + tolerance }) else { return nil }
        guard tempo?.covers(head, memory[i]) != false else { return nil }
        let remaining = tempo.map { $0.beat(memory[i]) - $0.beat(head + tolerance) } ?? (memory[i] - head - tolerance) / beat
        return Self(slot: i + 1, at: memory[i], beats: max(1, Int(ceil(remaining))))
    }
}

// Native layers consume the high-rate clock. Only the small readout updates above 1 Hz.
@MainActor final class StudioClock: ObservableObject {
    @Published private(set) var tenths = 0
    @Published private(set) var countdown: MemoryCountdown?
    private var memory = [Double]()
    private var beat = 0.5
    private var tempo: TempoMap?
    func setMemories(_ memory: [Double], beat: Double, duration: Double, tempo: TempoMap? = nil) {
        self.memory = memory.filter { $0 < duration }
        self.beat = beat
        self.tempo = tempo
        updateCountdown(at: time)
    }
    private func updateCountdown(at head: Double) {
        let next = MemoryCountdown.next(at:head, memory:memory, beat:beat, tempo:tempo)
        if next != countdown { countdown = next }
    }
    let times = CurrentValueSubject<Double, Never>(0)
    let under = CurrentValueSubject<Double?, Never>(nil)
    var slip = 0.0
    var time: Double {
        get { times.value }
        set {
            if times.value != newValue { times.send(newValue) }
            let value = Int(newValue * 10)
            if value != tenths { tenths = value }
            updateCountdown(at: newValue)
        }
    }
}
