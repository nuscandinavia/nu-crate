import AVFoundation
import Combine

@MainActor final class Headphones: SideOutput {
    static let shared = Headphones()
    nonisolated static let key = "studio.headphones", nameKey = "studio.headphonesName", mixKey = "studio.headphoneMix"
    nonisolated static let levelKey = "studio.headphoneLevel", splitKey = "studio.headphoneSplit"
    nonisolated static let earlyKey = "studio.cueBeforeEQ", shownKey = "studio.showHeadphones"
    static let split = "split"

    @Published private(set) var mix = 0.5
    @Published private(set) var apart = false
    @Published private(set) var early = false
    @Published private(set) var cued = Set<Int>()

    init(audio given: AudioOutputs? = nil, opener: Opener? = nil) {
        super.init(booth:false, keys:Keys(chosen:Self.key, name:Self.nameKey, level:Self.levelKey, usual:0.75,
                                          lost:"The headphones output", back:"Headphones are quiet until it is back.",
                                          moved:"Choose another output for your headphones."),
                   other:Booth.key, audio:given, opener:opener)
        mix = Self.saved(Self.mixKey, 0.5)
        apart = UserDefaults.standard.bool(forKey:Self.splitKey)
        early = UserDefaults.standard.bool(forKey:Self.earlyKey)
        push()
        if active && !divided { self.audio.watch(); look() }
    }

    var divided: Bool { chosen == Self.split }
    override var inside: Bool { divided }
    var hears: Bool { divided || live }
    override var title: String { divided ? "Split the main output" : super.title }
    override var choices: [String] {
        var known = super.choices.filter { $0 != Self.split }
        known.insert(Self.split, at:1)
        return known
    }

    override func choose(_ code: String) {
        if code != chosen { SongPreview.shared.stop() }
        super.choose(code)
    }
    func set(mix value: Double) {
        guard value.isFinite else { return }
        mix = min(1, max(0, value))
        UserDefaults.standard.set(mix, forKey:Self.mixKey)
        push()
    }
    func set(apart on: Bool) {
        apart = on
        UserDefaults.standard.set(on, forKey:Self.splitKey)
        push()
    }
    func set(early on: Bool) {
        early = on
        UserDefaults.standard.set(on, forKey:Self.earlyKey)
        push()
    }
    func toggle(_ deck: Int) {
        guard (1...4).contains(deck) else { return }
        if cued.remove(deck) == nil { cued.insert(deck) }
        Effects.shared.unit(deck)?.deck?.player?.setCue(cued.contains(deck))
    }
    override func push() {
        StudioRack.shared.batch {
            StudioRack.shared.send(0, .phones, mix, gain, divided ? 2 : active && apart ? 1 : 0)
            StudioRack.shared.send(0, .early, early ? 1 : 0)
        }
    }
}
