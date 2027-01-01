import SwiftUI
import StudioKit

struct PlayerScreen: View {
    let place: StickPlace
    @ObservedObject var stick: StickSettings
    let name: String
    let tracks: [Song]
    let known: TrackTable<TrackFacts>
    @ObservedObject private var focus = SceneFocus.shared
    @AppStorage("studio.camelot") private var camelot = true
    private static let ink = Color(white: 0.9), dim = Color(white: 0.55), line = Color(white: 0.17)
    static let height: CGFloat = 226

    private var display: PlayerSetup.Display? { stick.display }
    private var mixes: Bool { place.page == .player && ["mixing", "mixerLights"].contains(place.group) }
    private var tint: Color { stick.player.background == 0 || mixes ? Color(white: 0.035) : TrackPalette.colors[stick.player.background].opacity(0.22) }

    var body: some View {
        Group {
            switch place.page {
            case .browse: browser
            case .sort: browser.opacity(0.32).overlay(alignment: .trailing) { sorting }
            case .display: if place.group == "colors" { names } else { deck }
            case .player: if mixes { mixer } else { player }
            }
        }
        .transition(.opacity)
        .frame(maxWidth: .infinity).frame(height: Self.height)
        .background(tint).background(.black)
        .clipShape(RoundedRectangle(cornerRadius: 9, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 9, style: .continuous).strokeBorder(Color(white: 0.26)))
        .animation(SceneMotion.light, value: focus.row)
        .animation(SceneMotion.change, value: stick.settled)
        .accessibilityElement(children: .ignore)
        .accessibilityAddTraits(.isImage)
        .accessibilityLabel("Preview on the player")
        .accessibilityValue(spoken)
    }
    private var spoken: String {
        switch place.page {
        case .browse: stick.menus.cats.map(DeviceMenus.title).joined(separator: ", ")
        case .sort: stick.menus.sorts.map(DeviceMenus.title).joined(separator: ", ")
        case .display: display == nil ? "Uses the settings on the player" : "Uses your settings"
        case .player: stick.sends ? "Uses your settings" : "Uses the settings on the player"
        }
    }
    private func light(_ rows: String...) -> Double { Self.drawn.contains(focus.row) && !rows.contains(focus.row) ? SceneInk.dim : 1 }
    private static let drawn = Set(StickSettings.fields.map(\.name)).subtracting(["Language", "LCD brightness", "Display brightness", "Vinyl speed adjust"]).union(["Second column"])
    private func value(_ field: String) -> String { stick.value(field) ?? "" }
    private func title(_ field: String) -> String { stick.title(field) }
    private func on(_ field: String) -> Bool { value(field) == "on" }
    private func level(_ field: String, _ top: Double) -> Double { (Double(value(field)) ?? 0) / top }

