import AppKit
import StudioKit

/// Only the double-clicked cell creates a native editor. Other rows stay plain text.
enum BrowserField: String {
    case title = "Track title", artist = "Artist", genre = "Genre", comments = "Comments"
    case key = "Key", bpm = "BPM", release = "Release date"

    var single: Bool { self == .title || self == .bpm }

    func text(_ song: Song, camelot: Bool) -> String {
        switch self {
        case .title: return song.title
        case .artist: return song.artist
        case .genre: return song.genre
        case .comments: return song.comment ?? ""
        case .key: return CueKernel.label(song.key, camelot: camelot)
        case .bpm: return song.tempo > 0 ? song.tempo.formatted(.number.precision(.fractionLength(0...2))) : ""
        case .release: return String(song.released.prefix(10))
        }
    }

    /// Accept the browser's ISO dates, partial releases and dates pasted from RB.
    static func releaseDate(_ input: String, monthFirst: Bool = Region.monthFirst()) -> String? {
        if input.isEmpty { return "" }
        let slash = input.contains("/")
        var parts = input.split(separator: slash ? "/" : "-", omittingEmptySubsequences: false).map(String.init)
        if slash {
            guard parts.count == 3 else { return nil }
            if parts[0].count != 4 { parts = monthFirst ? [parts[2], parts[0], parts[1]] : parts.reversed() }
            parts = parts.map { $0.count == 1 ? "0" + $0 : $0 }
        }
        guard (1...3).contains(parts.count), parts[0].count == 4,
              parts.dropFirst().allSatisfy({ $0.count == 2 }),
              parts.allSatisfy({ $0.utf8.allSatisfy { (48...57).contains($0) } }) else { return nil }
        let values = parts.compactMap { Int($0) }
        guard values.count == parts.count, values[0] > 0 else { return nil }
        let date = DateComponents(year: values[0], month: values.count > 1 ? values[1] : 1,
                                 day: values.count > 2 ? values[2] : 1)
        guard date.isValidDate(in: Calendar(identifier: .gregorian)) else { return nil }
        return parts.joined(separator: "-")
    }

    @MainActor func save(_ draft: String, original: Song, ids: [String], camelot: Bool, in lib: Library) {
        let initial = text(original, camelot: camelot)
        guard draft != initial else { return }
        guard let current = lib.tracks[original.id], current.uuid == original.uuid, current.stamp == original.stamp,
              text(current, camelot: camelot) == initial else {
            lib.hint("This track changed while editing. Check the current value and try again.")
            return
        }
        let value = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        switch self {
        case .title:
            guard !value.isEmpty else { lib.hint("Title kept. A track needs one."); return }
            lib.patchInfo(id: original.id) { $0.title = value }
        case .artist:
            lib.patchInfo(ids: ids) { $0.artist = value }
        case .genre:
            OwnWords.genres(lib)
            let genre = OwnWords.genre(value)
            lib.patchInfo(ids: ids) { TrackPalette.setGenre(genre, on: &$0) }
        case .comments:
            lib.setComments(ids, draft)
        case .key:
            guard let key = value.isEmpty ? "" : CueKernel.camelot(value) else {
                lib.hint("Enter a musical key such as 8A or Am, or clear the field.")
                return
            }
            lib.patchInfo(ids: ids) { $0.key = camelot ? key : value }
        case .bpm:
            guard let bpm = DeckTempo.parse(value), (20...400).contains(bpm) else {
                lib.hint("Enter 20–400 BPM with up to two decimal places.")
                return
            }
            lib.patchInfo(id: original.id) { $0.bpm = bpm }
        case .release:
            guard let release = Self.releaseDate(value) else {
                lib.hint("Use YYYY, YYYY-MM, YYYY-MM-DD or " + (Region.monthFirst() ? "MM/DD/YYYY" : "DD/MM/YYYY") + " for the release date.")
                return
            }
            lib.patchInfo(ids: ids) { $0.released = release }
        }
    }
}

/// An explicit double click starts an edit. StudioFocusBoundary handles outside
/// clicks, including toolbar controls that normally leave the field editor active.
enum BrowserEditor {
    final class Field: NSTextField, NSTextFieldDelegate {
        var finish: ((String?) -> Void)?
        private var started = false
        private var changed = false
        override var canBecomeKeyView: Bool { false }

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            guard let window, !started else { return }
            started = true
            guard window.isKeyWindow, window.attachedSheet == nil, window.makeFirstResponder(self) else {
                DispatchQueue.main.async { [weak self] in self?.end(nil) }
                return
            }
            if let editor = currentEditor() as? NSTextView {
                editor.drawsBackground = false
                editor.backgroundColor = .clear
            }
        }

        func controlTextDidChange(_ notification: Notification) { changed = true }

        func control(_ control: NSControl, textView: NSTextView, doCommandBy command: Selector) -> Bool {
            guard !textView.hasMarkedText() else { return false }
            if command == #selector(insertNewline(_:)) {
                end(changed ? textView.string : nil)
                return true
            }
            guard command == #selector(cancelOperation(_:)) else { return false }
            end(nil)
            return true
        }

        func controlTextDidEndEditing(_ notification: Notification) {
            end(changed ? stringValue : nil)
        }

        func end(_ draft: String?) {
            guard let complete = finish else { return }
            finish = nil
            if currentEditor() != nil { window?.makeFirstResponder(nil) }
            complete(draft)
        }
    }

    static func field(_ column: BrowserField, _ value: String, _ font: NSFont, count: Int, finish: @escaping (String?) -> Void) -> Field {
        let field = Field()
        field.stringValue = value
        field.setAccessibilityLabel(count == 1 ? column.rawValue : column.rawValue + " for \(count) tracks")
        field.delegate = field
        field.finish = finish
        field.drawsBackground = false
        field.backgroundColor = .clear
        field.focusRingType = .none
        field.isBordered = false
        field.isBezeled = false
        field.usesSingleLineMode = true
        field.lineBreakMode = .byClipping
        field.font = font
        field.textColor = .labelColor
        field.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        return field
    }
}
