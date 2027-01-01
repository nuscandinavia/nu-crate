import AppKit
import Combine
import QuartzCore

struct LaneTie: Equatable {
    var upperBeats: Int32 = 1, lowerBeats: Int32 = 1, upperStart: Int32 = 0, lowerStart: Int32 = 0
}
private struct LaneRail {
    let width: Int
    let pixels, origin, beat, end: Double
    let lane: Int
}
@_silgen_name("nu_studio_tie")
private func findTie(_ upperScale: Double, _ lowerScale: Double, _ upperBeat: Double, _ lowerBeat: Double, _ out: UnsafeMutablePointer<LaneTie>) -> Bool
@_silgen_name("nu_studio_bond")
private func paintBond(_ wave: UnsafeMutablePointer<UInt32>, _ gap: UnsafeMutablePointer<UInt32>, _ rail: UnsafePointer<LaneRail>,
                       _ tie: UnsafePointer<LaneTie>) -> Bool

enum LaneLink: Equatable {
    case none, waiting, held, locked(LaneTie)

    init(scales: (Double, Double), beats: (Double, Double)) {
        var tie = LaneTie()
        self = findTie(scales.0, scales.1, beats.0, beats.1, &tie) ? .locked(tie) : .waiting
    }
    var holds: Bool { self == .held || tie != nil }
    var tie: LaneTie? {
        if case .locked(let tie) = self { return tie }
        return nil
    }
}

@MainActor final class LaneBonds: ObservableObject {
    @Published private(set) var links = [LaneLink]()
    private var watch = [AnyCancellable](), decks = [Deck](), due = false

    func follow(_ decks: [Deck]) {
        self.decks = decks
        watch = decks.flatMap { deck in
            [deck.objectWillChange.sink { [weak self] in MainActor.assumeIsolated { self?.soon() } },
             deck.clock.times.dropFirst().sink { [weak self] _ in MainActor.assumeIsolated { self?.update() } }]
        }
        update()
    }
    func tie(_ joint: Int) -> LaneTie? { links.indices.contains(joint) ? links[joint].tie : nil }
    private func soon() {
        guard !due else { return }
        due = true
        DispatchQueue.main.async { [weak self] in
            self?.due = false
            self?.update()
        }
    }
    private func update() {
        let next = zip(decks, decks.dropFirst()).map { $0.link(with: $1) }
        if next != links { links = next }
    }
}

final class LaneBond: CALayer {
    private let wave = CALayer(), top = CALayer(), foot = CALayer()
    private var badges = [ClosedRange<Double>]()

    override init() {
        super.init()
        for part in [self, wave, top, foot] { part.anchorPoint = .zero }
        for part in [wave, top, foot] { addSublayer(part) }
        opacity = 0
    }
    override init(layer: Any) { super.init(layer: layer) }
    required init?(coder: NSCoder) { fatalError() }

    func covers(_ x: Double) -> Bool { badges.contains { $0.contains(x) } }

    @MainActor func draw(_ input: WaveSurface, _ axis: WaveAxis, _ height: Double, _ pixels: Double) {
        let deck = input.session, grid = deck.grid, width = Int(ceil(axis.width * pixels))
        guard (1...16384).contains(width) else { return }
        let px = Double(width) / axis.width, inset = DeckPaint.inset(height), side = DeckPaint.badge(height, overview: false)
        var rows = [[UInt32]](repeating: .init(repeating: 0, count: width), count: 3)
        for (tie, lane, margin) in [(input.above, 1, 1), (input.below, 0, 2)] {
            guard var tie else { continue }
            var rail = LaneRail(width: width, pixels: px, origin: axis.x(grid.origin) * px, beat: grid.bar / 4 * axis.scale * px,
                                end: axis.x(deck.duration) * px, lane: lane)
            var through = [UInt32](repeating: 0, count: width)
            guard paintBond(&through, &rows[margin], &rail, &tie) else { continue }
            for x in 0..<width where through[x] != 0 { rows[0][x] = through[x] }
        }
        func clear(_ row: Int, _ from: Double, _ to: Double) {
            for x in stride(from: max(0, Int((from * px).rounded())), to: min(width, Int((to * px).rounded())), by: 1) { rows[row][x] = 0 }
        }
        badges = grid.flags(axis: axis, side: side, overview: false).map { ($0.2 - side / 2 - 2)...($0.2 + side / 2 + 2) }
        for badge in badges { clear(1, badge.lowerBound, badge.upperBound) }
        for cue in grid.memory { clear(0, axis.x(cue.at) - 3, axis.x(cue.at) + 3) }
        for number in grid.numbers(axis: axis, end: deck.duration) { clear(2, number.x + 3, number.x + 9 + number.wide) }
        bounds = CGRect(x: 0, y: 0, width: axis.width, height: height)
        for (part, row, low, high) in [(wave, 0, inset, height - inset), (top, 1, height - inset, height), (foot, 2, 0, inset)] {
            part.contentsScale = px
            part.contents = Self.image(&rows[row])
            part.frame = CGRect(x: 0, y: low, width: axis.width, height: high - low)
        }
    }
    private static func image(_ row: inout [UInt32]) -> CGImage? {
        let width = row.count
        return row.withUnsafeMutableBytes {
            CGContext(data: $0.baseAddress, width: width, height: 1, bitsPerComponent: 8, bytesPerRow: width * 4, space: DeckPaint.space,
                      bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)?.makeImage()
        }
    }
}

extension CALayer {
    func fade(to value: Float) {
        guard opacity != value else { return }
        let step = CABasicAnimation(keyPath: "opacity")
        step.fromValue = presentation()?.opacity ?? opacity
        step.toValue = value
        step.duration = 0.18
        step.timingFunction = CAMediaTimingFunction(name: .easeOut)
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        opacity = value
        CATransaction.commit()
        add(step, forKey: "fade")
    }
}
