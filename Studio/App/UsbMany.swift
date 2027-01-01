import AppKit
import Combine
import StudioKit
import SwiftUI

struct UsbLead: Decodable, Equatable {
    var key: String, root: String, name: String
}

struct UsbGroupOrder: Encodable {
    let library: UsbOrder.Source?
    let edited: [String]
    var tracks: [Song]
    let drives: [UsbOrder]

    init(_ orders: [UsbOrder]) {
        var seen = Set<String>()
        library = orders.first?.library
        edited = Set(orders.flatMap(\.edited)).sorted()
        tracks = orders.flatMap(\.tracks).filter { seen.insert($0.id).inserted }
        drives = orders.map { order in
            var order = order
            order.songs = order.tracks.map(\.id)
            (order.tracks, order.library, order.edited) = ([], nil, [])
            return order
        }
    }
}

struct UsbAnswer: Decodable {
    let drive: Int
    let done: Result<UsbSeen, UsbStop>?
    private enum Key: CodingKey { case drive, done }
    init(from decoder: Decoder) throws {
        let box = try decoder.container(keyedBy: Key.self)
        drive = try box.decode(Int.self, forKey: .drive)
        guard box.contains(.done) else { done = nil; return }
        done = if let stop = try? box.decode(UsbStop.self, forKey: .done) { .failure(stop) } else { .success(try box.decode(UsbSeen.self, forKey: .done)) }
    }
}

extension UsbKeep {
    static func together(_ order: UsbGroupOrder, _ line: ExportLine, _ report: @escaping @Sendable (Int, ExportProgress) -> Void,
                         _ ended: @escaping @Sendable (Int, Result<UsbSeen, UsbStop>) -> Void) async {
        let covers = FileManager.default.temporaryDirectory.appendingPathComponent("nu-usb-covers-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: covers) }
        var order = order, open = Set(order.drives.indices)
        order.tracks = Self.covers(order.tracks, in: covers)
        let decoder = JSONDecoder()
        var stop = UsbStop(error: "The update stopped unexpectedly. Read the USB again", canceled: false, kind: nil)
        do {
            let last = try await ExportTool.follow(["--together"], order, line) { data in
                guard let answer = try? decoder.decode(UsbAnswer.self, from: data) else { return }
                if let done = answer.done {
                    open.remove(answer.drive)
                    ended(answer.drive, done)
                } else if let step = try? decoder.decode(ExportProgress.self, from: data) { report(answer.drive, step) }
            }
            if let said = try? decoder.decode(UsbStop.self, from: last) { stop = said }
        } catch { stop = UsbStop(error: error.localizedDescription, canceled: false, kind: nil) }
        for drive in open.sorted() { ended(drive, .failure(stop)) }
    }
}

@MainActor final class UsbRun: ObservableObject, Identifiable {
    enum End { case ready(UsbSeen), canceled, failed(String), ejected }
    let id: String, url: URL, name: String
    let progress = UsbProgress()
    @Published var end: End?
    @Published var stuck: String?
    var mark: UInt64 = 0
    init(_ id: String, _ url: URL, _ name: String) {
        (self.id, self.url, self.name) = (id, url, name)
        progress.step = ExportProgress(stage: "reading")
    }
    var ready: Bool { if case .ready = end { true } else { false } }
    var ejected: Bool { if case .ejected = end { true } else { false } }
}

@MainActor final class UsbRound: ObservableObject {
    enum Stage { case idle, running, done }
    struct Member: Identifiable {
        let url: URL, usb: UsbModel
        var id: String { url.path }
        @MainActor var stick: UsbStick? { usb.sync.stick }
    }
    private struct Brought { var lists = Set<String>(), songs = [String](), without = Set<String>(), back = Set<String>() }

    let lib: Library
    let solo: UsbModel
    @Published var usb: UsbModel
    @Published private(set) var members = [Member]()
    @Published private(set) var ticked = Set<String>()
    @Published private(set) var stage = Stage.idle
    @Published private(set) var runs = [UsbRun]()
    @Published var asking = false
    private var volumes = [UsbVolume]()
    private var settled = Set<String>(), fresh = Set<String>()
    private var own = [String: UsbChoice](), brought = [String: Brought]()
    private var follows = Set<AnyCancellable>(), watches = [String: AnyCancellable]()
    private var spreading = false, touched = false
    private var line: ExportLine?

