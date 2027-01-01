import AppKit
import SwiftUI
import StudioKit

final class Canned: URLProtocol {
    enum Step { case reply(Int, Data, [String: String]), move(String), fail(URLError.Code) }
    private static let lock = NSLock()
    nonisolated(unsafe) private static var plan = [String: Step]()
    nonisolated(unsafe) private static var requests = [URLRequest]()
    static var seen: [URLRequest] { lock.withLock { requests } }
    static func reset(_ next: [String: Step]) { lock.withLock { (plan, requests) = (next, []) } }
    override class func canInit(with request: URLRequest) -> Bool { true }
    override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }
    override func stopLoading() {}
    override func startLoading() {
        let url = request.url!
        let step = Self.lock.withLock {
            Self.requests.append(request)
            return Self.plan[url.absoluteString] ?? .fail(.badURL)
        }
        switch step {
        case .reply(let status, let body, let head):
            client?.urlProtocol(self, didReceive: HTTPURLResponse(url: url, statusCode: status, httpVersion: "HTTP/1.1", headerFields: head)!, cacheStoragePolicy: .notAllowed)
            for at in stride(from: 0, to: body.count, by: 9_000) { client?.urlProtocol(self, didLoad: body[at..<min(body.count, at + 9_000)]) }
            client?.urlProtocolDidFinishLoading(self)
        case .move(let next):
            let answer = HTTPURLResponse(url: url, statusCode: 302, httpVersion: "HTTP/1.1", headerFields: ["Location": next, "Set-Cookie": "session=abc"])!
            var request = request
            request.url = URL(string: next)
            request.setValue("session=abc", forHTTPHeaderField: "Cookie")
            request.setValue("test", forHTTPHeaderField: "Authorization")
            request.setValue("test", forHTTPHeaderField: "Referer")
            client?.urlProtocol(self, wasRedirectedTo: request, redirectResponse: answer)
            client?.urlProtocol(self, didReceive: answer, cacheStoragePolicy: .notAllowed)
            client?.urlProtocolDidFinishLoading(self)
        case .fail(let code): client?.urlProtocol(self, didFailWithError: URLError(code))
        }
    }
}

@main struct UpdatesBench {
    static let source = "https://github.com/someone/nu-crate/releases/latest/download/latest.json"
    static let asset = "https://github.com/someone/nu-crate/releases/download/2027-02-14/latest.json", store = "https://release-assets.githubusercontent.com/x/latest.json?sig=a"
    static let page = "https://github.com/someone/nu-crate/releases/tag/2027-02-14"
    static let mac = Updates.App(repository: "someone/nu-crate", version: "2027-01-01", build: "1", system: "15.2.0")

    @MainActor final class Post {
        var calls = 0, reply = UpdateFetch.Reply.failed, hold = false
        func take() async -> UpdateFetch.Reply {
            calls += 1
            while hold, !Task.isCancelled { try? await Task.sleep(nanoseconds: 5_000_000) }
            return reply
        }
    }

    static func file(_ version: String = "2027-02-14", _ build: Int = 12, minimum: String = "14.0") -> Data {
        try! JSONSerialization.data(withJSONObject: ["version": version, "build": build, "minimum": minimum, "page": page, "size": 212_400_000, "sha256": String(repeating: "ab", count: 32)])
    }

    @MainActor static func main() throws {
        setvbuf(stdout, nil, _IOLBF, 0)
        let app = NSApplication.shared
        app.setActivationPolicy(.prohibited)
        app.appearance = NSAppearance(named: .darkAqua)
        precondition(CommandLine.arguments.contains("--preview"))
        let words = Array(CommandLine.arguments.drop { $0 != "--preview" }.dropFirst())
        let domain = ProcessInfo.processInfo.processName, saved = UserDefaults.standard
        saved.removePersistentDomain(forName: domain)
        defer { saved.removePersistentDomain(forName: domain) }
        Theme.registerFonts([studioURL("../Resources/NUS.woff2")])
        let f = try Fixture(12), lib = try f.library()
        off(f, lib)
        daily(f, lib)
        network(f)
        try pictures(f, lib, words[0])
        saved.removePersistentDomain(forName: domain)
        f.finish()
    }

    @MainActor static func fresh() {
        UserDefaults.standard.removeObject(forKey: Updates.notes)
        UserDefaults.standard.removeObject(forKey: Updates.key)
    }

