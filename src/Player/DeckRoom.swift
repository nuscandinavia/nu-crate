import AppKit
import SwiftUI

@_silgen_name("nu_deck_fit")
private func deckFit(_ decks: UInt32, _ half: Bool, _ rows: UInt32, _ movable: UInt32, _ room: Double, _ out: UnsafeMutablePointer<DeckFit>)

struct DeckFit {
    var lane = 0.0, strip = 0.0, stems = 0.0, controls = 0.0, slider = 0.0, least = 0.0
    var mixer = Int32(0), rows = UInt32(0)
}

struct DeckSizes {
    let lane, strip, stems, controls, slider, least: CGFloat
    let mixer: Int
    let rows: [Bool]
    private let count: Int
    @MainActor init(_ count: Int, _ shape: WaveShape) {
        let wanted = SoundLayout.now, reach = SoundLayout.reachable
        let mask = { (bits: [Bool]) in bits.enumerated().reduce(UInt32(0)) { $0 | ($1.element ? 1 : 0) << UInt32($1.offset) } }
        var fit = DeckFit()
        deckFit(UInt32(count), shape == .half, mask(wanted), mask([false, reach, reach]), DeckRoom.shared.height, &fit)
        self.count = count
        (lane, strip, stems, controls, slider, least) = (fit.lane, fit.strip, fit.stems, fit.controls, fit.slider, fit.least)
        mixer = Int(fit.mixer)
        rows = (0..<3).map { fit.rows >> UInt32($0) & 1 == 1 }
    }
    var height: CGFloat { CGFloat(count) * (lane + 1) + controls }
    @MainActor var aside: Bool { rows != SoundLayout.now }
    var sound: CGFloat { CGFloat(rows.filter { $0 }.count) * SoundRows.row }
}

@MainActor final class DeckRoom: ObservableObject {
    static let shared = DeckRoom()
    @Published var height = Double.infinity
    private var watches = [NSObjectProtocol]()

    static func placed(_ frame: NSRect, in room: NSRect) -> NSRect {
        guard !room.contains(frame) else { return frame }
        let size = NSSize(width: min(frame.width, room.width), height: min(frame.height, room.height))
        return NSRect(x: min(max(frame.minX, room.minX), room.maxX - size.width),
                      y: min(max(frame.minY, room.minY), room.maxY - size.height), width: size.width, height: size.height)
    }
    func least(_ sizes: DeckSizes?) -> CGFloat { sizes.map { height < 730 ? $0.least : max(730, $0.least) } ?? min(730, max(560, height)) }

    func follow(_ window: NSWindow) {
        measure(window)
        let center = NotificationCenter.default
        for name in [NSWindow.didChangeScreenNotification, NSWindow.didEnterFullScreenNotification, NSWindow.didExitFullScreenNotification] {
            watches.append(center.addObserver(forName: name, object: window, queue: .main) { [weak self, weak window] _ in
                MainActor.assumeIsolated { if let window { self?.measure(window) } }
            })
        }
        watches.append(center.addObserver(forName: NSApplication.didChangeScreenParametersNotification, object: nil, queue: .main) { [weak self, weak window] _ in
            MainActor.assumeIsolated {
                guard let self, let window else { return }
                self.measure(window)
                DispatchQueue.main.async { [weak window] in
                    guard let window, !window.styleMask.contains(.fullScreen), let screen = window.screen else { return }
                    let next = Self.placed(window.frame, in: screen.visibleFrame)
                    if next != window.frame { window.setFrame(next, display: true) }
                }
            }
        })
    }
    private func measure(_ window: NSWindow) {
        guard let screen = window.screen ?? NSScreen.main else { return }
        let next = Double(window.styleMask.contains(.fullScreen) ? window.frame.height : screen.visibleFrame.height)
        if next > 0, next != height { height = next }
    }
}
