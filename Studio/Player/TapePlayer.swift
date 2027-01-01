import AVFoundation
import Combine
import QuartzCore

struct TapeReel: Equatable, Sendable {
    let id: String
    let files: [URL]
    let lengths: [Double]
    var seconds: Double { lengths.reduce(0, +) }
}

struct TapeRoute: Equatable, Sendable {
    var device: AudioDeviceID?
    var first = 0
    var left = false
    var gain: Float = 1
}

protocol TapeSound: AnyObject, Sendable {
    func play(_ reel: TapeReel, from: Double, to route: TapeRoute, _ done: @escaping @Sendable (Bool) -> Void)
    func stop()
}

final class TapeSilence: TapeSound {
    func play(_ reel: TapeReel, from: Double, to route: TapeRoute, _ done: @escaping @Sendable (Bool) -> Void) {
        done(reel.files.allSatisfy { FileManager.default.isReadableFile(atPath: $0.path) })
    }
    func stop() {}
}

final class TapeEngine: TapeSound, @unchecked Sendable {
    private let queue = DispatchQueue(label: "nu.tape.player", qos: .userInitiated)
    private let offline: Double?
    private var engine: AVAudioEngine?, node: AVAudioPlayerNode?, side: AVAudioMixerNode?
    private var made: (reel: TapeReel, route: TapeRoute)?, files = [AVAudioFile]()
    private var watch: NSObjectProtocol?
    var broken: (@Sendable () -> Void)?

    init(offline: Double? = nil) { self.offline = offline }

    func play(_ reel: TapeReel, from: Double, to route: TapeRoute, _ done: @escaping @Sendable (Bool) -> Void) {
        queue.async { [self] in
            do {
                if made?.reel != reel || made?.route != route || engine == nil { try build(reel, route) } else { quiet() }
                try schedule(from, reel)
                if engine?.isRunning != true { try engine?.start() }
                side?.pan = route.left ? -1 : 0
                node?.volume = route.left ? route.gain * 0.7071 : route.gain
                node?.play()
                done(true)
            } catch {
                close()
                done(false)
            }
        }
    }

    func stop() {
        queue.async { [self] in
            quiet()
            engine?.pause()
        }
    }

    private func quiet() {
        guard let node, node.isPlaying else { return }
        node.volume = 0
        if offline == nil { usleep(25_000) }
        node.stop()
    }

    private func close() {
        if let watch { NotificationCenter.default.removeObserver(watch) }
        watch = nil
        node?.stop()
        engine?.stop()
        (engine, node, side, made, files) = (nil, nil, nil, nil, [])
    }

    private func build(_ reel: TapeReel, _ route: TapeRoute) throws {
        close()
        let files = try reel.files.map { try AVAudioFile(forReading: $0) }
        guard let format = files.first?.processingFormat, files.allSatisfy({ $0.processingFormat == format }) else { throw CocoaError(.fileReadCorruptFile) }
        let engine = AVAudioEngine(), node = AVAudioPlayerNode(), side = AVAudioMixerNode()
        if let offline {
            guard let format = AVAudioFormat(standardFormatWithSampleRate: offline, channels: 2) else { throw CocoaError(.featureUnsupported) }
            try engine.enableManualRenderingMode(.offline, format: format, maximumFrameCount: 4096)
        } else {
            if let device = route.device { try engine.outputNode.auAudioUnit.setDeviceID(device) }
            let hardware = engine.outputNode.outputFormat(forBus: 0)
            guard hardware.sampleRate > 0, hardware.channelCount > 0 else { throw CocoaError(.featureUnsupported) }
            if route.first > 0 {
                let count = max(Int(hardware.channelCount), route.first + 2)
                engine.outputNode.auAudioUnit.channelMap = (0..<count).map { NSNumber(value: (0...1).contains($0 - route.first) ? $0 - route.first : -1) }
                engine.connect(engine.mainMixerNode, to: engine.outputNode, format: AVAudioFormat(standardFormatWithSampleRate: hardware.sampleRate, channels: 2))
            }
        }
        engine.attach(node)
        engine.attach(side)
        engine.connect(node, to: side, format: format)
        engine.connect(side, to: engine.mainMixerNode, format: route.left ? AVAudioFormat(standardFormatWithSampleRate: format.sampleRate, channels: 1) : nil)
        engine.prepare()
        watch = NotificationCenter.default.addObserver(forName: .AVAudioEngineConfigurationChange, object: engine, queue: nil) { [weak self] _ in
            guard let self else { return }
            queue.async { self.close() }
            broken?()
        }
        (self.engine, self.node, self.side, self.files, made) = (engine, node, side, files, (reel, route))
    }