    init(_ solo: UsbModel) {
        (lib, self.solo, usb) = (solo.lib, solo, solo)
        solo.objectWillChange.sink { [weak self] _ in self?.objectWillChange.send() }.store(in: &follows)
        solo.$phase.removeDuplicates().dropFirst().filter { $0 == .idle }.receive(on: RunLoop.main).sink { [weak self] _ in self?.arrange() }.store(in: &follows)
    }

    var many: Bool { usb !== solo }
    var ejected: Bool { stage == .done && runs.allSatisfy(\.ejected) }

    func appear() {
        if ejected { (stage, runs) = (.idle, []) }
        guard stage == .idle else { return }
        arrange()
        solo.appear()
    }
    func gone(_ root: URL) {
        volumes.removeAll { $0.url.path == root.path }
        solo.gone(root)
        if let run = runs.first(where: { $0.url.path == root.path }), run.ready { run.end = .ejected; objectWillChange.send() }
        arrange()
    }
    func arrange(_ found: [UsbVolume]) { volumes = found; arrange() }

    private func arrange() {
        guard stage == .idle, solo.phase == .idle else { return }
        if !lib.previews { volumes = UsbVolume.mounted() }
        let here = Set(volumes.map(\.url.path)), place = solo.location?.path
        if place.map(here.contains) == false { return forget(members.filter { !here.contains($0.id) }) }
        guard volumes.count > 1 else {
            let left = many || solo.location == nil
            forget(members)
            usb = solo
            if left, let one = volumes.first { solo.inspect(one.url) }
            return
        }
        let shown = many ? members.first { $0.usb === usb }?.id : place
        forget(members.filter { !here.contains($0.id) })
        for volume in volumes where !members.contains(where: { $0.id == volume.url.path }) { join(volume.url) }
        if solo.location != nil { solo.clear() }
        usb = (members.first { $0.id == shown } ?? rows.first ?? members[0]).usb
    }
    private func join(_ url: URL) {
        let member = Member(url: url, usb: .member(lib))
        member.usb.heed = { [weak self] new in self?.heard(url.path, new) }
        let read = member.usb.$reading.removeDuplicates().filter { !$0 }.receive(on: RunLoop.main).sink { [weak self] _ in self?.first() }
        let change = member.usb.objectWillChange.sink { [weak self] _ in self?.objectWillChange.send() }
        watches[member.id] = AnyCancellable { read.cancel(); change.cancel() }
        members.append(member)
        member.usb.inspect(url)
    }
    private func forget(_ left: [Member]) {
        for member in left {
            member.usb.heed = nil
            member.usb.seeing?.cancel()
            watches[member.id] = nil
            member.usb.clear()
            ticked.remove(member.id)
            settled.remove(member.id)
            fresh.remove(member.id)
        }
        let gone = Set(left.map(\.id))
        members.removeAll { gone.contains($0.id) }
    }

    func open(_ url: URL) {
        if let member = members.first(where: { $0.id == url.path }) {
            if solo.location != nil { solo.clear() }
            usb = member.usb
        } else { solo.inspect(url) }
        if volumes.count > 1 { arrange() }
    }
    func browse() {
        solo.browse()
        guard let place = solo.location else { return }
        if members.contains(where: { $0.id == place.path }) { solo.clear(); open(place) } else { usb = solo }
    }
    func format(_ node: String) {
        if many {
            let place = usb.location
            solo.clear()
            if let place, place.path == node {
                forget(members.filter { $0.usb === usb })
                solo.location = place
            }
        }
        usb = solo
        solo.beginFormat(node)
    }

    func name(_ member: Member) -> String {
        let name = member.stick?.name ?? member.usb.destination?.name ?? member.url.lastPathComponent
        return members.contains { $0.id != member.id && ($0.stick?.name ?? $0.url.lastPathComponent) == name } ? member.url.lastPathComponent : name
    }
    var rows: [Member] {
        let sorted = members.sorted { $0.url.lastPathComponent.localizedStandardCompare($1.url.lastPathComponent) == .orderedAscending }
        let leads = sorted.filter { partner($0) == nil }
        return leads.flatMap { first in [first] + sorted.filter { member in partner(member) != nil && lead(member) == first.stick?.key } }
    }
    func shown(_ member: Member) -> Bool { member.usb === usb }
    func show(_ member: Member) { usb = member.usb }

