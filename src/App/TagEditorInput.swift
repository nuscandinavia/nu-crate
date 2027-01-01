import AppKit
import StudioKit
import SwiftUI

final class TagInput: NSTextField, NSTextFieldDelegate {
    final class Cell: NSTextFieldCell {
        var room: CGFloat = 13
        private func inner(_ frame: NSRect) -> NSRect {
            var frame = frame
            frame.origin.x += 12
            frame.size.width -= 12 + room
            if wraps { return frame.insetBy(dx: 0, dy: 8) }
            let tall = ceil(font.map { $0.ascender - $0.descender + $0.leading } ?? 16)
            return NSRect(x: frame.minX, y: frame.minY + ((frame.height - tall) / 2).rounded(.down), width: frame.width, height: tall)
        }
        override func drawInterior(withFrame frame: NSRect, in view: NSView) { super.drawInterior(withFrame: inner(frame), in: view) }
        override func edit(withFrame frame: NSRect, in view: NSView, editor: NSText, delegate: Any?, event: NSEvent?) {
            super.edit(withFrame: inner(frame), in: view, editor: editor, delegate: delegate, event: event)
        }
        override func select(withFrame frame: NSRect, in view: NSView, editor: NSText, delegate: Any?, start: Int, length: Int) {
            super.select(withFrame: inner(frame), in: view, editor: editor, delegate: delegate, start: start, length: length)
        }
    }

    override class var cellClass: AnyClass? { get { Cell.self } set {} }
    override var canBecomeKeyView: Bool { false }
    weak var sheet: TagSheet?
    var field = ""

    override func becomeFirstResponder() -> Bool {
        let done = super.becomeFirstResponder()
        if done {
            if let editor = currentEditor() as? NSTextView {
                editor.drawsBackground = false
                editor.insertionPointColor = .white
                editor.selectedTextAttributes = [.backgroundColor: NSColor(white: 1, alpha: 0.28)]
            }
            sheet?.enter(field)
        }
        return done
    }

    func controlTextDidChange(_ note: Notification) { sheet?.type(currentEditor()?.string ?? stringValue, in: field) }
    func controlTextDidEndEditing(_ note: Notification) { sheet?.leave(field) }

    func control(_ control: NSControl, textView: NSTextView, doCommandBy command: Selector) -> Bool {
        guard let sheet, !textView.hasMarkedText() else { return false }
        switch command {
        case #selector(insertTab(_:)):
            sheet.take()
            sheet.step(1)
        case #selector(insertBacktab(_:)): sheet.step(-1)
        case #selector(insertNewline(_:)): if sheet.picked == nil || !sheet.take() { sheet.save() }
        case #selector(moveDown(_:)) where !sheet.rows.isEmpty: sheet.pick(1)
        case #selector(moveUp(_:)) where !sheet.rows.isEmpty: sheet.pick(-1)
        case #selector(cancelOperation(_:)): window?.makeFirstResponder(nil)
        default: return false
        }
        return true
    }
}

struct TagEntry: NSViewRepresentable {
    let sheet: TagSheet
    let field, text, prompt: String
    let room: CGFloat

    func makeNSView(context: Context) -> TagInput {
        let view = TagInput()
        (view.sheet, view.field, view.delegate) = (sheet, field, view)
        view.isBordered = false
        view.isBezeled = false
        view.drawsBackground = false
        view.focusRingType = .none
        view.isEditable = true
        view.isSelectable = true
        view.textColor = NSColor(white: 0.96, alpha: 1)
        view.font = field == "comment" || field == "title" || TagField.all[field]?.source != nil ? .systemFont(ofSize: 13.5) : .monospacedDigitSystemFont(ofSize: 13.5, weight: .regular)
        let wraps = field == "comment"
        view.usesSingleLineMode = !wraps
        view.cell?.wraps = wraps
        view.cell?.isScrollable = !wraps
        view.lineBreakMode = wraps ? .byWordWrapping : .byClipping
        view.setContentHuggingPriority(.defaultLow, for: .horizontal)
        view.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        view.setContentCompressionResistancePriority(.defaultLow, for: .vertical)
        return view
    }
    func updateNSView(_ view: TagInput, context: Context) {
        sheet.views.setObject(view, forKey: field as NSString)
        view.setAccessibilityLabel(TagField.all[field]!.label + (sheet.several ? " for " + trackCount(sheet.ids.count) : ""))
        view.setAccessibilityPlaceholderValue(prompt)
        if let cell = view.cell as? TagInput.Cell, cell.room != room { cell.room = room; view.needsDisplay = true }
        if let editor = view.currentEditor() {
            if editor.string != text {
                editor.string = text
                editor.selectedRange = NSRange(location: (text as NSString).length, length: 0)
            }
        } else if view.stringValue != text { view.stringValue = text }
    }
    func sizeThatFits(_ proposal: ProposedViewSize, nsView: TagInput, context: Context) -> CGSize? {
        CGSize(width: proposal.width ?? 120, height: proposal.height ?? 34)
    }
}