    private func schedule(_ from: Double, _ reel: TapeReel) throws {
        guard let node else { throw CocoaError(.featureUnsupported) }
        var left = from
        for (file, length) in zip(files, reel.lengths) {
            let start = AVAudioFramePosition(max(0, left) * file.processingFormat.sampleRate)
            left -= length
            guard start < file.length else { continue }
            node.scheduleSegment(file, startingFrame: start, frameCount: AVAudioFrameCount(min(file.length - start, AVAudioFramePosition(UInt32.max))), at: nil)
        }
    }

    func render(_ frames: Int) -> [[Float]] {
        queue.sync {
            var out = [[Float]](repeating: [], count: 2)
            guard let engine, let block = AVAudioPCMBuffer(pcmFormat: engine.manualRenderingFormat, frameCapacity: 4096) else { return out }
            while out[0].count < frames, (try? engine.renderOffline(AVAudioFrameCount(min(4096, frames - out[0].count)), to: block)) == .success, block.frameLength > 0 {
                for side in 0...1 { out[side] += UnsafeBufferPointer(start: block.floatChannelData![side], count: Int(block.frameLength)) }
            }
            return out
        }
    }
}

@MainActor final class TapePlayer: ObservableObject {
    @Published private(set) var reel: TapeReel?
    @Published private(set) var playing = false
    @Published private(set) var position = 0.0
    private(set) var armed = false
    var busy: () -> Bool = { false }
    private let sound: TapeSound
    private var watching = Set<AnyCancellable>(), timer: Timer?
    private var began = 0.0, from = 0.0, turn = 0

    init(_ sound: TapeSound? = nil) {
        self.sound = sound ?? (CommandLine.arguments.contains("--preview") ? TapeSilence() : TapeEngine())
        (self.sound as? TapeEngine)?.broken = { [weak self] in DispatchQueue.main.async { MainActor.assumeIsolated { self?.pause() } } }
    }

    func follow(_ decks: [Deck]) {
        busy = { decks.contains { $0.playing } }
        for deck in decks {
            deck.$playing.removeDuplicates().filter { $0 }.sink { [weak self] _ in MainActor.assumeIsolated { self?.rest() } }.store(in: &watching)
        }
    }

    private var route: TapeRoute {
        let phones = Headphones.shared
        let gain = Float(MixKernel.gain(MixKernel.faderDB(phones.level)))
        if phones.divided { return TapeRoute(device: AudioOutputs.shared.wanted, left: true, gain: gain) }
        if let place = phones.place { return TapeRoute(device: place.device, first: place.first, gain: gain) }
        return TapeRoute(device: AudioOutputs.shared.wanted)
    }

    func toggle(_ next: TapeReel) {
        if playing, reel == next { return pause() }
        play(next, reel == next ? position : 0)
    }

    func space(_ again: Bool = false) -> Bool {
        guard armed, let reel, !busy() else { return false }
        if !again { toggle(reel) }
        return true
    }

    func seek(_ next: TapeReel, _ to: Double) {
        let to = min(max(0, to), next.seconds)
        if playing { return play(next, to) }
        if reel != next { armed = false }
        (reel, position) = (next, to)
    }

    private func play(_ next: TapeReel, _ to: Double) {
        guard !busy() else {
            SoundNotes.said.send("Pause the decks to hear the recording.")
            return
        }
        turn += 1
        let now = turn, start = to >= next.seconds - 0.05 ? 0 : to
        (reel, position, from, began, playing, armed) = (next, start, start, CACurrentMediaTime(), true, true)
        sound.play(next, from: start, to: route) { [weak self] good in
            DispatchQueue.main.async { MainActor.assumeIsolated { self?.began(now, good) } }
        }
        if timer == nil {
            let timer = Timer(timeInterval: 0.2, repeats: true) { [weak self] _ in MainActor.assumeIsolated { self?.tick() } }
            RunLoop.main.add(timer, forMode: .common)
            self.timer = timer
        }
    }

    private func began(_ which: Int, _ good: Bool) {
        guard which == turn, playing else { return }
        began = CACurrentMediaTime()
        if !good {
            halt()
            armed = false
            SoundNotes.said.send("The recording cannot be played.")
        }
    }

    private func tick() {
        guard playing, let reel else { return }
        position = min(reel.seconds, from + CACurrentMediaTime() - began)
        if position >= reel.seconds {
            halt()
            position = 0
        }
    }

    private func halt() {
        turn += 1
        timer?.invalidate()
        timer = nil
        playing = false
        sound.stop()
    }

    func pause() {
        guard playing else { return }
        tick()
        if playing { halt() }
    }

    private func rest() {
        armed = false
        pause()
    }

    func close() {
        rest()
        (reel, position) = (nil, 0)
    }
}