    private func member(key: String) -> Member? { members.first { $0.stick?.key == key } }
    func lead(_ member: Member) -> String {
        var at = member
        for _ in 0..<members.count {
            guard let like = at.stick?.like else { break }
            guard let next = self.member(key: like.key) else { return like.root }
            at = next
        }
        return at.stick?.key ?? at.id
    }
    private func partner(_ member: Member) -> Member? {
        let key = lead(member)
        return key == member.stick?.key ? nil : self.member(key: key)
    }
    func original(_ member: Member) -> Member? {
        guard let key = member.stick?.key, let first = members.first(where: { $0.stick?.key == key }), first.id != member.id else { return nil }
        return first
    }
    private func mates(_ member: Member) -> [Member] {
        let key = lead(member)
        return members.filter { $0.usb.sync.on && lead($0) == key }
    }
    func sameAs(_ member: Member) -> String? {
        member.stick?.like.map { like in self.member(key: like.key).map(name) ?? like.name }
    }
    func offers(_ member: Member) -> [Member] {
        guard let key = member.stick?.key, original(member) == nil else { return [] }
        return rows.filter { $0.id != member.id && $0.usb.sync.on && original($0) == nil && $0.stick?.key != key && (lead($0) != key || member.stick?.like?.key == $0.stick?.key) }
    }

    func link(_ member: Member, to other: Member?) {
        guard let key = member.stick?.key, other?.stick?.key != member.stick?.like?.key else { return }
        if let other, let to = other.stick {
            if member.stick?.like == nil { own[key] = member.usb.choice }
            member.usb.sync.stick?.choice.like = to.key
            member.usb.sync.stick?.like = UsbLead(key: to.key, root: lead(other), name: to.name)
            other.usb.store()
            fresh.insert(member.id)
            quietly { member.usb.adopt(other.usb.choice) }
            tick([member.id, other.id])
        } else {
            member.usb.sync.stick?.choice.like = nil
            member.usb.sync.stick?.like = nil
            fresh.remove(member.id)
            if let before = own.removeValue(forKey: key) { quietly { member.usb.adopt(before) } }
        }
        for each in members where each.stick?.like != nil { each.usb.sync.stick?.like?.root = lead(each) }
        member.usb.store()
        for each in mates(member) where each.id != member.id { follow(each, member) }
        bring()
    }
    private func quietly(_ body: () -> Void) {
        let before = spreading
        spreading = true
        body()
        spreading = before
    }
    private func follow(_ member: Member, _ other: Member) {
        let (a, b) = (member.usb.choice, other.usb.choice)
        guard a.lists != b.lists || a.songs != b.songs || a.without != b.without else { return }
        quietly { member.usb.adopt(b) }
    }
    private func heard(_ id: String, _ new: Bool) {
        guard !spreading, let member = members.first(where: { $0.id == id }), member.usb.sync.on else { return }
        let others = mates(member).filter { $0.id != id }
        if new {
            if let live = others.first(where: { $0.stick?.key == lead(member) }) ?? others.first { follow(member, live) }
            settle(member)
        } else { others.forEach { follow($0, member) } }
    }

