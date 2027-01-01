import AVFoundation
import Combine

@MainActor final class SongPreview: ObservableObject {
    static let shared = SongPreview()
    nonisolated static let levelKey = "studio.previewLevel"

    @Published private(set) var song: String?
    @Published private(set) var level: Double
    let moved = PassthroughSubject<Void, Never>()
    private(set) var position = 0.0
    private(set) var length = 0.0
    var part: Double { length > 0 ? min(1, max(0, position / length)) : 0 }
    var patience = 0.35
    private var reel: StudioReel?
    private var started: UInt64?
    private var trim = 1.0
    private var run = 0, quiet = 0, ticks = 0
    private var timer: Timer?
    private let queue = DispatchQueue(label:"nu.preview", qos:.userInitiated)
    private var rack: StudioRack { .shared }

    private init() { level = SideOutput.saved(Self.levelKey, 0.75) }

    static var worn: Bool { StudioRack.shared.wearingHeadphones }
    private var busy: Bool { StudioFrames.shared.decks.contains(where:\.playing) }

    func set(level value: Double) {
        guard value.isFinite else { return }
        level = min(1, max(0, value))
        UserDefaults.standard.set(level, forKey:Self.levelKey)
        if song != nil { push() }
    }
    private static func lost(_ phones: Headphones) -> String {
        phones.crowded ? "The speakers play through \(phones.title) now. Choose another output for your headphones."
            : phones.missing.map { "\($0) is not connected." } ?? "\(phones.title) could not be opened."
    }
    private func push() { rack.send(0, .tasteLevel, MixKernel.gain(MixKernel.faderDB(level)) * trim * rack.headroom) }

    func toggle(_ id: String, _ path: String, _ duration: Double, at seconds: Double) {
        if song == id { stop() } else { play(id, path, duration, at:seconds) }
    }
    func play(_ id: String, _ path: String, _ duration: Double, at seconds: Double, waits: Bool = false) {
        let phones = Headphones.shared
        if phones.active, !phones.connected { return SoundNotes.said.send(Self.lost(phones)) }
        if !phones.active { AudioOutputs.shared.watch() }
        if !phones.active, busy, !Self.worn { return SoundNotes.said.send((phones.outputs.isEmpty ? "Connect" : "Choose your") + " headphones to preview while a deck plays.") }
        let at = min(max(0, seconds), max(0, duration - 1)), begun = ProcessInfo.processInfo.systemUptime
        run += 1
        let run = run, same = song == id ? reel : nil
        if same == nil { empty() }
        (song, position, length, started) = (id, at, duration, nil)
        moved.send()
        queue.async {
            let url = URL(fileURLWithPath:path)
            let reel = same ?? (try? StudioReel(AVAudioFile(forReading:url)))
            reel?.require(at)
            let gain = Loudness.on ? Loudness.known(url)?.gain() ?? 0 : 0
            DispatchQueue.main.async {
                MainActor.assumeIsolated { self.ready(run, reel, at, gain, waits ? begun + self.patience : 0) }
            }
        }
    }
    private func ready(_ now: Int, _ next: StudioReel?, _ at: Double, _ gain: Double, _ earliest: TimeInterval) {
        guard now == run else {
            if next !== reel { next?.close() }
            return
        }
        guard let next else {
            stop()
            return SoundNotes.said.send("The file cannot be played.")
        }
        if next !== reel {
            rack.send(0, .preview, reel:next)
            reel = next
        }
        trim = MixKernel.gain(gain)
        push()
        do { try rack.prepare() } catch {
            stop()
            return SoundNotes.said.send("Previews need a sound output.")
        }
        begin(now, at, earliest, tries:0)
    }
    private func begin(_ now: Int, _ at: Double, _ earliest: TimeInterval, tries: Int) {
        guard now == run, song != nil else { return }
        let phones = Headphones.shared, aside = phones.active
        if aside, !phones.hears, !phones.connected || tries > 150 {
            stop()
            return SoundNotes.said.send(Self.lost(phones))
        }
        if aside ? !phones.hears : ProcessInfo.processInfo.systemUptime < earliest {
            DispatchQueue.main.asyncAfter(deadline:.now() + 0.02) { self.begin(now, at, earliest, tries:tries + 1) }
            return
        }
        let worn = !aside && Self.worn
        if !aside, busy, !worn { stop(); return }
        started = rack.send(0, .taste, at, aside ? 0 : worn ? 2 : 1)
        (quiet, ticks) = (0, 0)
        guard timer == nil else { return }
        let timer = Timer(timeInterval:0.1, repeats:true) { [weak self] _ in MainActor.assumeIsolated { self?.tick() } }
        RunLoop.main.add(timer, forMode:.common)
        self.timer = timer
    }
    private func tick() {
        guard let started, rack.passed(started) else { return }
        let at = rackTaste(rack.core)
        guard at.isFinite else {
            quiet += 1
            if quiet > 2 { stop() }
            return
        }
        quiet = 0
        position = at
        moved.send()
        ticks += 1
        if ticks % 10 == 0 { _ = reel?.trim(at) }
    }
    func skip(_ seconds: Double) {
        guard let song, let reel else { return }
        let at = min(max(0, position + seconds), max(0, length - 1)), now = run
        position = at
        moved.send()
        queue.async {
            reel.require(at)
            DispatchQueue.main.async {
                MainActor.assumeIsolated {
                    guard now == self.run, self.song == song, self.reel === reel else { return }
                    self.begin(now, at, 0, tries:0)
                }
            }
        }
    }
    @discardableResult func stop() -> Bool {
        guard song != nil else { return false }
        run += 1
        empty()
        song = nil
        moved.send()
        rack.rest()
        return true
    }
    func loaded(_ id: String) { if song == id { stop() } }

    private func empty() {
        timer?.invalidate()
        (timer, started) = (nil, nil)
        guard let reel else { return }
        self.reel = nil
        rack.send(0, .hush)
        rack.retire(reel, after:rack.send(0, .preview))
    }
}