    @MainActor static func off(_ f: Fixture, _ lib: Library) {
        let post = Post()
        f.check("no key, no update checks", !Updates.shared.now.on)
        var none = mac
        none.repository = ""
        let quiet = Updates(none, fetch: { _ in await post.take() })
        quiet.start(lib, after: 0.02, every: 0.02)
        quiet.check()
        f.wait(0.3) { false }
        f.check("and no request, not even by hand", post.calls == 0 && !quiet.checking && UserDefaults.standard.object(forKey: Updates.notes) == nil)
    }

    @MainActor static func daily(_ f: Fixture, _ lib: Library) {
        fresh()
        let post = Post()
        var now = Date()
        post.reply = .answer(200, file())
        let updates = Updates(mac, clock: { now }) { _ in await post.take() }
        lib.units[0].load(id: "1000", title: "", artist: "", key: "", genre: "", path: f.tracks[0]["path"] as! String, duration: 120, bpm: 120, first: 0, hot: [:], memory: [], protected: true)
        lib.units[0].playPause()
        updates.start(lib, after: 0.05, every: 0.05)
        updates.check()
        f.wait(0.5) { false }
        f.check("no manual or daily check while a deck plays", post.calls == 0 && updates.playing && !DailyBackup.calm(lib))
        lib.units[0].pause()
        f.wait(5) { updates.now.kind == .offer }
        f.check("once it is calm", post.calls == 1 && updates.now.offer?.version == "2027-02-14", "\(post.calls) \(updates.now)")
        f.check("the daily check says nothing", updates.said == nil)
        f.wait(0.4) { false }
        f.check("once a day", post.calls == 1, "\(post.calls)")
        now += 86_400
        f.wait(5) { post.calls == 2 }
        f.wait(0.3) { false }
        f.check("again the next day", post.calls == 2, "\(post.calls)")
        UserDefaults.standard.set(false, forKey: Updates.key)
        now += 86_400
        f.wait(0.4) { false }
        f.check("not when it is off", post.calls == 2, "\(post.calls)")
        updates.check()
        f.wait(5) { !updates.checking }
        f.check("Check now still works", post.calls == 3 && updates.said == .good, "\(post.calls) \(String(describing: updates.said))")
        UserDefaults.standard.set(true, forKey: Updates.key)
        now += 86_400
        post.reply = .offline
        f.wait(5) { post.calls == 4 }
        f.wait(0.3) { false }
        f.check("offline is silent and keeps the offer", post.calls == 4 && updates.said == nil && updates.now.kind == .offer, "\(post.calls) \(updates.now)")
        post.hold = true
        updates.check(); updates.check(); updates.check()
        f.wait(0.2) { false }
        f.check("one request at a time", post.calls == 5 && updates.checking, "\(post.calls)")
        post.hold = false
        f.wait(5) { !updates.checking }
        let next = Updates(mac, clock: { now }) { _ in await post.take() }
        f.check("the next start knows it without a request", next.now.kind == .offer && post.calls == 5)
        post.hold = true
        post.reply = .answer(404, Data())
        updates.check()
        f.wait(5) { post.calls == 6 }
        lib.units[0].playPause()
        f.wait(5) { updates.playing && !updates.checking }
        post.hold = false
        f.wait(0.2) { false }
        f.check("playback cancels a pending check and keeps the previous result", updates.playing && updates.said == nil && updates.now.kind == .offer)
        lib.units[0].pause()
        f.wait(5) { !updates.playing }
    }