    private func settle(_ member: Member) {
        if settled.insert(member.id).inserted, original(member) == nil {
            let key = member.stick?.key
            if member.stick?.choice.permit == true || member.stick?.like != nil || members.contains(where: { $0.stick?.like != nil && lead($0) == key }) { ticked.insert(member.id) }
            if let up = partner(member), up.usb.sync.on { ticked.insert(up.id) }
        }
        bring()
    }
    private func first() {
        guard ticked.isEmpty, !touched, !members.contains(where: \.usb.reading), let first = rows.first(where: \.usb.sync.on) else { return }
        ticked.insert(first.id)
        bring()
    }
    private func tick(_ ids: [String]) {
        ticked.formUnion(ids)
        settled.formUnion(ids)
        bring()
    }
    func toggle(_ member: Member) {
        if ticked.remove(member.id) == nil { ticked.insert(member.id) }
        settled.insert(member.id)
        touched = true
        bring()
    }
    private func bring() {
        guard !solo.sent.isEmpty || !solo.withheld.isEmpty || !solo.asked.isEmpty else { return }
        for (key, group) in Dictionary(grouping: members.filter { $0.usb.sync.on }, by: lead) {
            let on = group.contains { ticked.contains($0.id) }, usb = group[0].usb
            if on, brought[key] == nil {
                var new = Brought()
                new.lists = solo.asked.subtracting(usb.selected)
                new.songs = solo.sent.filter { !usb.sync.songs.contains($0) }
                new.without = Set(solo.withheld).subtracting(usb.leftOut)
                new.back = usb.leftOut.intersection(solo.sent)
                brought[key] = new
                var next = usb.choice
                next.lists += new.lists
                next.songs = usb.sync.songs + new.songs
                next.without = usb.leftOut.union(new.without).subtracting(new.back).sorted()
                quietly { group.forEach { $0.usb.adopt(next) } }
            } else if !on, let old = brought.removeValue(forKey: key) {
                var next = usb.choice
                next.lists.removeAll(where: old.lists.contains)
                next.songs.removeAll(where: old.songs.contains)
                next.without = usb.leftOut.subtracting(old.without).union(old.back).sorted()
                quietly { group.forEach { $0.usb.adopt(next) } }
            }
        }
    }

    private func paths(_ member: Member) -> [[String]: String] {
        guard let stick = member.stick, let tree = member.usb.destination?.tree else { return [:] }
        let known = Set(stick.matched.values.map(String.init))
        return Dictionary(tree.rows.filter { !$0.folder && !known.contains($0.id) }.map { ($0.path, $0.id) }) { a, _ in a }
    }
    func extra(_ member: Member) -> [String] {
        guard let up = partner(member), !up.usb.reading, up.usb.sync.on, !member.usb.reading else { return [] }
        let theirs = paths(up)
        return paths(member).filter { theirs[$0.key] == nil && !member.usb.sync.drop.contains($0.value) }.map(\.value).sorted()
    }
    func absent(_ member: Member) -> Int {
        guard let up = partner(member), !up.usb.reading, up.usb.sync.on, !member.usb.reading else { return 0 }
        let ours = paths(member)
        return paths(up).filter { ours[$0.key] == nil }.count
    }
    func clean(_ member: Member) {
        member.usb.sync.drop.formUnion(extra(member))
        member.usb.foresee()
    }

    func state(_ member: Member) -> String {
        let usb = member.usb
        if usb.reading { return "Reading…" }
        if let first = original(member) { return "A copy of \(name(first)). Format it first" }
        guard usb.sync.on else { return usb.destination?.blocked ?? (usb.sync.problem.isEmpty ? usb.status.isEmpty ? "Not available" : usb.status : usb.sync.problem) }
        if !usb.sync.problem.isEmpty { return usb.sync.problem }
        guard let seen = usb.sync.seen, !usb.sync.reading else { return "Comparing…" }
        if seen.short > 0 { return "Needs \(seen.short.formatted(.byteCount(style: .file))) more room" }
        return usb.sync.stick?.empty == true && usb.plan.songs.isEmpty ? UsbKeep.fresh : seen.line
    }
    var chosen: [Member] { rows.filter { ticked.contains($0.id) && original($0) == nil } }
    var going: [Member] { chosen.filter(\.usb.updates) }
    var waits: Bool { chosen.contains { $0.usb.reading || $0.usb.sync.reading } }
    var ready: Bool { stage == .idle && !waits && !going.isEmpty }
    var button: String { going.count == 1 && !waits ? "Update \(name(going[0]))" : chosen.count == 1 ? "Update \(name(chosen[0]))" : "Update \(count(waits || going.isEmpty ? chosen.count : going.count, "USB"))" }
    var stuck: [Member] {
        chosen.filter { member in !member.usb.reading && (!member.usb.sync.on || !member.usb.sync.problem.isEmpty || (member.usb.sync.seen?.short ?? 0) > 0) }
    }
    var summary: String {
        if stage != .idle { return stage == .running ? "Keep \(runs.count == 1 ? "the USB" : "the USBs") connected" : "" }
        guard !chosen.isEmpty else { return "No USB chosen" }
        if waits { return "Comparing…" }
        if going.isEmpty { return stuck.isEmpty ? "Up to date" : "Nothing to update" }
        if going.count == 1 { return state(going[0]) }
        let bytes = going.reduce(Int64(0)) { $0 + ($1.usb.sync.seen?.bytes ?? 0) }
        return bytes > 0 ? "\(bytes.formatted(.byteCount(style: .file))) in all" : "\(count(going.count, "USB")) to update"
    }
    var message: String {
        if stage != .idle { return "" }
        if !stuck.isEmpty, !going.isEmpty { return "\(stuck.map(name).formatted(.list(type: .and).locale(Locale(identifier: "en_US")))) \(stuck.count == 1 ? "is" : "are") left out" }
        guard let shown = members.first(where: shown), let note = ([shown.usb.status] + (shown.usb.destination?.library.warnings ?? [])).first(where: { !$0.isEmpty }) else { return "" }
        return "\(name(shown)): \(note)"
    }

