import Foundation

enum FirstGuides {
    @MainActor static let keys = [GridStage.key, NoteLesson.key]
    @MainActor static func arm(_ saved: UserDefaults = .standard) { keys.forEach(saved.removeObject) }
}

extension CodexLink {
    static var usable: Bool {
        SecondPass.shared.usable
    }
    static func learn() {
        guard on, !usable else { return }
        Task { await SecondPass.shared.look() }
    }
}

extension SecondPass {
    var usable: Bool {
        guard on, !signing else { return false }
        return state == .ready && !costs || (state == .ready || state == .key) && allowed
    }
}
