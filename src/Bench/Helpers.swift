import AppKit
import Foundation

@main struct Helpers {
    static func helper() throws {
        while let text = readLine() {
            let row = try JSONSerialization.jsonObject(with: Data(text.utf8)) as! [String: Any]
            if let songs = row["tracks"] as? [[String: Any]] {
                let ids = songs.map { $0["id"] as! String }
                let log = URL(fileURLWithPath: row["work"] as! String).appendingPathComponent("attempts")
                let past = (try? String(contentsOf: log, encoding: .utf8)) ?? ""
                try (past + ids.joined(separator: " ") + "\n").write(to: log, atomically: true, encoding: .utf8)
                if ids == ["1002", "1003"], past.split(separator: "\n").count < 8 { return }
                for id in ids {
                    if id == "1001", past.split(separator: "\n").count < 4 {
                        print(#"{"event":"stage","id":"1001","progress":0.1}"#)
                        return
                    }
                    print(#"{"event":"failed","id":"\#(id)","reason":"checked"}"#)
                }
                print(#"{"event":"done"}"#)
                return
            }
            if let path = row["path"] as? String, row["do"] as? String == "song" {
                switch path {
                case "ready":
                    print(#"{"song":"ready","book":"a","done":1,"all":2}"#)
                    print(#"{"song":"ready","book":"a","done":2,"all":2}"#)
                    print(#"{"song":"ready","book":"a","done":2,"all":2}"#)
                case "bad": print(#"{"song":"bad","failed":"disk"}"#)
                case "evict": print(#"{"song":"ready","gone":true}"#)
                case "quit": return
                default: break
                }
                fflush(stdout)
            }
        }
    }

    @MainActor static func main() throws {
        guard CommandLine.arguments.contains("--preview") else { return try helper() }
        NSApplication.shared.setActivationPolicy(.prohibited)
        let f = try Fixture(501), tool = URL(fileURLWithPath: CommandLine.arguments[0])
        let parts = URL(fileURLWithPath: ProcessInfo.processInfo.environment["NU_PARTS"]!)
        try FileManager.default.copyItem(at: parts.appendingPathComponent("Profiles"), to: f.folder.appendingPathComponent("Profiles"))
        try FileManager.default.createDirectory(at: f.folder.appendingPathComponent("Analyse"), withIntermediateDirectories: true)
        try Data(#"{"schema":1,"python":".","driver":".","profile":".","shared":[],"models":{"demucs":[]}}"#.utf8)
            .write(to: f.folder.appendingPathComponent("Analyse/engine.json"))
        setenv("NU_PARTS", f.folder.path, 1)
        UserDefaults.standard.register(defaults: [Stems.key: true])

        StudioRack.stepping = true
        Recorder.folder = f.folder.appendingPathComponent("one.wav")
        Recorder.shared.start()
        @MainActor func advances() -> Bool {
            let before = StudioRack.host
            _ = StudioRack.shared.render(32)
            return StudioRack.host != before
        }
        f.check("the failed recording prepared the offline output", !Recorder.shared.running && advances())
        f.wait(10) { !advances() }
        f.check("the output rests after a failed recording start", !advances())

        let lib = try f.library(), work = Analyses(folder: f.folder, tool: tool)
        work.start((1000...1500).map(String.init), in: lib)
        f.wait(15) { !work.running }
        let attempts = String(decoding: f.file("attempts") ?? Data(), as: UTF8.self).split(separator: "\n").map { $0.split(separator: " ") }
        f.check("the completed song stays out of the retry", attempts.first?.count == 500 && attempts.dropFirst().allSatisfy { !$0.contains("1000") }, work.issue ?? "")
        f.check("the interrupted song is retried once", attempts.filter { $0.contains("1001") }.count == 2 && work.failed["1001"] != nil)
        f.check("the remaining batch and the waiting song finish", !work.running && work.finished == 501 && work.failed["1002"] == "checked" && work.failed["1500"] == "checked")
        work.start(["1002", "1003"], in: lib)
        f.wait { !work.running }
        let count = String(decoding: f.file("attempts") ?? Data(), as: UTF8.self).split(separator: "\n").count
        f.check("a helper that never reports progress stops with both tracks available to retry",
                count == attempts.count + 2 && !work.running && work.failed["1002"] != nil && work.failed["1003"] != nil)

        let stems = Stems.shared
        stems.use(folder: f.folder.appendingPathComponent("stems"), tool: tool)
        let paths = (0..<1000).map(String.init)
        stems.prepare(paths + ["ready", "bad", "bad"])
        f.wait { stems.asked["bad"] == .failed("disk") && stems.made == 1 }
        f.check("progress, duplicate completion and failure count once", stems.making == paths.count && stems.made == 1, stems.problem ?? "")
        let start = cpu()
        var sum = 0
        for _ in 0..<100 { sum += stems.making + stems.made }
        let elapsed = cpu() - start
        f.check("reading the counters costs less than one full scan per ten reads", sum == 100100 && elapsed < 10 * scan(stems.asked), "\(elapsed) ns")
        stems.prepare(["evict", "bad"])
        f.wait { stems.asked["ready"] == nil && stems.asked["bad"] == .failed("disk") }
        f.check("eviction and retry keep the counts in sync", stems.making == paths.count + 1 && stems.made == 0)
        stems.prepare(["ready"])
        f.wait { stems.asked["ready"] == .ready }
        stems.prepare(["quit"])
        f.wait { stems.asked["quit"] == .failed("engine") }
        f.check("worker exit leaves only completed stems ready", stems.making == 0 && stems.made == 1 && stems.asked["quit"] == .failed("engine"))
        stems.cancel()
        f.check("cancel clears both counters", stems.making == 0 && stems.made == 0 && stems.asked.isEmpty)
        f.finish()
    }

    static func scan(_ asked: [String: Stems.Making]) -> UInt64 {
        let start = cpu()
        precondition(asked.values.filter { $0 == .ready }.count == 1)
        return cpu() - start
    }
}