    private func menu(_ items: [String], _ room: CGFloat) -> some View {
        let most = 12, shown = items.count > most ? Array(items.prefix(most - 1)) : items
        let high = min(23, room / CGFloat(min(most, max(1, items.count))))
        return VStack(spacing: 0) {
            ForEach(shown, id: \.self) { item in
                let first = item == items.first
                Text(DeviceMenus.title(item)).font(.system(size: min(12.5, high * 0.71), weight: first ? .semibold : .regular))
                    .foregroundStyle(first ? .black : Self.ink).lineLimit(1)
                    .padding(.horizontal, 9).frame(maxWidth: .infinity, minHeight: high, maxHeight: high, alignment: .leading)
                    .background(RoundedRectangle(cornerRadius: 3).fill(first ? Self.ink : .clear))
            }
            if items.count > most {
                Text("+\(items.count - shown.count)").font(.system(size: 12.5)).monospacedDigit().foregroundStyle(Self.dim)
                    .padding(.horizontal, 9).frame(maxWidth: .infinity, minHeight: high, maxHeight: high, alignment: .leading)
            }
        }
    }
    private var browser: some View {
        HStack(spacing: 0) {
            menu(stick.menus.cats, Self.height - 12).padding(6).frame(width: 124).frame(maxHeight: .infinity, alignment: .top).opacity(light())
            Self.line.frame(width: 1)
            VStack(spacing: 0) {
                HStack {
                    Text(name).lineLimit(1).opacity(light())
                    Spacer(minLength: 8)
                    if !stick.menus.column.isEmpty { Text(DeviceMenus.title(stick.menus.column)).foregroundStyle(Self.dim).fixedSize() }
                }.font(.system(size: 12.5, weight: .semibold)).foregroundStyle(Self.ink).padding(.horizontal, 11).frame(height: 27)
                Self.line.frame(height: 1)
                ForEach(tracks.prefix(8)) { song in
                    HStack(spacing: 10) {
                        Text(song.title).foregroundStyle(Self.ink).lineLimit(1).opacity(light())
                        Spacer(minLength: 0)
                        let extra = second(song)
                        if !extra.isEmpty {
                            Text(extra).foregroundStyle(Self.dim).lineLimit(1).monospacedDigit()
                                .frame(maxWidth: ["ARTIST", "COMMENTS", "GENRE", "ALBUM", "LABEL", "REMIXER", "ORIGINAL ARTIST"].contains(stick.menus.column) ? 130 : nil, alignment: .trailing).layoutPriority(1)
                        }
                    }.font(.system(size: 12.5)).padding(.horizontal, 11).frame(height: 24)
                }
                Spacer(minLength: 0)
            }.frame(maxWidth: .infinity)
        }
    }
    private func key(_ song: Song) -> String {
        CueKernel.label(song.key, camelot: display.map { $0.key != "classic" } ?? camelot)
    }
    private func second(_ song: Song) -> String {
        switch stick.menus.column {
        case "KEY": return key(song)
        case "BPM": return String(format: "%.1f", song.bpm)
        case "ARTIST": return song.artist
        case "ALBUM": return song.album
        case "RATING": return String(repeating: "★", count: song.rating)
        case "COMMENTS": return song.comment ?? ""
        case "GENRE": return song.genre
        case "TIME": return Self.clock(song.duration)
        case "COLOR": return song.color == 0 ? "" : stick.names[song.color - 1]
        case "LABEL": return song.label ?? ""
        case "REMIXER": return song.remixer ?? ""
        case "ORIGINAL ARTIST": return song.originalArtist ?? ""
        case "DATE ADDED": return known[song.id]?.text(.added) ?? ""
        case "BITRATE": return known[song.id]?.text(.bitrate) ?? ""
        case "DJ PLAY COUNT": return known[song.id]?.plays.map(String.init) ?? ""
        default: return ""
        }
    }
    private static func clock(_ seconds: Double) -> String { String(format: "%02d:%02d", Int(seconds) / 60, Int(seconds) % 60) }
    private var sorting: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text("Sort").font(.system(size: 12.5, weight: .semibold)).foregroundStyle(Self.dim).padding(.horizontal, 9).frame(height: 27)
            menu(stick.menus.sorts, Self.height - 45)
        }
        .padding(6).frame(width: 152).frame(maxHeight: .infinity, alignment: .top)
        .background(tint).background(.black).overlay(alignment: .leading) { Self.line.frame(width: 1) }
    }
    private var names: some View {
        HStack(spacing: 0) {
            Text("Color").font(.system(size: 12.5, weight: .semibold)).foregroundStyle(.black).padding(.horizontal, 9).frame(maxWidth: .infinity, minHeight: 23, alignment: .leading)
                .background(RoundedRectangle(cornerRadius: 3).fill(Self.ink)).padding(6).frame(width: 124).frame(maxHeight: .infinity, alignment: .top)
            Self.line.frame(width: 1)
            VStack(spacing: 0) {
                ForEach(0..<8, id: \.self) { n in
                    HStack(spacing: 10) {
                        Circle().fill(TrackPalette.colors[n + 1]).frame(width: 10, height: 10)
                        Text(stick.names[n]).font(.system(size: 12.5)).foregroundStyle(Self.ink).lineLimit(1)
                        Spacer(minLength: 0)
                    }.padding(.horizontal, 12).frame(maxHeight: .infinity)
                }
            }.padding(.vertical, 6)
        }
    }

    private func head(_ height: CGFloat) -> some View {
        let song = tracks.first
        return HStack(spacing: 10) {
            if place.page == .player {
                flag("ON AIR", on("onAir"), "On Air display")
                if value("lock") == "lock" { Image(systemName: "lock.fill").font(.system(size: 10)).opacity(light("Eject/load lock")) }
            }
            Text(song?.title ?? "").lineLimit(1).opacity(light())
            Spacer(minLength: 0)
            Text(song.map { String(format: "%.2f", $0.bpm) } ?? "").foregroundStyle(Self.dim).fixedSize().opacity(light())
            Text(display == nil ? "" : song.map(key) ?? "").fixedSize().frame(minWidth: 24, alignment: .trailing).opacity(light("Keys"))
        }.font(.system(size: 12.5, weight: .semibold)).monospacedDigit().foregroundStyle(Self.ink).padding(.horizontal, 12).frame(height: height)
    }
    private var waves: some View {
        let kind = display?.waveform, left = display?.playhead == "left"
        return GeometryReader { area in
            let wide = area.size.width, head = (wide * (left ? 0.14 : 0.5)).rounded()
            ZStack(alignment: .topLeading) {
                Canvas { g, size in PlayerWave.example.close(&g, size, kind) }.id(kind ?? "").transition(.opacity)
                    .frame(width: wide * 2).offset(x: head - wide).opacity(light("Waveform", "Waveform/phase meter"))
                Rectangle().fill(kind == nil ? Color(white: 0.55) : .white).frame(width: 2).offset(x: head - 1).opacity(light("Playhead"))
            }.frame(width: wide, alignment: .topLeading).clipped()
        }
    }
    private var whole: some View {
        let kind = display?.waveform, half = display?.overview != "full"
        return Canvas { g, size in PlayerWave.example.overview(&g, size, kind, half: half) }.id([kind ?? "", half ? "half" : "full"]).transition(.opacity)
            .overlay { GeometryReader { area in Rectangle().fill(.white).frame(width: 2).offset(x: (area.size.width * 0.34).rounded()) } }
            .opacity(light("Waveform", "Overview", "Needle lock"))
    }
    private var deck: some View {
        VStack(spacing: 0) {
            head(32)
            Self.line.frame(height: 1)
            waves.frame(maxHeight: .infinity)
            Self.line.frame(height: 1)
            whole.frame(height: 44).padding(.horizontal, 12)
        }
    }

    private func flag(_ text: String, _ on: Bool, _ rows: String...) -> some View {
        let shape = RoundedRectangle(cornerRadius: 3), lit = Self.drawn.contains(focus.row) && !rows.contains(focus.row)
        return Text(text).font(.system(size: 12.5, weight: .semibold)).monospacedDigit().foregroundStyle(on ? .black : Self.dim).fixedSize()
            .padding(.horizontal, 5).frame(height: 18).background(shape.fill(on ? Self.ink : .clear)).overlay(shape.strokeBorder(on ? .clear : Color(white: 0.3)))
            .opacity(lit ? SceneInk.dim : 1)
    }
    private var player: some View {
        VStack(spacing: 0) {
            VStack(spacing: 0) {
                head(30)
                phase.padding(.horizontal, 12).padding(.bottom, 5)
                waves.frame(maxHeight: .infinity)
                whole.frame(height: 25).padding(.horizontal, 12).overlay(alignment: .trailing) {
                    if value("needle") == "lock" { Image(systemName: "lock.fill").font(.system(size: 9)).padding(.trailing, 1).opacity(light("Needle lock")) }
                }
                divisions.padding(.horizontal, 12)
                state.padding(.horizontal, 12).frame(height: 27)
            }.opacity(0.45 + 0.55 * level("lcd", 5))
            Self.line.frame(height: 1)
            ViewThatFits(in: .horizontal) {
                panel(false)
                panel(true)
            }.padding(.horizontal, 12).frame(height: 84).overlay(alignment: .bottom) {
                Capsule().fill(.white.opacity(0.12 + 0.88 * level("disc", 2))).frame(width: 96, height: 2.5).padding(.bottom, 2).opacity(light("Disc slot illumination"))
            }.background(.black)
        }.opacity(stick.sends ? 1 : SceneInk.dim)
    }
    private var phase: some View {
        let second = value("phase") == "2", strong = value("meter") == "phase"
        return HStack(spacing: 3) {
            ForEach(0..<4, id: \.self) { n in
                VStack(spacing: 1.5) {
                    ForEach(0..<(second ? 2 : 1), id: \.self) { row in
                        Rectangle().fill(n == (row == 0 ? 1 : 2) ? Self.ink : Color(white: 0.24))
                    }
                }
            }
        }.frame(width: 120, height: 6).frame(maxWidth: .infinity).opacity(light("Phase meter", "Waveform/phase meter") * (strong ? 1 : 0.45))
    }
    private var divisions: some View {
        let phrase = value("divisions") == "phrase"
        return Canvas { g, size in
            if phrase {
                var x = 0.0
                for (part, white) in [(0.12, 0.35), (0.16, 0.6), (0.22, 0.95), (0.12, 0.45), (0.28, 0.95), (0.1, 0.35)] {
                    g.fill(Path(CGRect(x: x, y: 1, width: part * size.width - 1.5, height: 3)), with: .color(Color(white: white)))
                    x += part * size.width
                }
            } else {
                for n in 0...12 { g.fill(Path(CGRect(x: Double(n) / 12 * (size.width - 1), y: 0, width: 1, height: n % 3 == 0 ? 5 : 3)), with: .color(Color(white: 0.6))) }
            }
        }.frame(height: 5).id(phrase).transition(.opacity).opacity(light("Waveform divisions"))
    }
    private var state: some View {
        let length = tracks.first?.duration ?? 240
        return HStack(spacing: 7) {
            Text(value("time") == "elapsed" ? Self.clock(length * 0.34) : "−" + Self.clock(length * 0.66)).font(.system(size: 13, weight: .semibold)).monospacedDigit().foregroundStyle(Self.ink).fixedSize()
                .opacity(light("Time mode"))
            Spacer(minLength: 0)
            flag("Q " + title("quantizeBeat"), on("quantize"), "Quantize", "Quantize beat value")
            flag("SYNC", on("sync"), "Sync")
            flag("MT", on("master"), "Master tempo")
            Text(title("range")).font(.system(size: 12.5, weight: .semibold)).foregroundStyle(Self.ink).fixedSize().opacity(light("Tempo range"))
        }
    }
    private func panel(_ small: Bool) -> some View {
        HStack(spacing: small ? 8 : 14) {
            pads(small ? 14 : 23)
            facts.fixedSize()
            Spacer(minLength: 0)
            jog(small ? 48 : 70)
        }
    }
    private func pads(_ side: CGFloat) -> some View {
        let load = value("hotLoad"), inks = [DeckPaint.blue, DeckPaint.pink].map { Color(cgColor: $0) }
        return VStack(spacing: 5) {
            ForEach(0..<2, id: \.self) { row in
                HStack(spacing: 5) {
                    ForEach(0..<4, id: \.self) { n in
                        let shape = RoundedRectangle(cornerRadius: 3), full = load == "on" || load == "rekordbox" && row == 0
                        shape.fill(full ? (on("hotColor") ? inks[n % 2] : Color(white: 0.85)) : .clear).overlay(shape.strokeBorder(full ? .clear : Color(white: 0.35)))
                            .frame(width: side, height: side)
                    }
                }
            }
        }.opacity((0.3 + 0.7 * level("pads", 4)) * light("Hot cue auto load", "Pad/button brightness", "Hot cue color"))
    }
    private var facts: some View {
        VStack(alignment: .leading, spacing: 1) {
            fact("Auto cue", on("autoCue") ? title("cueLevel") : "Off", "Auto cue level")
            fact("Beat jump", title("jump"), "Beat jump beat value")
            fact("Play", title("playMode"), "Play mode")
            fact("Jog", title("jogMode"), "Jog mode")
        }.padding(.bottom, 5)
    }
    private func fact(_ name: String, _ text: String, _ rows: String...) -> some View {
        HStack(spacing: 6) {
            Text(name).foregroundStyle(Self.dim)
            Text(text).foregroundStyle(Self.ink)
        }.font(.system(size: 12.5)).lineLimit(1).opacity(Self.drawn.contains(focus.row) && !(rows + [name]).contains(focus.row) ? SceneInk.dim : 1)
    }
    private func jog(_ side: CGFloat) -> some View {
        let kind = value("jogDisplay")
        return ZStack {
            Circle().strokeBorder(.white.opacity(0.14 + 0.86 * level("ring", 2)), style: StrokeStyle(lineWidth: 3, dash: on("slip") ? [14, 3.5] : [])).opacity(light("Jog ring brightness", "Slip flashing"))
            if on("ringMark") { Capsule().fill(.white).frame(width: 3, height: 9).offset(y: -27).opacity(light("Jog ring indicator")) }
            Group {
                if kind == "artwork" { Circle().fill(LinearGradient(colors: [Color(white: 0.75), Color(white: 0.3)], startPoint: .top, endPoint: .bottom)) }
                else { Circle().fill(Color(white: 0.13)) }
                if kind == "info" || kind == "auto" { Text((tracks.first?.bpm ?? 128).formatted(.number.precision(.fractionLength(0)))).font(.system(size: 13, weight: .semibold)).monospacedDigit().foregroundStyle(Self.ink) }
                if kind != "info" { Rectangle().fill(.white).frame(width: 1.5, height: 9).offset(y: -15) }
            }.frame(width: 40, height: 40).opacity((0.35 + 0.65 * level("jogLcd", 5)) * light("Jog display mode", "Jog LCD brightness"))
        }.frame(width: 70, height: 70).scaleEffect(side / 70).frame(width: side, height: side)
    }

    private var mixer: some View {
        VStack(spacing: 0) {
            HStack(spacing: 0) {
                plot("Fader", "Channel fader curve", "Channel fader curve, long fader") { size in
                    curve(size, 1) { x in ["top": pow(x, 3), "bottom": 1 - pow(1 - x, 3)][value("faders")] ?? x }.opacity(light("Channel fader curve"))
                    curve(size, 0.45) { x in ["exponential": pow(x, 2.2), "smooth": x * x * (3 - 2 * x)][value("longFaders")] ?? x }.opacity(light("Channel fader curve, long fader"))
                }
                Self.line.frame(width: 1)
                plot("Crossfader", "Crossfader curve") { size in
                    ForEach([false, true], id: \.self) { right in
                        curve(size, right ? 0.55 : 1) { x in
                            let at = right ? x : 1 - x
                            return ["constant": sin(at * .pi / 2), "slow": min(1, at * 2)][value("crossfader")] ?? min(1, at * 14)
                        }.opacity(light("Crossfader curve"))
                    }
                }
                Self.line.frame(width: 1)
                plot("Talk over", "Talk over level", "Talk over mode") { size in talk(size).opacity(light("Talk over level", "Talk over mode")) }
            }
            Self.line.frame(height: 1)
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 7) { lamps; Spacer(minLength: 0); hears; adds }
                VStack(spacing: 5) {
                    HStack(spacing: 7) { lamps; Spacer(minLength: 0); hears }
                    HStack(spacing: 7) { Spacer(minLength: 0); adds }
                }.padding(.vertical, 7)
            }.padding(.horizontal, 12).frame(minHeight: 42)
        }.opacity(stick.sends ? value("mixerDisplay") == "white" ? 1 : 0.45 + 0.55 * level("mixerDisplay", 5) : SceneInk.dim)
    }
    private var lamps: some View {
        HStack(spacing: 3) {
            ForEach(0..<8, id: \.self) { n in Capsule().fill(n < 6 ? .white : Color(white: 0.3)).frame(width: 3.5, height: 11) }
        }.opacity(max(0.3, level("mixerLight", 3)) * light("Indicator brightness"))
    }
    @ViewBuilder private var hears: some View {
        flag(value("preEq") == "pre" ? "PRE EQ" : "POST EQ", value("preEq") == "pre", "Headphones pre EQ")
        flag("SPLIT", value("split") == "mono", "Headphones mono split")
    }
    @ViewBuilder private var adds: some View {
        flag("FX Q", on("fxQuantize"), "Beat FX quantize")
        flag("LOW CUT", on("lowCut"), "Mic low cut")
        flag("MIDI " + title("midi"), value("midiButton") == "trigger", "MIDI channel", "MIDI button type")
    }
    private func plot(_ name: String, _ rows: String..., @ViewBuilder drawing: @escaping (CGSize) -> some View) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(name).font(.system(size: 12.5, weight: .medium)).foregroundStyle(Self.dim).lineLimit(1).opacity(Self.drawn.contains(focus.row) && !rows.contains(focus.row) ? SceneInk.dim : 1)
            GeometryReader { area in ZStack(alignment: .topLeading) { drawing(area.size) } }
        }.padding(10).frame(maxWidth: .infinity, maxHeight: .infinity)
    }
    private func curve(_ size: CGSize, _ white: Double, _ level: @escaping (Double) -> Double) -> some View {
        SceneCurve(levels: (0...48).map { level(Double($0) / 48) }).stroke(Color(white: white), style: StrokeStyle(lineWidth: 2, lineCap: .round, lineJoin: .round)).frame(width: size.width, height: size.height)
    }
    private func talk(_ size: CGSize) -> some View {
        let low = pow(10, (Double(value("talkLevel")) ?? -18) / 20), soft = value("talkMode") != "normal"
        return HStack(alignment: .center, spacing: 2) {
            ForEach(0..<max(1, Int(size.width / 5)), id: \.self) { n in
                let at = Double(n) * 5 / size.width, inside = at > 0.3 && at < 0.75
                let edge = soft ? min(1, max(0, min(at - 0.2, 0.85 - at) / 0.14)) : inside ? 1 : 0
                Capsule().fill(inside ? Self.ink : Color(white: 0.5)).frame(width: 3, height: max(2, size.height * (0.5 + 0.45 * Self.noise(n)) * (1 - edge * (1 - low))))
            }
        }.frame(width: size.width, height: size.height, alignment: .leading)
    }

    private static func noise(_ i: Int) -> Double {
        let x = sin(Double(i) * 12.9898) * 43758.5453
        return x - floor(x)
    }
}

