import AppKit
import Combine
import StudioKit

@_silgen_name("nu_updates")
private func updatesAsk(_ input: UnsafePointer<UInt8>?, _ length: Int, _ size: UnsafeMutablePointer<Int>) -> UnsafeMutablePointer<UInt8>?
@_silgen_name("nu_updates_hop")
private func updatesHop(_ input: UnsafePointer<UInt8>?, _ length: Int, _ count: Int) -> Bool

@MainActor final class Updates: ObservableObject {
    struct Offer: Decodable, Equatable {
        let version, minimum, page: String, build, size: Int, rebuilt: Bool
    }
    struct Answer: Decodable, Equatable {
        enum Kind: String, Decodable { case unknown, current, offer, skipped, needs }
        enum Result: String, Decodable { case good, broken, nothing, offline, failed }
        var on = false, state = "", kind = Kind.unknown
        var offer: Offer?, seen: Double?, go: String?, result: Result?
    }
    struct App {
        var repository, version, build, system: String
        static var here: App {
            func word(_ key: String) -> String { Bundle.main.object(forInfoDictionaryKey: key) as? String ?? "" }
            let system = ProcessInfo.processInfo.operatingSystemVersion
            return App(repository: word("NUReleases"), version: word("CFBundleShortVersionString"), build: word("CFBundleVersion"),
                       system: "\(system.majorVersion).\(system.minorVersion).\(system.patchVersion)")
        }
    }

    static var shared = Updates()
    static let key = "studio.updates", notes = "updates.state"
    static var enabled: Bool { UserDefaults.standard.object(forKey: key) as? Bool ?? true }

    @Published private(set) var now = Answer()
    @Published private(set) var checking = false
    @Published private(set) var playing = false
    @Published private(set) var said: Answer.Result?
    let app: App
    private let fetch: UpdateFetch.Call, clock: () -> Date
    private weak var lib: Library?
    private var timer: Timer?
    private var playback: AnyCancellable?
    private var request: Task<Void, Never>?

    init(_ app: App = .here, clock: @escaping () -> Date = Date.init, fetch: @escaping UpdateFetch.Call = { await UpdateFetch.get($0) }) {
        (self.app, self.clock, self.fetch) = (app, clock, fetch)
        ask(["do": "look"])
    }

    func start(_ lib: Library, after wait: Double = 12, every pace: Double = 900) {
        guard now.on else { return }
        self.lib = lib
        playback = Publishers.MergeMany(lib.units.map { $0.$playing }).receive(on: RunLoop.main).sink { [weak self] _ in
            self?.followPlayback()
        }
        followPlayback()
        timer?.invalidate()
        let next = Timer(fire: Date().addingTimeInterval(wait), interval: pace, repeats: true) { [weak self] timer in
            MainActor.assumeIsolated {
                guard let self else { return timer.invalidate() }
                self.look()
            }
        }
        next.tolerance = min(wait, pace) / 6
        RunLoop.main.add(next, forMode: .common)
        timer = next
    }

    private func followPlayback() {
        let busy = lib?.units.contains { $0.playing } == true
        guard playing != busy else { return }
        playing = busy
        if busy {
            request?.cancel()
            rest()
        }
    }

    private func look() {
        guard Self.enabled, let lib, DailyBackup.calm(lib) else { return }
        check(asked: false)
    }

    func check(asked: Bool = true) {
        followPlayback()
        guard now.on, !playing else { return }
        if request != nil {
            if asked { checking = true }
            return
        }
        ask(["do": "begin", "asked": asked])
        guard let go = now.go, let url = URL(string: go) else { return }
        (checking, said) = (asked, nil)
        request = Task {
            defer { request = nil; checking = false }
            guard !Task.isCancelled, lib?.units.contains(where: { $0.playing }) != true else { return }
            var end: [String: Any] = ["do": "end"]
            switch await fetch(url) {
            case .answer(let status, let body): (end["status"], end["body"]) = (status, String(data: body, encoding: .utf8) ?? "")
            case .offline: end["offline"] = true
            case .failed: break
            }
            guard !Task.isCancelled else { return }
            ask(end)
            said = checking ? now.result : nil
        }
    }

    func skip(_ on: Bool) { ask(["do": on ? "skip" : "unskip"]) }
    func rest() { (checking, said) = (false, nil) }

