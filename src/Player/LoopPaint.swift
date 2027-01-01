import QuartzCore

final class LoopHandLayer: CALayer {
    private let trail = CALayer(), post = CAShapeLayer(), bar = CALayer(), core = CALayer(), grip = CALayer()

    override init() {
        super.init()
        anchorPoint = .zero
        isHidden = true
        let white = CGColor(gray: 1, alpha: 1)
        for part in [trail, post, bar, grip] {
            part.anchorPoint = .zero
            part.isHidden = true
            addSublayer(part)
        }
        trail.backgroundColor = CGColor(gray: 1, alpha: 0.07)
        post.fillColor = nil
        post.strokeColor = CGColor(gray: 0.96, alpha: 1)
        post.lineWidth = 1
        bar.backgroundColor = CGColor(gray: 0, alpha: 0.86)
        core.backgroundColor = white
        bar.addSublayer(core)
        grip.backgroundColor = white
        grip.borderColor = CGColor(gray: 0, alpha: 1)
        grip.borderWidth = 1
    }
    override init(layer: Any) { super.init(layer: layer) }
    required init?(coder: NSCoder) { fatalError() }

    func show(_ marks: LoopMarks, _ view: WaveAxis, box: CGRect?, head: CGFloat, from low: CGFloat, to high: CGFloat, overview: Bool) {
        let waiting = box == nil ? marks.start : nil, height = max(0, high - low)
        isHidden = height == 0 || waiting == nil && (box == nil || marks.edge == .none)
        guard !isHidden else { return }
        frame = CGRect(x: 0, y: low, width: view.width, height: height)
        let x = waiting.map { view.x($0) - 1 } ?? 0
        let from = max(0, x), to = min(view.width, head)
        trail.isHidden = waiting == nil || to <= from
        trail.frame = CGRect(x: from, y: 0, width: max(0, to - from), height: height)
        post.isHidden = waiting == nil || x < -8 || x > view.width
        if !post.isHidden {
            let path = CGMutablePath(), arm = overview ? 3.0 : 5
            path.move(to: CGPoint(x: x + arm, y: height - 0.5))
            path.addArc(tangent1End: CGPoint(x: x + 0.5, y: height - 0.5), tangent2End: CGPoint(x: x + 0.5, y: 0.5), radius: 2.5)
            path.addArc(tangent1End: CGPoint(x: x + 0.5, y: 0.5), tangent2End: CGPoint(x: x + arm, y: 0.5), radius: 2.5)
            path.addLine(to: CGPoint(x: x + arm, y: 0.5))
            post.path = path
        }
        let edge: CGFloat? = box.flatMap { box in
            switch marks.edge {
            case .none: nil
            case .start: box.minX + 0.5
            case .end: box.maxX - 0.5
            }
        }
        let shown = edge.map { $0 >= -2 && $0 <= view.width + 2 } ?? false
        (bar.isHidden, grip.isHidden) = (!shown, !shown || overview)
        guard shown, let edge else { return }
        let width: CGFloat = overview ? 2 : 3
        bar.frame = CGRect(x: edge - width / 2 - 1, y: 0, width: width + 2, height: height)
        core.frame = bar.bounds.insetBy(dx: 1, dy: 0)
        let tall: CGFloat = min(22, height * 0.34)
        grip.frame = CGRect(x: edge - 4.5, y: (height - tall) / 2, width: 9, height: tall)
        grip.cornerRadius = 4.5
    }
}