    var heading: (String, String)? {
        guard stage != .idle, let first = runs.first else { return nil }
        let done = stage == .done, ready = runs.filter { $0.ready || $0.ejected }.count
        return (runs.count == 1 ? first.name : count(runs.count, "USB"), !done ? "Updating" : ejected ? "Ejected" : ready == runs.count ? "Updated" : ready == 0 ? "Not updated" : "\(ready.formatted()) updated")
    }
    private func asks(_ member: Member) -> Bool {
        member.stick?.choice.permit != true || fresh.contains(member.id) && (member.usb.sync.seen?.removed ?? 0) > 0
    }
    var question: String {
        let names = going.filter { fresh.contains($0.id) && ($0.usb.sync.seen?.removed ?? 0) > 0 }
            .map { "\(name($0)) becomes the same as \(sameAs($0) ?? "its partner"), so \(count($0.usb.sync.seen?.removed ?? 0, "track")) \($0.usb.sync.seen?.removed == 1 ? "leaves" : "leave") it." }
        let paired = going.contains { $0.stick?.paired == true } ? ["The history import from a USB waits until the update is done."] : []
        let one = going.count == 1
        return (names + ["Only what differs is written. \(one ? "The USB's" : "Each USB's") own history, playlists and files stay, and a copy of its library is kept on this Mac."] + paired).joined(separator: " ")
    }
    func ask() {
        guard ready else { return }
        if going.contains(where: asks) { asking = true } else { start() }
    }
    func allow() {
        asking = false
        let new = going.filter { $0.stick?.choice.permit != true }
        for member in new { member.usb.sync.stick?.choice.permit = true }
        let notes = new.compactMap { member in member.stick.map { ($0.key, member.usb.choice) } }
        Task {
            await Task.detached { notes.forEach { UsbKeep.save($0.0, $0.1) } }.value
            start()
        }
    }
    func start() {
        guard ready, !lib.exportBusy else { return }
        let all = going.compactMap { member in member.usb.order(member.usb.sync.seen?.token).map { (UsbRun(member.id, member.url, name(member)), $0) } }
        guard !all.isEmpty else { return }
        let order = UsbGroupOrder(all.map(\.1)), line = ExportLine(), runs = all.map(\.0), places = runs.map(\.url)
        (self.runs, self.line, stage) = (runs, line, .running)
        lib.exportBusy = true
        Task {
            await Task.detached(priority: .utility) {
                await UsbKeep.together(order, line) { drive, step in
                    DispatchQueue.main.async { if runs.indices.contains(drive) { runs[drive].progress.step = step } }
                } _: { drive, done in
                    guard places.indices.contains(drive) else { return }
                    let mark = UsbEject.mark(places[drive])
                    DispatchQueue.main.async { runs[drive].mark = mark; runs[drive].finish(done) }
                }
            }.value
            await withCheckedContinuation { next in DispatchQueue.main.async { next.resume() } }
            self.line = nil
            stage = .done
            lib.exportBusy = false
        }
    }
    func cancel() {
        runs.forEach { $0.progress.stopping = true }
        line?.cancel()
        objectWillChange.send()
    }
    func eject(_ chosen: [UsbRun]) {
        for run in chosen where run.ready {
            Task {
                let (url, mark, name) = (run.url, run.mark, run.name)
                do { try await Task.detached { try UsbEject.run(url, mark, name: name) }.value; run.end = .ejected }
                catch { if FileManager.default.fileExists(atPath: run.url.path) { run.stuck = error.localizedDescription } else { run.end = .ejected } }
                objectWillChange.send()
            }
        }
    }
    func pose(_ runs: [UsbRun]) { (stage, self.runs) = (.running, runs) }
    func back() {
        (stage, runs) = (.idle, [])
        (fresh, brought, own) = ([], [:], [:])
        let old = Set(members.map(\.id))
        arrange()
        for member in members where old.contains(member.id) { member.usb.inspect(member.url) }
    }
}

extension UsbRun {
    func finish(_ done: Result<UsbSeen, UsbStop>) {
        end = switch done {
        case .success(let seen): .ready(seen)
        case .failure(let stop): stop.canceled ? .canceled : .failed(stop.localizedDescription)
        }
    }
}

extension UsbModel {
    static func member(_ lib: Library) -> UsbModel {
        wanted = ""
        let usb = UsbModel(lib, view: false)
        usb.grouped = true
        return usb
    }
    func adopt(_ other: UsbChoice) {
        sync.songs = other.songs
        sync.tree = shelves(other.songs)
        let leaves = Set(local.rows.filter { !$0.folder && !$0.item.unavailable }.map(\.id))
        let ticks = Set(other.lists).union(other.songs.isEmpty ? [] : [UsbSync.songs]).intersection(leaves), without = Set(other.without)
        if leftOut != without { leftOut = without }
        if selected != ticks { selected = ticks } else { choose() }
    }
    func store() {
        guard !lib.previews || UsbKeep.apart != nil, let key = sync.stick?.key else { return }
        let choice = choice
        sync.stick?.choice = choice
        Task.detached(priority: .utility) { UsbKeep.save(key, choice) }
    }
    func alone() {
        sync.stick?.choice.like = nil
        sync.stick?.like = nil
        store()
        foresee()
    }
}

struct UsbRows: View {
    @ObservedObject var round: UsbRound
    private static let line: CGFloat = 52, most: CGFloat = 5

