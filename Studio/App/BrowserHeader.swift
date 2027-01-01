import AppKit
import StudioKit

final class BrowserHeader: NSView {
    static let height: CGFloat = 31
    private static let reach: CGFloat = 5
    private static let orderHelp: NSString = "Playlist order", sortHelp: NSString = "Sort and columns"
    private static let coverHelp: NSString = "Sort by cover color. Grayscale first, then the color spectrum."
    private enum Spot: Equatable { case sorts, heading(BrowserColumn), edge(BrowserColumn), blank }

    var spans: BrowserSpans? { didSet { if spans != oldValue { refresh() } } }
    var offset: CGFloat = 0 { didSet { if offset != oldValue { refresh() } } }
    var order = (name: "Order", reversed: false) { didSet { if order != oldValue { refresh() } } }
    var mark: ((CGFloat?) -> Void)?
    var shaped: ((BrowserArrangement, Bool) -> Void)?
    private let lib: Library
    private weak var rows: BrowserRows?
    private var hover: Spot?
    private var ghost: (column: BrowserColumn, x: CGFloat)?
    private var sizing: BrowserColumn?

    init(_ lib: Library, _ rows: BrowserRows) {
        self.lib = lib
        self.rows = rows
        super.init(frame: .zero)
        wantsLayer = true
        layer?.masksToBounds = true
        addTrackingArea(NSTrackingArea(rect: .zero, options: [.mouseEnteredAndExited, .mouseMoved, .cursorUpdate, .activeInKeyWindow, .inVisibleRect], owner: self))
    }

    required init?(coder: NSCoder) { nil }
    override var isFlipped: Bool { true }
    override var mouseDownCanMoveWindow: Bool { false }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    private func refresh() {
        needsDisplay = true
        removeAllToolTips()
        guard let spans else { return }
        if let i = spans.columns.firstIndex(of: .art) {
            addToolTip(NSRect(x: spans.x[i] - offset, y: 0, width: spans.width[i], height: bounds.height), owner: Self.coverHelp, userData: nil)
        }
        for (help, x, width) in [(Self.orderHelp, 0, 15), (Self.sortHelp, 18, 20)] as [(NSString, CGFloat, CGFloat)] {
            addToolTip(NSRect(x: spans.x[0] + x - offset, y: 0, width: width, height: bounds.height), owner: help, userData: nil)
        }
    }

    override func setFrameSize(_ size: NSSize) {
        super.setFrameSize(size)
        refresh()
    }

    private func spot(_ x: CGFloat) -> Spot {
        guard let spans else { return .blank }
        for (i, column) in spans.columns.enumerated().reversed() where !column.fixed && abs(x - spans.edge(i)) <= Self.reach { return .edge(column) }
        guard let i = spans.x.indices.last(where: { x >= spans.x[$0] }), x < spans.edge(i) else { return .blank }
        if spans.columns[i] == .position { return x < spans.x[0] + 17 ? .heading(.position) : .sorts }
        return .heading(spans.columns[i])
    }

    private func place(_ event: NSEvent) -> CGFloat { convert(event.locationInWindow, from: nil).x + offset }

    private func track(_ event: NSEvent) {
        let next = bounds.contains(convert(event.locationInWindow, from: nil)) ? spot(place(event)) : nil
        if case .edge = next { NSCursor.resizeLeftRight.set() } else { NSCursor.arrow.set() }
        if hover != next {
            hover = next
            needsDisplay = true
        }
    }

    override func mouseEntered(with event: NSEvent) { track(event) }
    override func mouseMoved(with event: NSEvent) { track(event) }
    override func cursorUpdate(with event: NSEvent) { track(event) }

    override func mouseExited(with event: NSEvent) {
        NSCursor.arrow.set()
        settle()
    }

    func settle() {
        guard hover != nil else { return }
        hover = nil
        needsDisplay = true
    }

