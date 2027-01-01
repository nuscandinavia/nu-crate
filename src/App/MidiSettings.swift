import SwiftUI
import StudioKit
import UniformTypeIdentifiers

struct MidiSettings: View, SettingsPane {
    let lib: Library
    @ObservedObject var center = MidiCenter.shared
    @AppStorage(MidiCenter.key) private var enabled = true
    @State private var shown = ""
    @State private var page: MidiCenter.Page?
    @State private var pick = MidiPick()
    @State private var moved: String?

    static let groups = [("deck", "Deck"), ("tempo", "Tempo and key"), ("jog", "Jog wheel"), ("hotcue", "Cues"), ("loop", "Loops"), ("jump", "Beat jump"),
                                 ("mixer", "Mixer"), ("browser", "Browser"), ("grid", "Grid"), ("view", "View"), ("headphone", "Headphones"), ("mic", "Booth and mic"), ("effect", "Effects"), ("stem", "Stems"), ("record", "Recording")]
    private static let forms = [("twos", "1 / 127"), ("sign", "1 / 65"), ("offset", "65 / 63"), ("position", "Position")]

    private var full: String { pick.full(center.commands) }
    private var control: MidiCenter.Control? { page?.controls.first { $0.command == full && $0.layer == pick.layer } }
    private var ready: Bool { center.devices.contains { $0.mapping != nil } }
    private func connected(_ name: String) -> Bool { center.hands?.connected(name) ?? false }

    var body: some View {
        Group {
            HStack(spacing: 14) {
                Text("MIDI controllers").accessibilityHidden(true)
                Spacer()
                Toggle("MIDI controllers", isOn: $enabled).toggleStyle(.switch).labelsHidden().onChange(of: enabled) { center.setEnabled(enabled) }
            }.frame(minHeight: 29)
            Group {
                if !enabled { note("Off · no MIDI device opened") }
                else if center.trouble { note("CoreMIDI not responding · switch off and on to retry") }
                else if center.devices.isEmpty { note("No controller connected") }
                else { ForEach(center.devices) { one in device(one); wheel(one) } }
            }
            if enabled, ready { row("Last message", spoken: true) { heard } }
            divider()
            mapping
            if remark.count > 41 { told.fixedSize(horizontal: false, vertical: true) }
            VStack(spacing: 0) {
                HStack(spacing: 10) {
                    StudioSegments(label: "Deck", values: [1, 2, 3, 4, 0], value: $pick.deck) { $0 == 0 ? "Active" : "\($0)" }
                    StudioSegments(label: "Layer", values: [false, true], value: $pick.shift) { $0 ? "With Shift" : "Normal" }
                    Spacer(minLength: 0)
                    all
                }.padding(12)
                Rule()
                MidiPicture(commands: center.commands, controls: page?.controls ?? [], moved: moved, learning: center.learning.on, pick: $pick).padding(16)
                Rule()
                strip
            }
            .overlay(RoundedRectangle(cornerRadius: 12, style: .continuous).strokeBorder(center.learning.on ? StudioInk.second : StudioInk.edge).allowsHitTesting(false))
            .padding(.top, 8)
        }
        .onAppear {
            center.open(lib)
            center.watch(true)
            follow()
            if let want = MidiPick.wanted { (pick, MidiPick.wanted) = (want, nil) }
        }
        .onDisappear { center.watch(false) }
        .onChange(of: center.revision) { follow() }
        .onChange(of: center.devices) { if !center.learning.on { follow() } }
        .onChange(of: shown) {
            center.stopLearning()
            page = center.page(shown)
        }
        .onChange(of: pick) { center.stopLearning() }
        .onChange(of: center.last) { flash(center.last.command) }
        .preference(key: CrateHandlesEscapeKey.self, value: center.learning.on || center.measuring != nil)
        .background {
            if center.learning.on {
                Button("Stop learning") { center.stopLearning() }.keyboardShortcut(.cancelAction).opacity(0).accessibilityHidden(true)
            } else if center.measuring != nil {
                Button("Stop calibrating") { center.measured(false) }.keyboardShortcut(.cancelAction).opacity(0).accessibilityHidden(true)
            }
        }
    }

    private var origin: String {
        guard let page else { return "" }
        let from = page.from == "rekordbox" ? "Layout from Rekordbox" : page.from == "djay" ? "Layout from djay" : ""
        let start = from.isEmpty ? page.about : from + (page.own ? ", modified" : "")
        let tried = page.from.isEmpty && !page.builtin || page.own || page.id == "generic" || center.used.contains(page.id)
        return [tried ? "" : "Untested", start, tried ? "" : "Corrections below with Learn"].filter { !$0.isEmpty }.joined(separator: " · ")
    }