    @MainActor static func network(_ f: Fixture) {
        func get(_ plan: [String: Canned.Step]) -> UpdateFetch.Reply {
            Canned.reset(plan)
            var out: UpdateFetch.Reply?
            Task { out = await UpdateFetch.get(URL(string: source)!, fixture: Canned.self) }
            f.wait(10) { out != nil }
            if out == nil { f.check("the request finished in time", false) }
            return out ?? .failed
        }
        func text(_ reply: UpdateFetch.Reply) -> String {
            switch reply {
            case .answer(let status, let body): "\(status) \(body.count)"
            case .offline: "offline"
            case .failed: "failed"
            }
        }
        let good = file(), path: [String: Canned.Step] = [source: .move(asset), asset: .move(store)]
        let whole = text(get(path.merging([store: .reply(200, good, ["Content-Type": "application/octet-stream", "Set-Cookie": "a=b"])]) { $1 }))
        f.check("two redirects on GitHub are followed", whole == "200 \(good.count)" && Canned.seen.count == 3, "\(whole) \(Canned.seen.count)")
        let first = Canned.seen.first?.allHTTPHeaderFields ?? [:]
        print("     headers:", first.sorted { $0.key < $1.key }.map { "\($0.key): \($0.value)" }.joined(separator: " · "))
        f.check("a plain user agent and a bodyless GET", !Canned.seen.isEmpty && Canned.seen.allSatisfy { $0.value(forHTTPHeaderField: "User-Agent") == "NU CRATE" && $0.httpMethod == "GET" && $0.httpBody == nil && $0.httpBodyStream == nil })
        f.check("no credentials, cookies or referrer on redirects", Canned.seen.count == 3 && Canned.seen.allSatisfy { request in
            ["Authorization", "Cookie", "Referer"].allSatisfy { request.value(forHTTPHeaderField: $0) == nil }
        })
        f.check("the language of the Mac stays here", Canned.seen.allSatisfy { $0.value(forHTTPHeaderField: "Accept-Language") == "en" })
        let config = UpdateFetch.settings()
        f.check("no storage or long waits", config.urlCache == nil && config.httpCookieStorage == nil && !config.httpShouldSetCookies && config.urlCredentialStorage == nil && config.timeoutIntervalForResource == 15 && !config.waitsForConnectivity)
        for away in ["https://evil.net/latest.json", "http://github.com/someone/nu-crate/latest.json", "https://raw.githubusercontent.com/latest.json"] {
            let got = text(get([source: .move(away), away: .reply(200, good, [:])]))
            f.check("no redirect to \(away.prefix(12))", got == "302 0" && !Canned.seen.contains { $0.url?.absoluteString == away }, got)
        }
        let round = text(get([source: .move(asset), asset: .move(source)]))
        f.check("a loop ends", round != "200 \(good.count)" && Canned.seen.count <= 6, "\(round) \(Canned.seen.count)")
        let big = Data(repeating: 32, count: UpdateFetch.most + 1)
        f.check("a large file is refused", text(get([source: .reply(200, big, [:])])) == "failed" && text(get([source: .reply(200, big, ["Content-Length": "\(big.count)"])])) == "failed")
        f.check("the largest one passes", text(get([source: .reply(200, big.dropLast(), [:])])) == "200 \(UpdateFetch.most)")
        f.check("other answers keep their number", text(get([source: .reply(404, good, [:])])) == "404 0" && text(get([source: .reply(500, good, [:])])) == "500 0")
        f.check("no internet is told apart", text(get([source: .fail(.notConnectedToInternet)])) == "offline" && text(get([source: .fail(.cannotFindHost)])) == "offline" && text(get([source: .fail(.timedOut)])) == "failed" && text(get([source: .fail(.serverCertificateUntrusted)])) == "failed")
        var real: UpdateFetch.Reply?
        Task { real = await UpdateFetch.get(URL(string: source)!) }
        f.wait(5) { real != nil }
        f.check("a preview never reaches the network", real.map(text) == "failed")
    }