    var body: some View {
        let rows = round.rows
        ScrollView {
            VStack(spacing: 1) { ForEach(rows) { row in UsbRow(round: round, member: row) } }.padding(.vertical, 8).padding(.horizontal, 12)
        }.scrollBounceBehavior(.basedOnSize).frame(height: min(CGFloat(rows.count), Self.most + 0.5) * (Self.line + 1) + 15)
        Rule()
    }
}

private struct UsbRow: View {
    let round: UsbRound
    let member: UsbRound.Member
    @State private var hover = false

    var body: some View {
        let on = round.ticked.contains(member.id), shown = round.shown(member), same = round.sameAs(member), name = round.name(member), offers = round.offers(member)
        HStack(spacing: 4) {
            Button { round.toggle(member) } label: {
                Image(systemName: on ? "checkmark.square.fill" : "square").font(.system(size: 15)).foregroundStyle(on ? Theme.ink : Theme.tertiary)
                    .frame(width: 34, height: 52).contentShape(Rectangle())
            }.disabled(round.original(member) != nil).accessibilityLabel("Update \(name)").accessibilityValue(on ? "Selected" : "Unselected")
            Button { round.show(member) } label: {
                VStack(alignment: .leading, spacing: 3) {
                    Text(name).font(Theme.text(13.5, .medium)).foregroundStyle(on || shown ? Theme.ink : Theme.secondary).lineLimit(1)
                    Text(round.state(member)).font(Theme.text(12.5)).foregroundStyle(Theme.tertiary).monospacedDigit().lineLimit(1)
                }.frame(maxWidth: .infinity, minHeight: 52, alignment: .leading).contentShape(Rectangle())
            }.accessibilityAddTraits(shown ? .isSelected : []).accessibilityHint("Shows what is on it")
            if same != nil || !offers.isEmpty {
                Menu {
                    Toggle("Own playlists", isOn: Binding { same == nil } set: { _ in round.link(member, to: nil) })
                    if let same, !offers.contains(where: { $0.stick?.key == member.stick?.like?.key }) { Toggle("Same as \(same)", isOn: .constant(true)) }
                    ForEach(offers) { other in
                        Toggle("Same as \(round.name(other))", isOn: Binding { member.stick?.like?.key == other.stick?.key } set: { _ in round.link(member, to: other) })
                    }
                } label: {
                    HStack(spacing: 6) {
                        Text(same.map { "Same as \($0)" } ?? "Own playlists").lineLimit(1)
                        Image(systemName: "chevron.down").font(.system(size: 9, weight: .semibold))
                    }.font(Theme.text(12.5, .medium)).foregroundStyle(same == nil ? Theme.tertiary : Theme.ink).padding(.horizontal, 10).frame(height: 34).contentShape(Rectangle())
                }.menuStyle(.button).menuIndicator(.hidden).buttonStyle(.plain).fixedSize().accessibilityLabel("What \(name) gets").accessibilityValue(same.map { "Same as \($0)" } ?? "Own playlists")
            }
        }.padding(.trailing, 4)
            .background(RoundedRectangle(cornerRadius: 7, style: .continuous).fill(hover ? Theme.hover : .clear))
            .overlay(RoundedRectangle(cornerRadius: 7, style: .continuous).strokeBorder(shown ? Theme.ink.opacity(0.46) : .clear))
            .onHover { hover = $0 }
    }
}

struct UsbPairNotes: View {
    @ObservedObject var round: UsbRound

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            if !round.many, let like = round.usb.sync.stick?.like {
                UsbNotice(text: "Always the same as \(like.name)", blocks: false) { Button { round.usb.alone() } label: { Text("Use own playlists") } }
            } else if let member = round.members.first(where: round.shown), let same = round.sameAs(member) {
                let extra = round.extra(member), absent = round.absent(member)
                if !extra.isEmpty {
                    UsbNotice(text: "\(count(extra.count, "playlist")) here \(extra.count == 1 ? "is" : "are") not on \(same)", blocks: false) { Button { round.clean(member) } label: { Text("Remove") } }
                }
                if absent > 0 { UsbNotice(text: "\(count(absent, "playlist")) on \(same) \(absent == 1 ? "comes" : "come") from another library and \(absent == 1 ? "stays" : "stay") only there", blocks: false) {} }
            }
        }.padding(.horizontal, 22)
    }
}