    private var remark: String { center.note.isEmpty ? origin : center.note }
    private var told: some View { Text(remark).font(Theme.text(13)).foregroundStyle(center.note.isEmpty ? Theme.tertiary : Theme.ink) }

    private func follow() {
        if !center.mappings.contains(where: { $0.id == shown }) {
            shown = center.devices.compactMap(\.mapping).first ?? center.mappings.first?.id ?? ""
        }
        let next = center.page(shown)
        if next != page { page = next }
    }
    private func flash(_ command: String?) {
        guard let command else { return }
        moved = command
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.35) { if moved == command { moved = nil } }
    }
    private func title(_ id: String) -> String { center.mappings.first { $0.id == id }?.name ?? "Unknown controller" }

    private func device(_ device: MidiCenter.Device) -> some View {
        let mapping = center.mapping(for: device)
        return row(device.name, spoken: true) {
            if mapping == nil {
                Button {
                    if let made = center.create(device.name, match: device.name) {
                        center.use(made, for: device)
                        shown = made
                    }
                } label: { Text("Set up").outline() }
            }
            StudioChoice(label: "Mapping for \(device.name)", values: (mapping == nil ? [""] : []) + center.mappings.map(\.id),
                         value: Binding(get: { mapping ?? "" }, set: { if !$0.isEmpty { center.use($0, for: device); shown = $0 } }), title: title)
            Toggle(device.name, isOn: Binding(get: { device.mapping != nil }, set: { center.switchDevice(device, $0) }))
                .toggleStyle(.switch).labelsHidden().disabled(mapping == nil)
        }
    }

    private func turns(_ device: MidiCenter.Device) -> Bool {
        device.mapping.flatMap { center.page($0) }?.controls.contains { $0.kind == "jog" } ?? false
    }
    @ViewBuilder private func wheel(_ device: MidiCenter.Device) -> some View {
        if center.measuring == device {
            row("One exact full turn of a jog wheel, then Done", spoken: true) {
                Button { center.measured(false) } label: { Text("Cancel").outline() }
                Button { center.measured(true) } label: { Text("Done").outline(true) }
            }
        } else if turns(device) {
            HStack(spacing: 14) {
                Text("Jog wheels")
                Text(!center.measureNote.isEmpty ? center.measureNote : center.wheel(for: device).turn == nil ? "Estimated · not calibrated" : "Calibrated · 1.8 s per turn")
                    .font(Theme.text(13)).foregroundStyle(Theme.tertiary).lineLimit(1).minimumScaleFactor(0.85)
                Spacer(minLength: 0)
                StudioSegments(label: "Feel of the jog wheels", values: [0, 1, 2], value: Binding(get: { center.wheel(for: device).feel }, set: { center.feel($0, for: device) })) {
                    ["Light", "Normal", "Heavy"][$0]
                }
                Button { center.measure(device) } label: { Text("Calibrate").outline() }
            }.frame(minHeight: 29)
        }
    }

    @ViewBuilder private var heard: some View {
        let last = center.last
        Text([last.text.map { text in last.value.map { "\(text): \($0)" } ?? text } ?? "Waiting for input",
              last.label, last.waiting == true ? "value pending" : nil].compactMap { $0 }.joined(separator: " · "))
            .monospacedDigit().foregroundStyle(last.text == nil ? Theme.tertiary : Theme.secondary).lineLimit(1).minimumScaleFactor(0.8)
    }

    private var mapping: some View {
        let own = center.mappings.first { $0.id == shown }
        return HStack(spacing: 10) {
            Text("Mapping").font(Theme.brand(16)).accessibilityAddTraits(.isHeader)
            if remark.count <= 41 { told.lineLimit(1).minimumScaleFactor(0.85).padding(.top, 2) }
            Spacer(minLength: 0)
            if center.undoable { Button { center.undo() } label: { Text("Undo").outline() } }
            StudioChoice(label: "Mapping", values: center.mappings.map(\.id), value: $shown, title: title)
            capsule("More") {
                Button("New mapping") { if let made = center.create("My mapping") { shown = made } }
                Button("Import…") { bring() }
                Button("Export…") { export() }.disabled(shown.isEmpty)
                Divider()
                if own?.builtin == true { Button("Reset to original") { center.reset(shown) }.disabled(own?.own != true) }
                else { Button("Delete mapping") { center.reset(shown) }.disabled(own == nil) }
            }
        }.frame(minHeight: 30)
    }

    private func capsule<Items: View>(_ name: String, @ViewBuilder _ items: () -> Items) -> some View {
        Menu(content: items) {
            HStack(spacing: 6) {
                Text(name).font(.system(size: 12.5, weight: .medium))
                Image(systemName: "chevron.down").font(.system(size: 10, weight: .medium)).foregroundStyle(Theme.secondary)
            }.foregroundStyle(Theme.ink).padding(.horizontal, 12).frame(height: 30).contentShape([.interaction, .focusEffect], Capsule(style: .circular))
                .overlay(Capsule(style: .circular).strokeBorder(StudioInk.edge))
        }.menuStyle(.button).menuIndicator(.hidden).buttonStyle(.plain).fixedSize().accessibilityLabel(name)
    }

    private var all: some View {
        capsule("All commands") {
            ForEach(Self.groups, id: \.0) { group, name in
                let list = center.commands.filter { $0.group == group && connected($0.name) }
                if !list.isEmpty, group != "stem" || Stems.shared.on { Menu(name) { ForEach(list) { command in Button(command.label) { pick.name = command.name } } } }
            }
        }
    }

    private var prompt: String {
        switch center.learning.stage {
        case "move": "Move the control"
        case "right": "Turn right"
        case "left": "Stop, then turn left"
        case "clash": "Already assigned to \((center.learning.clash ?? []).joined(separator: ", "))"
        default: control?.text ?? "Not set"
        }
    }

    private var tunes: Bool { control.map { ["knob", "encoder", "jog"].contains($0.kind) } ?? false && !center.learning.on && pick.name != "layer.shift" }

    private var strip: some View {
        let learning = center.learning
        return VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 10) {
                VStack(alignment: .leading, spacing: 3) {
                    Text(pick.label(center.commands) + (pick.layer == nil ? "" : ", with Shift")).font(.system(size: 14, weight: .semibold))
                    Text(prompt).monospacedDigit().foregroundStyle(learning.on ? Theme.ink : Theme.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                }.accessibilityElement(children: .combine)
                Spacer(minLength: 0)
                if learning.on {
                    Button { center.stopLearning() } label: { Text("Cancel").outline() }
                    if learning.stage == "clash" { Button { center.bind() } label: { Text("Replace").outline(true) } }
                } else {
                    if control != nil { Button { center.unbind(full, layer: pick.layer, in: shown) } label: { Text("Remove").outline() } }
                    Button { center.learn(full, layer: pick.layer, in: shown) } label: { Text("Learn").outline(ready) }.disabled(!ready || page == nil)
                }
            }
            if let control, tunes {
                HStack(spacing: 22) {
                    flag("Reverse", control.invert) { center.tune(control, in: shown, "invert", $0) }
                    if control.kind == "knob" { flag("Soft takeover", control.takeover) { center.tune(control, in: shown, "takeover", $0) } }
                    else {
                        HStack(spacing: 10) {
                            Text("Steps").foregroundStyle(Theme.secondary)
                            StudioChoice(label: "Steps", values: Self.forms.map(\.0), value: Binding(get: { control.steps }, set: { center.tune(control, in: shown, "steps", $0) })) { id in
                                Self.forms.first { $0.0 == id }?.1 ?? id
                            }
                        }
                    }
                }.frame(height: 30)
            } else if !learning.on, !ready, !enabled || !center.devices.isEmpty { note(enabled ? "Learn requires a mapping" : "Learn requires MIDI controllers on") }
        }.padding(.horizontal, 16).frame(maxWidth: .infinity, alignment: .leading).frame(height: 104)
    }

    private func flag(_ name: String, _ on: Bool, _ set: @escaping (Bool) -> Void) -> some View {
        HStack(spacing: 10) {
            Text(name).foregroundStyle(Theme.secondary).accessibilityHidden(true)
            Toggle(name, isOn: Binding(get: { on }, set: set)).toggleStyle(.switch).labelsHidden()
        }
    }

    private func bring() {
        let panel = NSOpenPanel()
        panel.title = "Choose a controller mapping"
        panel.allowedContentTypes = [.json, .commaSeparatedText] + [UTType(filenameExtension: "djayMidiMapping")].compactMap { $0 }
        guard panel.runModal() == .OK, let file = panel.url, let made = center.bring(file) else { return }
        shown = made
    }
    private func export() {
        let panel = NSSavePanel()
        panel.title = "Export the mapping"
        panel.allowedContentTypes = [.json]
        panel.nameFieldStringValue = title(shown) + ".json"
        if panel.runModal() == .OK, let file = panel.url { center.export(shown, to: file) }
    }
}
