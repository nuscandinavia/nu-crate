import AVFoundation
import Combine

@MainActor class SideOutput: ObservableObject {
    struct Output: Hashable {
        let uid: String
        let pair: Int
        let title: String
        var code: String { "\(uid)|\(pair)" }
    }
    struct Keys {
        let chosen, name, level: String
        let usual: Double
        let lost, back, moved: String
    }
    private struct Handle: @unchecked Sendable { let raw: StudioCore? }
    private struct Route: Equatable { let device: AudioDeviceID, pair: Int }
    private final class Slot: @unchecked Sendable {
        var raw: StudioCore?
        var held = false
        func empty(_ core: Handle, _ booth: Bool, _ opener: Opener) {
            guard held else { return }
            opener.close(core.raw!, booth, raw)
            (raw, held) = (nil, false)
        }
    }
    struct Opener {
        var open: @Sendable (StudioCore, Bool, UInt32, UInt32, UInt32) -> StudioCore?
        var close: @Sendable (StudioCore, Bool, StudioCore?) -> Void
        var simulated = false
        static let hardware = Opener(open:{ phonesOpen($0, $1, $2, $3, $4) }, close:{ phonesClose($0, $1, $2) })
        static let silent = Opener(open:{ rack, booth, _, _, _ in rackListen(rack, booth, true); return nil }, close:{ rack, booth, _ in rackListen(rack, booth, false) }, simulated:true)
    }

    @Published private(set) var chosen: String
    @Published private(set) var level: Double
    @Published private(set) var refused = false
    @Published private(set) var missing: String?
    @Published private(set) var crowded = false
    @Published private(set) var live = false
    let audio: AudioOutputs
    private let booth: Bool
    private let keys: Keys
    private let other: String
    private let opener: Opener
    private let queue: DispatchQueue
    private let slot = Slot()
    private var watch: AnyCancellable?
    private var unit: StudioCore?
    private var awake = false, wanted: Route?
    private var run = 0, still = 0
    private var cycles = -1.0
    private var retry: TimeInterval?, delay = 1.0

    init(booth: Bool, keys: Keys, other: String, audio given: AudioOutputs?, opener: Opener?) {
        let audio = given ?? .shared
        (self.audio, self.booth, self.keys, self.other) = (audio, booth, keys, other)
        queue = DispatchQueue(label:booth ? "nu.booth" : "nu.headphones", qos:.userInitiated)
        self.opener = opener ?? (Self.quietly ? .silent : .hardware)
        chosen = UserDefaults.standard.string(forKey:keys.chosen) ?? ""
        level = Self.saved(keys.level, keys.usual)
        watch = audio.$devices.combineLatest(audio.$usual, audio.$chosen, audio.$refused).sink { [weak self] _ in
            DispatchQueue.main.async { self?.look() }
        }
    }
    static func saved(_ key: String, _ usual: Double) -> Double {
        min(1, max(0, UserDefaults.standard.object(forKey:key) as? Double ?? usual))
    }
    static var quietly: Bool {
        #if STUDIO_PLAYER_TESTS
        true
        #else
        CommandLine.arguments.contains("--preview")
        #endif
    }

    func push() {}
    var active: Bool { !chosen.isEmpty }
    var inside: Bool { false }
    var connected: Bool { inside || active && missing == nil && !refused && !crowded }
    var gain: Double { MixKernel.gain(MixKernel.faderDB(level)) }
    private var uid: String { chosen.components(separatedBy:"|").dropLast().joined(separator:"|") }
    private var pair: Int { Int(chosen.components(separatedBy:"|").last ?? "") ?? 0 }
    private var main: String { audio.playing?.uid ?? "" }
    var shared: Bool { active && uid == main }
    var place: (device: AudioDeviceID, first: Int)? {
        guard active, !inside, !refused, !crowded else { return nil }
        return audio.devices.first { $0.uid == uid && $0.channels > pair }.map { ($0.id, pair) }
    }
    var title: String { outputs.first { $0.code == chosen }?.title ?? missing ?? (crowded ? known : "Not connected") }
    private var known: String { UserDefaults.standard.string(forKey:keys.name) ?? keys.lost }
    var choices: [String] {
        let known = [""] + outputs.map(\.code)
        return known.contains(chosen) ? known : known + [chosen]
    }

