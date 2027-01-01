import SwiftUI

enum KeyFit { case unknown, apart, fits, locked, waits }

extension Deck {
    func toggleKeySync() {
        if keySynced {
            keySynced = false
            return followKeys()
        }
        guard loaded else { return }
        guard !isMaster else { return error = "This deck is the master" }
        guard let leader = partner else { return error = "Load a second deck first" }
        guard CueKernel.camelot(key) != nil else { return error = "This track has no key" }
        guard CueKernel.camelot(leader.key) != nil else { return error = "The master track has no key" }
        if !keyLock { toggleKeyLock() }
        keySynced = true
        error = nil
        followKeys()
    }
    func followKeys() {
        let decks = [self] + mates
        for deck in decks where deck.keySynced { deck.matchKey() }
        for deck in decks { deck.readKey() }
    }
    private var wanted: Int? {
        guard loaded, !isMaster, let leader = partner else { return nil }
        return CueKernel.match(key, now: semitones, master: leader.key, shift: leader.semitones)
    }
    private func matchKey() {
        guard let by = wanted, Double(by) != keyShift else { return }
        tune(Double(by))
    }
    private func readKey() {
        let by = wanted, next: KeyFit = keySynced ? by == nil ? .waits : .locked : by.map { $0 == semitones ? .fits : .apart } ?? .unknown
        if next != keyFit { keyFit = next }
    }
}

struct KeyLight: View, Equatable {
    let fit: KeyFit
    let hint: String
    let compact: Bool
    let action: () -> Void
    @State private var hovering = false
    nonisolated static func == (a: Self, b: Self) -> Bool { a.fit == b.fit && a.hint == b.hint && a.compact == b.compact }
    private var help: String {
        switch fit {
        case .apart: "Key sync · Click to fit the key to the master"
        case .fits: "Key sync · The key fits the master. Click to keep it that way"
        case .locked: "Key sync on · The key follows the master. Click to turn off"
        case .waits, .unknown: "Key sync on · Waits for a master. Click to turn off"
        }
    }
    private var value: String {
        switch fit {
        case .apart: "Off, the key does not fit the master"
        case .fits: "Off, the key fits the master"
        case .locked: "On"
        case .waits, .unknown: "On, waits for a master"
        }
    }
    var body: some View {
        if fit != .unknown {
            Button(action: action) {
                Group {
                    switch fit {
                    case .locked, .waits:
                        Image(systemName: "lock.fill").font(.system(size: compact ? 8.5 : 9.5, weight: .semibold))
                            .foregroundStyle(fit == .locked || hovering ? StudioInk.ink : StudioInk.quiet)
                    case .fits:
                        Circle().fill(StudioInk.ink).frame(width: 6, height: 6)
                    default:
                        Circle().strokeBorder(hovering ? StudioInk.ink : StudioInk.quiet, lineWidth: 1).frame(width: 6, height: 6)
                    }
                }
                .frame(width: 18, height: compact ? 16 : 20)
                .background(RoundedRectangle(cornerRadius: 5, style: .continuous).fill(hovering ? StudioInk.hover : .clear))
                .contentShape(Rectangle())
            }
            .onHover { hovering = $0 }
            .help(help + hint)
            .accessibilityLabel("Key sync")
            .accessibilityValue(value)
            .accessibilityAddTraits(fit == .locked || fit == .waits ? .isSelected : [])
        }
    }
}