    override func mouseDown(with event: NSEvent) {
        if event.modifierFlags.contains(.control) { super.mouseDown(with: event); return }
        switch spot(place(event)) {
        case .sorts: sorts.popUp(positioning: nil, at: NSPoint(x: BrowserSpans.inset - offset, y: bounds.height), in: self)
        case .edge(let column): if event.clickCount == 2 { fit(column) } else { resize(column, event) }
        case .heading(let column): drag(column, event)
        case .blank: break
        }
        if let window { track(NSEvent.mouseEvent(with: .mouseMoved, location: window.mouseLocationOutsideOfEventStream, modifierFlags: [], timestamp: 0,
                                                 windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 0, pressure: 0)!) }
    }

    private func follow(_ moved: (NSEvent) -> Void) -> Bool {
        while let next = window?.nextEvent(matching: [.leftMouseDragged, .leftMouseUp, .keyDown, .keyUp]) {
            switch next.type {
            case .leftMouseUp: return true
            case .leftMouseDragged: moved(next)
            case .keyDown where next.keyCode == 53: return false
            default: NSApp.sendEvent(next)
            }
        }
        return false
    }

    private func resize(_ column: BrowserColumn, _ event: NSEvent) {
        guard let rows, let spans, let i = spans.columns.firstIndex(of: column) else { return }
        let old = rows.shape, start = place(event) - spans.width[i]
        var held = old, moved = false
        for (n, left) in spans.columns.enumerated().prefix(i) { held.resize(left, to: spans.width[n]) }
        sizing = column
        let done = follow { next in
            moved = true
            NSCursor.resizeLeftRight.set()
            var shape = held
            shape.resize(column, to: place(next) - start)
            shaped?(shape, false)
        }
        sizing = nil
        if moved { shaped?(done ? rows.shape : old, true) }
        needsDisplay = true
    }

    private func drag(_ column: BrowserColumn, _ event: NSEvent) {
        guard let rows else { return }
        let from = event.locationInWindow.x
        var gap: Int?, moved = false
        let done = follow { next in
            guard moved || abs(next.locationInWindow.x - from) >= 4, column != .position else { return }
            moved = true
            rows.nudge(convert(next.locationInWindow, from: nil).x, bounds.width)
            guard let spans, let index = spans.columns.firstIndex(of: column) else { return }
            let x = place(next)
            let slot = max(1, spans.x.indices.filter { spans.x[$0] + spans.width[$0] / 2 < x }.count)
            gap = slot == index || slot == index + 1 ? nil : slot
            ghost = (column, x)
            mark?(gap.map { ($0 < spans.x.count ? spans.x[$0] - BrowserSpans.gap / 2 : spans.edge($0 - 1)) - offset })
            needsDisplay = true
        }
        ghost = nil
        mark?(nil)
        needsDisplay = true
        guard done else { return }
        if moved {
            guard let gap else { return }
            var shape = rows.shape
            shape.move(column, to: gap > 1 ? gap - (spans.map { $0.columns.count - shape.columns.count } ?? 0) : gap)
            shaped?(shape, true)
        } else if let name = column.sort { lib.arrange(name) }
    }

    private func change(_ edit: (inout BrowserArrangement) -> Void) {
        guard var shape = rows?.shape else { return }
        edit(&shape)
        shaped?(shape, true)
    }

    private func fit(_ column: BrowserColumn) {
        guard let rows, let spans, let i = spans.columns.firstIndex(of: column) else { return }
        let label = title(column).size().width.rounded(.up) + (column == .genre || column == .color ? 12 : 0) + (column.sort == nil ? 0 : 13)
        change { shape in
            for (n, left) in spans.columns.enumerated().prefix(i) { shape.resize(left, to: spans.width[n]) }
            shape.resize(column, to: min(480, max(label, rows.fitted(column))))
        }
    }

