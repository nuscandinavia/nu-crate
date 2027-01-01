import Foundation

@inline(never) func now() -> UInt64 { clock_gettime_nsec_np(CLOCK_UPTIME_RAW) }

struct Stat {
    var v: [Double] = []
    mutating func add(_ ns: UInt64) { v.append(Double(ns) / 1e6) }
    var sorted: [Double] { v.sorted() }
    func at(_ p: Double) -> Double { let s = sorted; return s.isEmpty ? 0 : s[min(s.count - 1, Int(Double(s.count) * p))] }
    var line: String {
        String(format: "n=%d min=%.3f p50=%.3f p95=%.3f max=%.3f ms", v.count, sorted.first ?? 0, at(0.5), at(0.95), sorted.last ?? 0)
    }
}

@discardableResult func time<T>(_ s: inout Stat, _ body: () throws -> T) rethrows -> T {
    let a = now()
    let r = try body()
    s.add(now() - a)
    return r
}

func report(_ name: String, _ s: Stat) { print(name.padding(toLength: 46, withPad: " ", startingAt: 0), s.line) }

func footprint() -> Double {
    var info = task_vm_info_data_t()
    var count = mach_msg_type_number_t(MemoryLayout<task_vm_info_data_t>.size / MemoryLayout<natural_t>.size)
    let kr = withUnsafeMutablePointer(to: &info) {
        $0.withMemoryRebound(to: integer_t.self, capacity: Int(count)) { task_info(mach_task_self_, task_flavor_t(TASK_VM_INFO), $0, &count) }
    }
    return kr == KERN_SUCCESS ? Double(info.phys_footprint) / 1048576 : 0
}