    @MainActor static func pictures(_ f: Fixture, _ lib: Library, _ out: String) throws {
        try FileManager.default.createDirectory(atPath: out, withIntermediateDirectories: true)
        fresh()
        let post = Post(), out = out + "/updates"
        post.reply = .answer(200, file("2027-01-01", 1))
        Updates.shared = Updates(mac, fetch: { _ in await post.take() })
        Updates.shared.start(lib, after: 3600)
        let sheet = StudioSheet(lib: lib, panel: .settings).environmentObject(StudioTiming()), d = Stand(sheet, NSHostingView(rootView: sheet).fittingSize)
        func sees(_ text: String) -> Bool { says(text, in: d.rig.root) }
        func now(_ reply: UpdateFetch.Reply) {
            post.reply = reply
            d.press("Check for updates now", wait: 0.4)
        }
        d.press("About", wait: 0.6)
        d.expect("a new Mac", sees("Not checked yet") && sees("2027-01-01") && !sees("Build") && !sees("Update available"))
        d.shot(out, "start")
        now(.answer(200, file("2027-01-01", 1)))
        d.expect("up to date", sees("Up to date · Checked today") && !sees("available"))
        d.shot(out, "none")
        d.expect("nothing is cut", d.cut().isEmpty, "\(d.cut())")
        if LicenseBook.shared != nil {
            d.press("Show licenses")
            d.expect("the list opens", d.find("Hide licenses") != nil && d.rig.table != nil)
            d.press("Hide licenses")
        }
        var invalid = file().dropLast()
        invalid.append(contentsOf: Data(",\"unknown\":\"".utf8) + Data([255]) + Data("\"}".utf8))
        for (reply, line) in [(UpdateFetch.Reply.offline, "No internet connection"), (.failed, "GitHub check failed"), (.answer(200, Data("<html>".utf8)), "Release data unreadable"), (.answer(200, invalid), "Release data unreadable"), (.answer(404, Data()), "No release on GitHub")] {
            now(reply)
            d.expect("Check now: \(line)", sees(line))
        }
        d.shot(out, "missing")
        now(.answer(200, file()))
        d.expect("an update", sees("2027-02-14 available") && sees("212 MB") && sees("Update available"))
        d.shot(out, "offer")
        d.expect("nothing is cut with an update", d.cut().isEmpty, "\(d.cut())")
        let small = SettingsView(lib: lib, room: 730).environmentObject(StudioTiming()).buttonStyle(.plain)
        let short = Stand(small, NSSize(width: SettingsView.size.width, height: 600))
        short.press(short.find("About") != nil ? "About" : "About, Update available", wait: 0.4)
        d.expect("the offer and licenses fit on a smaller screen", short.failed == 0 && says("2027-02-14 available", in: short.rig.root) && says("Licenses", in: short.rig.root) && short.cut().isEmpty, "\(short.cut())")
        lib.units[0].playPause()
        d.pump(0.4)
        d.expect("no offer or mark while playing", sees("Unavailable during playback") && !sees("Update available") && !sees("2027-02-14 available"))
        lib.units[0].pause()
        d.pump(0.4)
        d.expect("the offer returns after playback", sees("2027-02-14 available") && sees("Update available"))
        d.open(.data, wait: 0.4)
        d.expect("the mark stays on the tab", sees("Update available"))
        d.shot(out, "tab")
        d.press(d.find("About") != nil ? "About" : "About, Update available", wait: 0.4)
        d.expect("the last answer is no longer said", Updates.shared.said == nil)
        d.press("Skip")
        d.expect("skipped", sees("2027-02-14 skipped") && !sees("Update available") && !sees("available"))
        d.shot(out, "skipped")
        d.press("Undo skipping 2027-02-14")
        d.expect("and back", sees("2027-02-14 available") && sees("Update available"))
        now(.answer(200, file("2027-03-01", 14, minimum: "26.0")))
        d.expect("this Mac is too old for it", sees("2027-03-01 requires macOS 26.0 or later") && !sees("Update available") && d.find("Open release page") == nil)
        d.shot(out, "needs")
        now(.answer(200, file("2027-01-01", 2)))
        d.expect("a new build of the same version", sees("2027-01-01 (2) available"))
        now(.answer(200, file()))
        d.press("Update checks")
        d.expect("the toggle is saved and hides the mark", UserDefaults.standard.object(forKey: Updates.key) as? Bool == false && !sees("Update available") && sees("2027-02-14 available"))
        d.open(.data, wait: 0.4)
        d.press("About", wait: 0.4)
        d.expect("checks stay off when the page reopens", !Updates.enabled && !sees("Update available") && sees("2027-02-14 available"))
        d.shot(out, "off")
        d.press("Update checks")
        d.expect("the mark returns when checks resume", Updates.enabled && sees("Update available"))
        d.expect("no field has the focus", !(d.rig.window.firstResponder is NSText))
        f.check("the page", d.failed == 0, "\(d.failed) failed")

        var opened = [URL]()
        let view = VStack(alignment: .leading, spacing: 10) { SettingsUpdates(updates: .shared) { opened.append($0) } }.padding(28).frame(width: 703).background(.black).foregroundStyle(.white).buttonStyle(.plain).preferredColorScheme(.dark).tint(.white)
        let one = Stand(view, NSHostingView(rootView: view).fittingSize)
        one.press("Open release page")
        f.check("the button opens the release", one.failed == 0 && opened.map(\.absoluteString) == [page], "\(opened)")
        var empty = mac
        empty.repository = ""
        Updates.shared = Updates(empty)
        let plain = Stand(sheet, d.rig.root.bounds.size)
        plain.press("About", wait: 0.6)
        f.check("without a key only the version stands there", plain.failed == 0 && says("2027-01-01", in: plain.rig.root) && plain.find("Check for updates now") == nil && plain.find("Update checks") == nil && !says("Checked", in: plain.rig.root) && !says("Checks GitHub", in: plain.rig.root))
        plain.shot(out, "without-key")
    }
}