struct TagList: NSViewRepresentable {
    @ObservedObject var sheet: TagSheet

    final class Host: NSHostingView<TagRows> {
        override func resetCursorRects() { addCursorRect(bounds, cursor: .arrow) }
        override var acceptsFirstResponder: Bool { false }
    }
    func makeNSView(context: Context) -> Host {
        let host = Host(rootView: TagRows(sheet: sheet))
        host.safeAreaRegions = []
        host.sizingOptions = []
        sheet.area = host
        return host
    }
    func updateNSView(_ host: Host, context: Context) { sheet.area = host }
}

struct TagRows: View {
    @ObservedObject var sheet: TagSheet
    @State private var over: Int?

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: 10, style: .continuous)
        VStack(spacing: 0) {
            ForEach(Array(sheet.rows.enumerated()), id: \.offset) { at, row in
                Button { sheet.take(at) } label: {
                    HStack(spacing: 8) {
                        Text(row.title).foregroundStyle(row.quiet ? Theme.secondary : Theme.ink).lineLimit(1)
                        Spacer(minLength: 0)
                        if at == 0, sheet.lead, sheet.picked == nil || sheet.picked == 0 { Text("Tab").font(Theme.text(11.5, .medium)).foregroundStyle(Theme.tertiary) }
                    }
                    .padding(.horizontal, 7).frame(height: TagSheet.row)
                    .background(RoundedRectangle(cornerRadius: 6, style: .continuous).fill(sheet.picked == at || over == at ? StudioInk.hover : .clear))
                    .contentShape(Rectangle())
                }.onHover { over = $0 ? at : over == at ? nil : over }.accessibilityLabel(row.title).accessibilityAddTraits(sheet.picked == at ? .isSelected : [])
            }
        }
        .padding(TagSheet.edge).frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        .background(shape.fill(.black)).overlay(shape.strokeBorder(StudioInk.edge))
        .font(.system(size: 13.5)).monospacedDigit().buttonStyle(.plain).preferredColorScheme(.dark)
    }
}

struct TagKeys: NSViewRepresentable {
    let sheet: TagSheet

    final class Listener: NSView {
        weak var sheet: TagSheet?
        private var monitor: Any?
        override func hitTest(_ point: NSPoint) -> NSView? { nil }
        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            if let monitor { NSEvent.removeMonitor(monitor) }
            monitor = window == nil ? nil : NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] event in
                nonisolated(unsafe) let key = event
                return MainActor.assumeIsolated { self?.handle(key) == true } ? nil : event
            }
        }
        private func handle(_ event: NSEvent) -> Bool {
            guard let window, event.window === window, window.attachedSheet == nil, !(window.firstResponder is NSTextView), let sheet else { return false }
            let flags = event.modifierFlags.intersection([.shift, .command, .option, .control])
            switch event.keyCode {
            case 48 where flags.subtracting(.shift).isEmpty: sheet.step(flags.isEmpty ? 1 : -1)
            case 36 where flags.isEmpty, 76 where flags.isEmpty: if !event.isARepeat { sheet.save() }
            default: return false
            }
            return true
        }
        deinit { if let monitor { NSEvent.removeMonitor(monitor) } }
    }
    func makeNSView(context: Context) -> Listener { let view = Listener(); view.sheet = sheet; return view }
    func updateNSView(_ view: Listener, context: Context) {}
}