struct UsbRunsView: View {
    @ObservedObject var round: UsbRound

    private var title: String {
        let runs = round.runs, ready = runs.filter { $0.ready || $0.ejected }.count
        if round.stage == .running { return runs.first?.progress.stopping == true ? "Stopping…" : "Updating \(runs.count == 1 ? runs[0].name : count(runs.count, "USB"))" }
        if round.ejected { return runs.count == 1 ? "\(runs[0].name) is ejected" : "You can unplug them now" }
        if ready == runs.count { return runs.count == 1 ? "\(runs[0].name) is ready" : "\(count(ready, "USB")) are ready" }
        if ready > 0 { return "\(ready.formatted()) of \(count(runs.count, "USB")) \(ready == 1 ? "is" : "are") ready" }
        return runs.contains { if case .failed = $0.end { true } else { false } } ? "Not updated" : "Update canceled"
    }
    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                Text(title).font(Theme.brand(19)).lineLimit(1).padding(.bottom, 14)
                ForEach(round.runs) { run in UsbRunLine(round: round, run: run, progress: run.progress, live: round.stage == .running) }
                if round.stage == .done {
                    HStack(spacing: 10) {
                        if round.runs.contains(where: \.ready) { Button { round.eject(round.runs) } label: { Label(round.runs.filter(\.ready).count > 1 ? "Eject all" : "Eject", systemImage: "eject").outline(true) } }
                        if !round.ejected { Button { round.back() } label: { Text("Back").outline() } }
                    }.padding(.top, 22)
                }
            }.frame(width: 440).padding(.vertical, 24).frame(maxWidth: .infinity)
        }.scrollBounceBehavior(.basedOnSize).restsInCenter().frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

