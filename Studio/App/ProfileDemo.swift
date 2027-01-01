import SwiftUI
import StudioKit

struct ProfileCaption: Equatable {
    var name = "", text = ""
}

struct ProfileDemo: View {
    let profile: CueProfile
    let hot, memory, running: Bool
    @Binding var caption: ProfileCaption
    @State private var shown: Int
    @State private var play: Task<Void, Never>?
    @State private var hover: String?
    @State private var pinned: String?
    @FocusState private var focused: String?
    private let track = ProfileTrack.example
    private let plan: ProfilePlan
    private let steps: [ProfileStep]
    private static let badge = ProfileScene.badge

    init(profile: CueProfile, hot: Bool, memory: Bool, running: Bool, caption: Binding<ProfileCaption>) {
        self.profile = profile
        self.hot = hot
        self.memory = memory
        self.running = running
        _caption = caption
        plan = ProfilePlan(profile, on: .example)
        steps = profile.steps
        _shown = State(initialValue: running ? 0 : profile.steps.count)
    }

    private var lit: String? { hover ?? focused ?? pinned }

    var body: some View {
        VStack(spacing: 14) {
            ProfileScene(profile: profile, track: track, plan: plan, state: ProfileState(shown: shown, playing: play != nil, lit: lit, hot: hot, memory: memory), replay: replay)
                .frame(height: ProfileScene.counts + ProfileScene.height)
                .accessibilityElement()
                .accessibilityLabel("Example track with \(profile.name) cues")
                .accessibilityValue(steps.map(\.detail).joined(separator: " "))
                .accessibilityAction(named: "Replay") { replay() }
            structure.padding(.top, -6)
            if !profile.tints.isEmpty { tints }
            stepper
        }
        .onAppear { if running { replay() } }
        .onDisappear { play?.cancel() }
        .onChange(of: running) { if running { replay() } else { finish() } }
        .onChange(of: lit) { describe() }
        .onChange(of: shown) { describe() }
    }

    private func describe() {
        if let cue = profile.hot.first(where: { $0.slot == lit }) { caption = ProfileCaption(name: "\(cue.slot)  \(cue.title)", text: profile.rule(cue)) }
        else { caption = ProfileCaption(text: steps.indices.contains(shown - 1) && (play != nil || shown < steps.count) ? steps[shown - 1].detail : profile.summary) }
    }
    private func finish() {
        play?.cancel()
        play = nil
        shown = steps.count
        describe()
    }
    private func show(_ step: Int) {
        play?.cancel()
        play = nil
        pinned = nil
        shown = step
        describe()
    }
    private func replay() {
        play?.cancel()
        pinned = nil
        shown = 0
        play = Task {
            try? await Task.sleep(for: .milliseconds(250))
            for step in 1...max(1, steps.count) {
                if Task.isCancelled { return }
                shown = step
                try? await Task.sleep(for: .seconds(length(step)))
            }
            if Task.isCancelled { return }
            play = nil
            describe()
        }
    }
    private func length(_ step: Int) -> Double { step == 1 ? 2.1 : 1.1 + 0.28 * Double(max(3, steps[step - 1].slots.count)) }

    private func ink(_ slot: String) -> CGColor { ProfileScene.ink(slot, plan, track) }

    private var structure: some View {
        GeometryReader { area in
            let bar = area.size.width / CGFloat(track.bars), places = plan.places(profile, on: track)
            ForEach(Array(places.enumerated()), id: \.element.id) { index, place in
                let last = index + 1 == places.count
                cell(place).frame(width: CGFloat((last ? track.bars : places[index + 1].at) - place.at) * bar - (last ? 0 : 3), height: Self.tall)
                    .offset(x: CGFloat(place.at) * bar)
            }
        }.frame(height: Self.tall)
    }
    private static let tall: CGFloat = 44

    private func cell(_ place: ProfilePlace) -> some View {
        let cue = place.cue, visible = shown >= profile.step(of: cue.slot)
        return Button { pinned = pinned == cue.slot ? nil : cue.slot } label: {
            VStack(alignment: .leading, spacing: 3) {
                Text(cue.slot).font(.system(size: 11, weight: .bold))
                    .foregroundStyle(place.set ? Color.black : Theme.secondary)
                    .frame(width: Self.badge, height: Self.badge)
                    .background(place.set ? Color(cgColor: ink(cue.slot)) : .clear)
                    .overlay { if !place.set { Rectangle().strokeBorder(Theme.tertiary) } }
                Text(cue.title).font(.system(size: 10)).lineLimit(1).fixedSize()
                    .foregroundStyle(lit == cue.slot ? Theme.ink : Theme.secondary)
            }
            .padding(.leading, 6).frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .leading)
            .background(RoundedRectangle(cornerRadius: 5, style: .continuous).fill(.white.opacity(lit == cue.slot ? 0.12 : 0)).padding(3))
            .contentShape(Rectangle())
        }
        .focused($focused, equals: cue.slot)
        .onHover { hover = $0 ? cue.slot : hover == cue.slot ? nil : hover }
        .opacity(visible ? hot ? 1 : 0.45 : 0.25).animation(.easeOut(duration: 0.3), value: visible)
        .background(RoundedRectangle(cornerRadius: 7, style: .continuous).strokeBorder(.white.opacity(0.24)))
        .accessibilityLabel("Hot cue \(cue.slot), \(cue.title)").accessibilityValue(profile.rule(cue) + (place.set ? "" : " · not set"))
    }

    private var tints: some View {
        HStack(spacing: 20) {
            ForEach(profile.tints, id: \.name) { tint in
                HStack(spacing: 7) {
                    Rectangle().fill(Color(cgColor: tint.name == "pink" ? DeckPaint.pink : DeckPaint.blue)).frame(width: Self.badge, height: Self.badge)
                    Text(tint.text).font(.system(size: 12.5)).foregroundStyle(Theme.secondary)
                }
            }
            Spacer(minLength: 0)
        }.accessibilityElement(children: .ignore).accessibilityLabel("Cue colors").accessibilityValue(profile.tints.map { "\($0.name.capitalized): \($0.text == "Inst." ? "no vocals" : "vocals")" }.joined(separator: ". "))
    }

    private var stepper: some View {
        HStack(alignment: .top, spacing: 8) {
            ForEach(Array(steps.enumerated()), id: \.offset) { index, step in
                let number = index + 1, done = shown >= number, now = shown == number && (play != nil || shown < steps.count)
                Button { show(number) } label: {
                    VStack(alignment: .leading, spacing: 8) {
                        ProfileBar(done: done, time: play == nil ? 0 : length(number)).frame(height: 2)
                        Text(step.title).font(.system(size: 12.5, weight: .medium)).foregroundStyle(now ? Theme.ink : done ? Theme.secondary : Theme.tertiary)
                    }.frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
                }
                .accessibilityLabel("Step \(number), \(step.title)").accessibilityAddTraits(now ? .isSelected : [])
            }
        }
    }
}
