import AVFoundation
import Combine

@MainActor final class Microphone: ObservableObject {
    static let shared = Microphone()
    nonisolated static let key = "studio.mic", nameKey = "studio.micName", levelKey = "studio.micLevel"
    nonisolated static let overKey = "studio.micTalkover", roomKey = "studio.micInBooth"

    struct Input: Hashable {
        let code, title: String
    }
    enum Access { case unknown, given, denied }
    private struct Handle: @unchecked Sendable { let raw: StudioCore? }
    private final class Slot: @unchecked Sendable {
        var raw: StudioCore?
        var held = false
        func empty(_ opener: Opener) {
            guard held else { return }
            opener.close(raw)
            (raw, held) = (nil, false)
        }
    }
    struct Opener {
        var open: @Sendable (StudioCore, UInt32, UInt32, UInt32) -> StudioCore?
        var close: @Sendable (StudioCore?) -> Void
        var access: @MainActor () -> Access
        var ask: @MainActor (@escaping @MainActor (Bool) -> Void) -> Void
        static let hardware = Opener(open:{ micOpen($0, $1, $2, $3) }, close:{ micClose($0) }, access:{
            switch AVCaptureDevice.authorizationStatus(for:.audio) {
            case .authorized: .given
            case .notDetermined: .unknown
            default: .denied
            }
        }, ask:{ done in
            AVCaptureDevice.requestAccess(for:.audio) { good in DispatchQueue.main.async { MainActor.assumeIsolated { done(good) } } }
        })
        static let silent = Opener(open:{ _, _, _, _ in nil }, close:{ _ in }, access:{ .given }, ask:{ $0(true) })
    }

    @Published private(set) var chosen: String
    @Published private(set) var level: Double
    @Published private(set) var over: Bool
    @Published private(set) var room: Bool
    @Published private(set) var on = false
    @Published private(set) var missing: String?
    @Published private(set) var refused = false
    @Published private(set) var denied = false
    let audio: AudioOutputs
    private let opener: Opener
    private let queue = DispatchQueue(label:"nu.microphone", qos:.userInitiated)
    private let slot = Slot()
    private var watch: AnyCancellable?
    private var wanted: AudioDeviceID?
    private var run = 0

    init(audio given: AudioOutputs? = nil, opener: Opener? = nil) {
        let audio = given ?? .shared, saved = UserDefaults.standard
        self.audio = audio
        self.opener = opener ?? (SideOutput.quietly ? .silent : .hardware)
        chosen = saved.string(forKey:Self.key) ?? ""
        level = SideOutput.saved(Self.levelKey, 0.5)
        over = saved.bool(forKey:Self.overKey)
        room = saved.bool(forKey:Self.roomKey)
        watch = audio.$inputs.sink { [weak self] _ in DispatchQueue.main.async { self?.look() } }
        if active { audio.watch(); look() }
    }

    var active: Bool { !chosen.isEmpty }
    var peak: Double { on ? Double(rackVoice(StudioRack.shared.core)) : 0 }
    private var uid: String { chosen.components(separatedBy:"|").dropLast().joined(separator:"|") }
    private var channel: Int { Int(chosen.components(separatedBy:"|").last ?? "") ?? 0 }
    var inputs: [Input] {
        audio.inputs.flatMap { device in
            (0..<device.channels).map { Input(code:"\(device.uid)|\($0)", title:device.channels == 1 ? device.name : "\(device.name) \($0 + 1)") }
        }
    }
    var title: String { inputs.first { $0.code == chosen }?.title ?? missing ?? "Not connected" }
    var choices: [String] {
        let known = [""] + inputs.map(\.code)
        return known.contains(chosen) ? known : known + [chosen]
    }

    static func decibels(_ level: Double) -> Double {
        level >= 0.5 ? (level - 0.5) * 36 : level <= 0 ? -.infinity : 40 * log10(level * 2)
    }

    func choose(_ code: String) {
        guard code != chosen else { return }
        let saved = UserDefaults.standard
        turn(false)
        chosen = code
        (refused, missing) = (false, nil)
        if code.isEmpty { saved.removeObject(forKey:Self.key) } else { saved.set(code, forKey:Self.key) }
        saved.set(inputs.first { $0.code == code }?.title, forKey:Self.nameKey)
        if active {
            audio.watch()
            allow { _ in }
        }
        look()
    }
    func set(level value: Double) {
        guard value.isFinite else { return }
        level = min(1, max(0, value))
        UserDefaults.standard.set(level, forKey:Self.levelKey)
        push()
    }
    func set(over on: Bool) {
        over = on
        UserDefaults.standard.set(on, forKey:Self.overKey)
        push()
    }
    func set(room on: Bool) {
        room = on
        UserDefaults.standard.set(on, forKey:Self.roomKey)
        push()
    }
    func toggle() {
        if on { return turn(false) }
        guard active else { return SoundNotes.said.send("Choose a mic in Settings › Audio.") }
        if let missing { return SoundNotes.said.send("\(missing) is not connected.") }
        let code = chosen
        allow { [weak self] good in
            guard let self, self.chosen == code else { return }
            if good { self.turn(true) } else { SoundNotes.said.send(Self.blocked) }
        }
    }
    static let blocked = "Mic access blocked · System Settings › Privacy & Security › Microphone"

    private func allow(_ done: @escaping @MainActor (Bool) -> Void) {
        switch opener.access() {
        case .given: denied = false; done(true)
        case .denied: denied = true; done(false)
        case .unknown: opener.ask { [weak self] good in self?.denied = !good; done(good) }
        }
    }
    private func turn(_ next: Bool) {
        guard next != on else { return }
        on = next
        push()
        if next {
            do { try StudioRack.shared.prepare() } catch {
                on = false
                push()
                return SoundNotes.said.send("The mic needs a sound output.")
            }
        }
        look()
        if !next { StudioRack.shared.rest() }
    }
    private func push() {
        StudioRack.shared.send(0, .mic, on ? MixKernel.gain(Self.decibels(level)) : 0, over ? 1 : 0, room ? 1 : 0)
    }

    private func look() {
        let found = active ? audio.inputs.first { $0.uid == uid && $0.channels > channel } : nil
        if active, found == nil, !audio.inputs.isEmpty || missing != nil || on {
            if missing == nil {
                missing = UserDefaults.standard.string(forKey:Self.nameKey) ?? "The mic"
                if on {
                    SoundNotes.said.send("\(missing!) disconnected. The mic is off.")
                    turn(false)
                }
            }
        } else if missing != nil { missing = nil }
        let next = on ? found?.id : nil
        guard next != wanted else { return }
        if wanted != nil { shut() }
        guard let next else { return }
        wanted = next
        run += 1
        let run = run, core = Handle(raw:StudioRack.shared.core), opener = opener, side = UInt32(channel), slot = slot
        let buffer: UInt32 = audio.playing?.uid == uid ? 0 : 256
        queue.async { [weak self] in
            slot.empty(opener)
            slot.raw = opener.open(core.raw!, next, side, buffer)
            slot.held = true
            let made = slot.raw != nil
            DispatchQueue.main.async {
                MainActor.assumeIsolated {
                    guard let self, run == self.run, self.wanted == next else { return }
                    self.refused = !made && !SideOutput.quietly
                    if self.refused {
                        SoundNotes.said.send("\(self.title) could not be opened. The mic is off.")
                        self.turn(false)
                    }
                }
            }
        }
    }
    private func shut() {
        run += 1
        wanted = nil
        let opener = opener, slot = slot
        queue.async { slot.empty(opener) }
    }
}