private struct UsbRunLine: View {
    let round: UsbRound
    @ObservedObject var run: UsbRun
    @ObservedObject var progress: UsbProgress
    let live: Bool

    private var symbol: String? {
        switch run.end {
        case nil: nil
        case .ready, .ejected: "checkmark"
        case .canceled: "minus"
        case .failed: "exclamationmark"
        }
    }
    private var text: String {
        if let stuck = run.stuck { return stuck }
        switch run.end {
        case .ready(let seen): return [seen.line, seen.note].compactMap { $0 }.joined(separator: "\n")
        case .ejected: return "You can unplug it now"
        case .canceled: return "Canceled. It is as it was."
        case .failed(let why): return why
        case nil: break
        }
        let step = progress.step, n = step.total > 0 ? " \(min(step.total, step.done + 1).formatted()) of \(step.total.formatted())" : ""
        switch step.stage {
        case "reading": return "Reading"
        case "preparing": return "Checking tracks" + n
        case "converting": return "Converting to AIFF" + n
        case "verifying": return "Verifying the library"
        case "writing": return "Writing"
        default: return "Collecting audio" + n
        }
    }
    var body: some View {
        let part = progress.step.part.formatted(.percent.precision(.fractionLength(0)))
        HStack(alignment: .top, spacing: 12) {
            ZStack {
                if let symbol {
                    Image(systemName: symbol).font(.system(size: 11, weight: .bold)).foregroundStyle(run.ready || run.ejected ? Theme.ink : Theme.secondary)
                        .frame(width: 24, height: 24).overlay(Circle().strokeBorder(run.ready || run.ejected ? Theme.ink : Theme.tertiary, lineWidth: 1.5))
                } else { UsbMark(height: 18).foregroundStyle(Theme.secondary) }
            }.frame(width: 24, height: 24).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 8) {
                HStack(alignment: .firstTextBaseline) {
                    Text(run.name).font(Theme.text(14, .medium)).lineLimit(1)
                    Spacer(minLength: 8)
                    if run.end == nil { Text(part).font(Theme.text(13.5, .medium)).monospacedDigit() }
                }
                if run.end == nil { UsbBar(part: progress.step.part) }
                Text(text).font(Theme.text(12.5)).foregroundStyle(Theme.secondary).monospacedDigit().fixedSize(horizontal: false, vertical: true)
            }.padding(.top, 3)
            if live, run.ready { SmallButton("eject", "Eject \(run.name)", on: false) { round.eject([run]) } }
        }.padding(.vertical, 12).frame(minHeight: 70, alignment: .top).overlay(alignment: .bottom) { Rule() }
            .accessibilityElement(children: live && run.ready ? .contain : .ignore).accessibilityLabel(run.name).accessibilityValue(run.end == nil ? "\(part). \(text)" : text)
    }
}

struct UsbManyFoot: View {
    @ObservedObject var round: UsbRound
    let details: () -> Void
    var body: some View { HStack(spacing: 12) { parts }.padding(.horizontal, 22).frame(height: 69) }
    @ViewBuilder private var parts: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(round.summary).font(Theme.text(13.5, .medium)).monospacedDigit()
            if !round.message.isEmpty {
                Button(action: details) { Text(round.message).font(Theme.text(12.5)).foregroundStyle(Theme.secondary).lineLimit(1) }.accessibilityHint("Shows the full message")
            }
        }
        Spacer(minLength: 5)
        switch round.stage {
        case .idle:
            Button { round.ask() } label: { Text(round.button).lineLimit(1).frame(maxWidth: 280).fixedSize().outline(round.ready) }.disabled(!round.ready)
                .alert(round.button + "?", isPresented: $round.asking) {
                    Button("Cancel", role: .cancel) {}
                    Button("Update") { round.allow() }
                } message: { Text(round.question) }
        case .running:
            let stopping = round.runs.first?.progress.stopping == true
            Button { round.cancel() } label: { Text(stopping ? "Stopping…" : "Cancel").outline() }.disabled(stopping)
        case .done: EmptyView()
        }
    }
}