    var sorts: NSMenu {
        let menu = NSMenu()
        for column in [.position] + BrowserColumn.menu where !column.factual || rows?.shape.columns.contains(column) == true {
            guard let name = column.sort else { continue }
            let arrow = name == order.name ? NSImage(systemSymbolName: order.reversed ? "chevron.down" : "chevron.up", accessibilityDescription: nil) : nil
            let title = column == .position ? "Playlist order" : column == .art ? "Cover color" : column.name
            menu.addItem(BrowserMenuItem(title, checked: arrow != nil, image: arrow) { [lib] in lib.arrange(name) })
        }
        menu.addItem(.separator())
        menu.addItem(BrowserMenuItem(PlayingOrder.title(lib), enabled: lib.entries.count > 1) { [lib] in lib.orderShown() })
        let item = NSMenuItem(title: "Columns", action: nil, keyEquivalent: "")
        item.submenu = columns(nil)
        menu.addItem(item)
        return menu
    }

    func columns(_ target: BrowserColumn?) -> NSMenu {
        let menu = NSMenu()
        guard let shape = rows?.shape else { return menu }
        if let target, target != .position, let i = shape.columns.firstIndex(of: target) {
            menu.addItem(BrowserMenuItem("Fit to content", enabled: !target.fixed) { [weak self] in self?.fit(target) })
            menu.addItem(BrowserMenuItem("Move left", enabled: i > 1) { [weak self] in self?.change { $0.move(target, to: i - 1) } })
            menu.addItem(BrowserMenuItem("Move right", enabled: i < shape.columns.count - 1) { [weak self] in self?.change { $0.move(target, to: i + 2) } })
            menu.addItem(.separator())
        }
        menu.addItem(BrowserMenuItem("Fit all to window", enabled: !shape.widths.isEmpty) { [weak self] in self?.change { $0.release() } })
        menu.addItem(.separator())
        for column in BrowserColumn.menu where !column.factual || !lib.catalog.facts.isEmpty || shape.columns.contains(column) {
            menu.addItem(BrowserMenuItem(column.name, checked: shape.columns.contains(column), enabled: column != .title) { [weak self] in self?.change { $0.toggle(column) } })
        }
        menu.addItem(.separator())
        menu.addItem(BrowserMenuItem("Reset columns", enabled: shape != BrowserArrangement()) { [weak self] in self?.change { $0 = BrowserArrangement() } })
        return menu
    }

    override func menu(for event: NSEvent) -> NSMenu? {
        switch spot(place(event)) {
        case .heading(let column), .edge(let column): return columns(column)
        default: return columns(nil)
        }
    }

    private func title(_ column: BrowserColumn, _ white: CGFloat = 0.59) -> NSAttributedString {
        let style = NSMutableParagraphStyle()
        style.lineBreakMode = .byTruncatingTail
        return NSAttributedString(string: column == .last && lib.past.set(lib.folder) != nil ? "Played" : column.heading, attributes: [.font: NSFont.systemFont(ofSize: 12, weight: .medium), .paragraphStyle: style,
                                                                       .foregroundColor: NSColor(white: white, alpha: 1)])
    }

    private func symbol(_ name: String, _ size: CGFloat, _ white: CGFloat, _ x: CGFloat) {
        let look = NSImage.SymbolConfiguration(pointSize: size, weight: .medium).applying(.init(paletteColors: [NSColor(white: white, alpha: 1)]))
        guard let image = NSImage(systemSymbolName: name, accessibilityDescription: nil)?.withSymbolConfiguration(look) else { return }
        image.draw(in: NSRect(x: x, y: (bounds.height - image.size.height) / 2, width: image.size.width, height: image.size.height),
                   from: .zero, operation: .sourceOver, fraction: 1, respectFlipped: true, hints: nil)
    }