private struct SceneCurve: Shape {
    var levels: [Double]
    var animatableData: Points {
        get { Points(levels) }
        set { levels = newValue.all }
    }

    func path(in area: CGRect) -> Path {
        Path { p in
            for (n, level) in levels.enumerated() {
                let spot = CGPoint(x: area.width * Double(n) / Double(levels.count - 1), y: area.maxY - 1 - level * (area.height - 2))
                if n == 0 { p.move(to: spot) } else { p.addLine(to: spot) }
            }
        }
    }
    struct Points: VectorArithmetic {
        var all: [Double]
        init(_ all: [Double]) { self.all = all }
        static var zero: Points { Points([]) }
        var magnitudeSquared: Double { all.reduce(0) { $0 + $1 * $1 } }
        mutating func scale(by factor: Double) { all = all.map { $0 * factor } }
        private static func join(_ a: Points, _ b: Points, _ sum: (Double, Double) -> Double) -> Points {
            Points((0..<max(a.all.count, b.all.count)).map { sum($0 < a.all.count ? a.all[$0] : 0, $0 < b.all.count ? b.all[$0] : 0) })
        }
        static func + (a: Points, b: Points) -> Points { join(a, b, +) }
        static func - (a: Points, b: Points) -> Points { join(a, b, -) }
    }
}