    private func ask(_ act: [String: Any]) {
        let store = UserDefaults.standard, state = store.string(forKey: Self.notes) ?? ""
        var words: [String: Any] = ["repository": app.repository, "version": app.version, "build": app.build, "system": app.system,
                                    "now": Int(clock().timeIntervalSince1970), "enabled": Self.enabled, "state": state]
        words.merge(act) { $1 }
        guard let input = try? JSONSerialization.data(withJSONObject: words),
              let found = input.withUnsafeBytes({ bytes in kernelAnswer { updatesAsk(bytes.bindMemory(to: UInt8.self).baseAddress, bytes.count, $0) } }),
              let next = try? JSONDecoder().decode(Answer.self, from: found) else { return now = Answer() }
        if next.on, next.state != state { store.set(next.state, forKey: Self.notes) }
        if next != now { now = next }
    }

    nonisolated static func allows(_ url: URL, _ count: Int) -> Bool {
        var text = url.absoluteString
        return text.withUTF8 { updatesHop($0.baseAddress, $0.count, count) }
    }
}

final class UpdateFetch: NSObject, URLSessionTaskDelegate, @unchecked Sendable {
    enum Reply: Sendable { case answer(Int, Data), offline, failed }
    typealias Call = @Sendable (URL) async -> Reply
    static let most = 64 << 10
    private var hops = 0

    static func settings() -> URLSessionConfiguration {
        let out = URLSessionConfiguration.ephemeral
        (out.httpCookieStorage, out.urlCredentialStorage, out.urlCache) = (nil, nil, nil)
        (out.httpShouldSetCookies, out.httpCookieAcceptPolicy) = (false, .never)
        out.requestCachePolicy = .reloadIgnoringLocalAndRemoteCacheData
        (out.timeoutIntervalForRequest, out.timeoutIntervalForResource, out.waitsForConnectivity) = (10, 15, false)
        out.tlsMinimumSupportedProtocolVersion = .TLSv12
        return out
    }

    private static func request(_ url: URL) -> URLRequest {
        var get = URLRequest(url: url, cachePolicy: .reloadIgnoringLocalAndRemoteCacheData, timeoutInterval: 10)
        get.httpShouldHandleCookies = false
        get.setValue("NU CRATE", forHTTPHeaderField: "User-Agent")
        get.setValue("en", forHTTPHeaderField: "Accept-Language")
        get.setValue("application/json, application/octet-stream", forHTTPHeaderField: "Accept")
        return get
    }

    static func get(_ url: URL, fixture: URLProtocol.Type? = nil) async -> Reply {
        guard fixture != nil || !CommandLine.arguments.contains("--preview"), Updates.allows(url, 0) else { return .failed }
        let configuration = settings()
        if let fixture { configuration.protocolClasses = [fixture] }
        let session = URLSession(configuration: configuration, delegate: UpdateFetch(), delegateQueue: nil)
        defer { session.invalidateAndCancel() }
        do {
            let (bytes, response) = try await session.bytes(for: request(url))
            guard let status = (response as? HTTPURLResponse)?.statusCode else { return .failed }
            guard status == 200 else { return .answer(status, Data()) }
            guard response.expectedContentLength <= Int64(most) else { return .failed }
            var body = Data()
            for try await byte in bytes {
                guard body.count < most, !Task.isCancelled else { return .failed }
                body.append(byte)
            }
            return .answer(status, body)
        } catch let error as URLError where [.notConnectedToInternet, .cannotFindHost, .dnsLookupFailed, .dataNotAllowed, .internationalRoamingOff].contains(error.code) {
            return .offline
        } catch { return .failed }
    }

    func urlSession(_ session: URLSession, task: URLSessionTask, willPerformHTTPRedirection response: HTTPURLResponse, newRequest request: URLRequest,
                    completionHandler: @escaping (URLRequest?) -> Void) {
        hops += 1
        guard let url = request.url, Updates.allows(url, hops) else { return completionHandler(nil) }
        completionHandler(Self.request(url))
    }

    func urlSession(_ session: URLSession, didReceive challenge: URLAuthenticationChallenge,
                    completionHandler: @escaping (URLSession.AuthChallengeDisposition, URLCredential?) -> Void) {
        completionHandler(challenge.protectionSpace.authenticationMethod == NSURLAuthenticationMethodServerTrust ? .performDefaultHandling : .cancelAuthenticationChallenge, nil)
    }
}