    override func draw(_ dirty: NSRect) {
        guard let spans else { return }
        for (i, column) in spans.columns.enumerated() {
            let x = spans.x[i] - offset, sorted = column.sort == order.name
            let lit = hover == .heading(column) && column.sort != nil
            let white: CGFloat = ghost?.column == column ? 0.32 : sorted ? 0.96 : lit ? 0.75 : 0.59
            let text = title(column, white), size = text.size(), y = (bounds.height - size.height) / 2
            if column == .position {
                text.draw(at: NSPoint(x: x + (15 - size.width) / 2, y: y))
                symbol("arrow.up.arrow.down", 12, hover == .sorts ? 0.96 : 0.59, x + 18)
            } else if column == .art && sorted && !spans.fill {
                symbol("photo", 12, white, x + 1)
                symbol(order.reversed ? "chevron.down" : "chevron.up", 9, white, x + 19)
            } else {
                let inset: CGFloat = column == .genre || column == .color ? 12 : column == .art && !spans.fill ? 2.5 : 0
                let room = max(0, spans.width[i] - inset - (sorted ? 13 : 0)), used = min(room, size.width.rounded(.up))
                text.draw(with: NSRect(x: x + inset, y: y, width: used, height: size.height), options: .usesLineFragmentOrigin)
                if sorted { symbol(order.reversed ? "chevron.down" : "chevron.up", 9, 0.96, x + inset + used + 4) }
            }
            if hover != nil || ghost != nil || sizing != nil, !column.fixed {
                let live = hover == .edge(column) || sizing == column
                NSColor(white: live ? 0.96 : 0.26, alpha: 1).setFill()
                NSRect(x: (spans.edge(i) - offset - 0.5).rounded(), y: 8, width: 1, height: bounds.height - 16).fill()
            }
        }
        if let ghost {
            let text = title(ghost.column, 0.96), size = text.size()
            let wide = size.width.rounded(.up) + 20, x = min(max(ghost.x - offset - wide / 2, 0), bounds.width - wide)
            let box = NSRect(x: x + 0.5, y: 3.5, width: wide - 1, height: bounds.height - 7)
            let shape = NSBezierPath(roundedRect: box, xRadius: box.height / 2, yRadius: box.height / 2)
            NSColor.black.setFill()
            shape.fill()
            NSColor(white: 0.96, alpha: 1).setStroke()
            shape.stroke()
            text.draw(at: NSPoint(x: x + 10, y: (bounds.height - size.height) / 2))
        }
    }

    override func isAccessibilityElement() -> Bool { false }

    override func accessibilityChildren() -> [Any]? {
        guard let spans else { return [] }
        func cell(_ label: String, _ x: CGFloat, _ width: CGFloat, _ value: String?, _ act: (() -> Void)?, _ choose: (() -> Void)?) -> BrowserCell {
            let cell = BrowserCell()
            cell.setAccessibilityParent(self)
            cell.setAccessibilityRole(act == nil ? .staticText : .button)
            cell.setAccessibilityFrameInParentSpace(NSRect(x: x - offset, y: 0, width: width, height: bounds.height))
            cell.setAccessibilityLabel(label)
            cell.setAccessibilityValue(value)
            cell.act = act
            cell.choose = choose
            return cell
        }
        let menu = { [weak self] (column: BrowserColumn?, x: CGFloat) in
            guard let self else { return }
            (column == nil ? self.sorts : self.columns(column)).popUp(positioning: nil, at: NSPoint(x: x - self.offset, y: self.bounds.height), in: self)
        }
        return spans.columns.enumerated().flatMap { i, column -> [BrowserCell] in
            let x = spans.x[i], state = column.sort == order.name ? (order.reversed ? "Sorted descending" : "Sorted ascending") : nil
            let sort = column.sort.map { name in { [lib] in lib.arrange(name) } }
            guard column == .position else { return [cell(column.name, x, spans.width[i], state, sort) { menu(column, x) }] }
            let open = { menu(nil, x) }
            return [cell("Playlist order", x, 15, state, sort, open), cell("Sort and columns", x + 18, 18, order.name, open, open)]
        }
    }
}