    var outputs: [Output] {
        let main = main, taken = UserDefaults.standard.string(forKey:other)
        return audio.devices.flatMap { device -> [Output] in
            let pairs = max(1, device.channels / 2)
            return (0..<pairs).compactMap { n in
                if device.uid == main, n == 0 { return nil }
                let output = Output(uid:device.uid, pair:n * 2, title:pairs == 1 ? device.name : device.name + " \(n * 2 + 1)–\(n * 2 + 2)")
                return output.code == taken ? nil : output
            }
        }
    }

    func choose(_ code: String) {
        guard code != chosen else { return }
        let saved = UserDefaults.standard
        chosen = code
        refused = false
        missing = nil
        if code.isEmpty { saved.removeObject(forKey:keys.chosen) } else { saved.set(code, forKey:keys.chosen) }
        saved.set(outputs.first { $0.code == code }?.title, forKey:keys.name)
        push()
        if active, !inside { audio.watch() }
        look()
    }
    func set(level value: Double) {
        guard value.isFinite else { return }
        level = min(1, max(0, value))
        UserDefaults.standard.set(level, forKey:keys.level)
        push()
    }

    func engine(_ on: Bool) {
        awake = on
        look()
    }
    func feed() {
        if retry != nil { look() }
        guard let unit else { return }
        var state = [Double](repeating:0, count:4)
        phonesState(unit, &state)
        still = state[0] == cycles ? still + 1 : 0
        cycles = state[0]
        if still > 2 {
            still = 0
            shut()
            look()
        }
    }
    var latency: Double? {
        guard let unit else { return nil }
        var state = [Double](repeating:0, count:4)
        phonesState(unit, &state)
        return state[2]
    }

    func look() {
        let found = active && !inside ? audio.devices.first { $0.uid == uid && $0.channels > pair } : nil
        if active, !inside, found == nil, !audio.devices.isEmpty {
            if missing == nil {
                missing = known
                if wanted != nil { SoundNotes.said.send("\(missing!) disconnected. \(keys.back)") }
            }
        } else if missing != nil { missing = nil }
        let full = found != nil && uid == main && pair == 0
        if crowded != full {
            crowded = full
            if full, wanted != nil { SoundNotes.said.send("The speakers play through \(UserDefaults.standard.string(forKey:keys.name) ?? found?.name ?? "this output") now. \(keys.moved)") }
        }
        let next = awake && !full ? found.map { Route(device:$0.id, pair:pair) } : nil
        if next == wanted {
            guard let retry, ProcessInfo.processInfo.systemUptime >= retry else { return }
            self.retry = nil
        } else if wanted != nil { shut() }
        guard let next else { return }
        wanted = next
        run += 1
        let run = run, core = Handle(raw:StudioRack.shared.core), opener = opener, booth = booth, slot = slot
        let buffer: UInt32 = shared ? 0 : 256
        queue.async { [weak self] in
            slot.empty(core, booth, opener)
            slot.raw = opener.open(core.raw!, booth, next.device, UInt32(next.pair), buffer)
            slot.held = slot.raw != nil || opener.simulated
            let made = Handle(raw:slot.raw)
            DispatchQueue.main.async {
                MainActor.assumeIsolated {
                    guard let self, run == self.run, self.wanted == next else { return }
                    self.unit = made.raw
                    self.live = made.raw != nil || opener.simulated
                    self.refused = !self.live
                    if self.live {
                        self.delay = 1
                    } else {
                        self.retry = ProcessInfo.processInfo.systemUptime + self.delay
                        self.delay = min(8, self.delay * 2)
                    }
                }
            }
        }
    }
    private func shut() {
        run += 1
        retry = nil
        delay = 1
        still = 0
        wanted = nil
        cycles = -1
        live = false
        unit = nil
        let core = Handle(raw:StudioRack.shared.core), opener = opener, booth = booth, slot = slot
        queue.async { slot.empty(core, booth, opener) }
    }
}

@MainActor final class Booth: SideOutput {
    static let shared = Booth()
    nonisolated static let key = "studio.booth", nameKey = "studio.boothName", levelKey = "studio.boothLevel"

    init(audio: AudioOutputs? = nil, opener: Opener? = nil) {
        super.init(booth:true, keys:Keys(chosen:Self.key, name:Self.nameKey, level:Self.levelKey, usual:0.75,
                                         lost:"The booth output", back:"The booth is quiet until it is back.",
                                         moved:"Choose another booth output."),
                   other:Headphones.key, audio:audio, opener:opener)
        push()
        if active { self.audio.watch(); look() }
    }
    override func push() { StudioRack.shared.send(0, .booth, gain) }
}
