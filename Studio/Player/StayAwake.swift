import Foundation

@MainActor final class StayAwake {
    static let shared = StayAwake()
    enum Reason: String {
        case playing = "NU CRATE is playing music"
        case recording = "NU CRATE is recording"
        case talking = "The mic is on"
        case waiting = "NU CRATE played music a moment ago"
        var options: ProcessInfo.ActivityOptions {
            self == .waiting ? .idleDisplaySleepDisabled : [.userInitiated, .idleDisplaySleepDisabled, .latencyCritical]
        }
    }
    static var linger = 600.0
    private(set) var reason: Reason?
    private var token: NSObjectProtocol?
    private var rest: Timer?

    func look() {
        if StudioFrames.shared.decks.contains(where: { $0.playing && $0.held == nil }) { hold(.playing) }
        else if Recorder.shared.running { hold(.recording) }
        else if Microphone.shared.on { hold(.talking) }
        else if reason != nil { hold(.waiting) }
    }
    private func hold(_ next: Reason?) {
        guard next != reason else { return }
        let old = token
        token = next.map { ProcessInfo.processInfo.beginActivity(options: $0.options, reason: $0.rawValue) }
        if let old { ProcessInfo.processInfo.endActivity(old) }
        reason = next
        rest?.invalidate()
        rest = nil
        guard next == .waiting else { return }
        let timer = Timer(timeInterval: Self.linger, repeats: false) { [weak self] _ in MainActor.assumeIsolated { self?.hold(nil) } }
        timer.tolerance = Self.linger / 20
        RunLoop.main.add(timer, forMode: .common)
        rest = timer
    }
}
