import Foundation

@_silgen_name("nu_studio_nearest_cue")
private func nearestCue(_ times: UnsafePointer<Double>, _ count: Int, _ at: Double) -> Int

extension Deck {
    var nearestPad: String {
        Self.letters[nearestCue(Self.letters.map { hot[$0] ?? .nan }, Self.letters.count, position)]
    }
    func edit(pad letter: String) {
        showPads = true
        NoteLesson.shared.follow(self)
        editingPad = letter
    }
}
