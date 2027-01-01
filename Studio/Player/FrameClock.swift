import AppKit
import AVFoundation
import QuartzCore

/// This reflects the scheduled software transports. Device and Bluetooth latency
/// are outside this clock. Visual updates never seek or modify the audio engines.
enum StudioLock: Int {
    case off, armed, locked, acquiring, drift
    var summary: String {
        switch self {
        case .off: return "Beat sync"
        case .armed: return "Sync on"
        case .locked: return "Beats aligned"
        case .acquiring: return "Checking the beat"
        case .drift: return "Beat or tempo differs · Re-enable Sync to align"
        }
    }
}

struct PhaseMonitor {
    private var alignedSince: UInt64?
    private var frames = 0
    private var locked = false

    mutating func observe(host:UInt64, masterBeats:Double, followerBeats:Double,
                          masterTempo:Double, followerTempo:Double, cycle:Double = 1) -> StudioLock {
        let phase = abs((masterBeats - followerBeats).remainder(dividingBy:cycle))
        let deviation = abs(masterTempo-followerTempo)
        // Use a tighter threshold to enter lock. Require sustained agreement,
        // immediately indicate a genuine phase split.
        if deviation > 0.02 || phase > 0.025 {
            self = PhaseMonitor()
            return .drift
        }
        if locked { return .locked }
        guard phase <= 0.012 else {
            self = PhaseMonitor()
            return .acquiring
        }
        if alignedSince == nil { alignedSince = host }
        frames += 1
        if let begin = alignedSince, host >= begin, frames >= 3,
           AVAudioTime.seconds(forHostTime:host-begin) >= 0.08 {
            locked = true
            return .locked
        }
        return .acquiring
    }
}

/// One timestamp and one transaction per display frame. A slow waveform raster
/// can delay the next presentation but can no longer advance just one lane.
@MainActor final class StudioFrames: NSObject {
    static let shared = StudioFrames()
    private var playing = NSHashTable<Deck>.weakObjects()
    private var link: CADisplayLink?
    private var fallback: Timer?
    private var screens: NSObjectProtocol?
    private var covers: NSObjectProtocol?
    private var pace = 0.0
    var decks: [Deck] { playing.allObjects.sorted { $0.number < $1.number } }
    #if STUDIO_PLAYER_TESTS
    var watched = true { didSet { renew() } }
    #else
    private var watched: Bool { NSApp?.occlusionState.contains(.visible) ?? true }
    #endif

    private override init() {
        super.init()
        covers = NotificationCenter.default.addObserver(forName:NSApplication.didChangeOcclusionStateNotification,
                                                        object:nil, queue:.main) { [weak self] _ in
            MainActor.assumeIsolated { self?.renew() }
        }
        screens = NotificationCenter.default.addObserver(forName:NSApplication.didChangeScreenParametersNotification,
                                                         object:nil, queue:.main) { [weak self] _ in
            MainActor.assumeIsolated { self?.renew() }
        }
    }
    private func renew() {
        guard link != nil || fallback != nil else { return }
        stop()
        start()
        if watched { refresh(self) }
    }
    func hurry() {
        guard !watched, fallback != nil, pace > 0.05 else { return }
        stop()
        start()
    }
    private func stop() {
        link?.invalidate()
        link = nil
        fallback?.invalidate()
        fallback = nil
    }
    func add(_ deck:Deck) {
        playing.add(deck)
        start()
    }
    private func start() {
        guard link == nil, fallback == nil else { return }
        let seen = watched || playing.allObjects.contains(where:\.hurried)
        #if !STUDIO_PLAYER_TESTS
        if watched, let screen = NSApp?.mainWindow?.screen ?? NSScreen.main {
            let driver = screen.displayLink(target:self, selector:#selector(refresh))
            driver.add(to:.main, forMode:.common)
            link = driver
            return
        }
        #endif
        let timer = Timer(timeInterval:seen ? 1/60.0 : 0.1,target:self,selector:#selector(refresh),
                          userInfo:nil,repeats:true)
        RunLoop.main.add(timer, forMode:.common)
        pace = timer.timeInterval
        fallback = timer
    }
    func remove(_ deck:Deck) {
        playing.remove(deck)
        EndWarning.shared.look(decks, StudioRack.host)
        stopIfEmpty()
    }
    private func stopIfEmpty() {
        if playing.count == 0 { stop(); MasterGauge.rest() }
    }
    @objc private func refresh(_ sender: AnyObject) {
        let host = StudioRack.host
        let decks = playing.allObjects
        if decks.isEmpty { stopIfEmpty(); return }
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        for deck in decks where deck.moving { deck.tick(host:host) }
        MasterGauge.tick()
        CATransaction.commit()
        EndWarning.shared.tick(host)
        if !watched, fallback != nil, decks.contains(where:\.hurried) == (pace > 0.05) {
            stop()
            start()
        }
    }
}
