import Foundation
import UsageCore
import UserNotifications

/// Detects host failures that are pinned to one source and survive a retry.
/// An unreachable host carries no failed source and stays a host-health state;
/// a source-attributed failure is a parser/data problem that retrying will not
/// fix, so it must be surfaced instead of silently retaining last-good data.
struct FleetFailureTracker {
    struct Failure: Equatable, Sendable {
        let host: String
        let source: String
        let error: String
    }
    enum Event: Equatable, Sendable {
        case failed(Failure)
        case recovered(host: String, source: String)
    }
    private var pending: [String: (failure: Failure, attempt: String)] = [:]
    private(set) var active: [String: Failure] = [:]

    mutating func observe(_ hosts: [FleetHost]) -> [Event] {
        var events = [Event]()
        for h in hosts where h.included {
            guard h.state != "fresh", let source = h.failed_source_id else {
                pending[h.host_id] = nil
                if h.state == "fresh", let old = active.removeValue(forKey: h.host_id) {
                    events.append(.recovered(host: h.host_id, source: old.source))
                }
                continue
            }
            let failure = Failure(host: h.host_id, source: source, error: h.error ?? "collection_failed")
            let attempt = h.last_attempt_at ?? ""
            if active[h.host_id] == failure { continue }
            if let seen = pending[h.host_id], seen.failure == failure {
                // The same failure on a later attempt: retrying did not help.
                if seen.attempt != attempt {
                    active[h.host_id] = failure
                    pending[h.host_id] = nil
                    events.append(.failed(failure))
                }
            } else {
                pending[h.host_id] = (failure, attempt)
            }
        }
        let ids = Set(hosts.map(\.host_id))
        active = active.filter { ids.contains($0.key) }
        pending = pending.filter { ids.contains($0.key) }
        return events
    }

    static func check() throws {
        func host(_ id: String, _ state: String, source: String? = nil, attempt: String) throws -> FleetHost {
            var v: [String: Any] = ["host_id": id, "state": state, "included": true, "last_attempt_at": attempt]
            if let source { v["failed_source_id"] = source; v["error"] = "collection_failed" }
            return try JSONDecoder().decode(FleetHost.self, from: JSONSerialization.data(withJSONObject: v))
        }
        var t = FleetFailureTracker()
        let failure = Failure(host: "a", source: "s", error: "collection_failed")
        // First sighting only arms; a repeated poll of the same attempt is not a retry.
        guard try t.observe([host("a", "stale", source: "s", attempt: "1")]).isEmpty,
              try t.observe([host("a", "stale", source: "s", attempt: "1")]).isEmpty,
              try t.observe([host("a", "stale", source: "s", attempt: "2")]) == [.failed(failure)],
              try t.observe([host("a", "stale", source: "s", attempt: "3")]).isEmpty,
              // Unreachable afterwards: not proven fixed, keep the alert active.
              try t.observe([host("a", "stale", attempt: "4")]).isEmpty, t.active["a"] == failure,
              try t.observe([host("a", "fresh", attempt: "5")]) == [.recovered(host: "a", source: "s")],
              t.active.isEmpty,
              // Unreachable hosts never alert, however long they stay stale.
              try t.observe([host("b", "stale", attempt: "1")]).isEmpty,
              try t.observe([host("b", "stale", attempt: "2")]).isEmpty,
              // A failure that clears on retry never alerts.
              try t.observe([host("c", "stale", source: "s", attempt: "1")]).isEmpty,
              try t.observe([host("c", "fresh", attempt: "2")]).isEmpty,
              try t.observe([host("c", "stale", source: "s", attempt: "3")]).isEmpty,
              try t.observe([host("c", "stale", source: "other", attempt: "4")]).isEmpty,
              t.active.isEmpty
        else { throw FleetSourceError.unavailable }
    }
}

@MainActor final class FleetFailureAlert {
    static let shared = FleetFailureAlert()
    private var tracker = FleetFailureTracker()
    var hasActive: Bool { !tracker.active.isEmpty }

    func observe(_ result: CollectionResult) {
        guard case .fleet(let fleet) = result else { return }
        let events = tracker.observe(fleet.hosts)
        // Unbundled check runs have no notification center.
        guard !events.isEmpty, Bundle.main.bundleIdentifier != nil else { return }
        for event in events { post(event) }
    }

    private func post(_ event: FleetFailureTracker.Event) {
        let content = UNMutableNotificationContent()
        let host: String
        switch event {
        case .failed(let f):
            host = f.host
            content.title = "Agent Usage：\(f.host) 采集失败"
            content.body = "来源 \(f.source) 读取失败（\(f.error)），重试后仍未恢复。界面显示的是上次成功的数据。"
        case .recovered(let h, let source):
            host = h
            content.title = "Agent Usage：\(h) 已恢复同步"
            content.body = "来源 \(source) 已能正常采集。"
        }
        // Same identifier per host: recovery replaces the failure notice.
        let request = UNNotificationRequest(identifier: "fleet-failure-\(host)", content: content, trigger: nil)
        Task {
            let center = UNUserNotificationCenter.current()
            guard (try? await center.requestAuthorization(options: [.alert, .sound])) == true else { return }
            try? await center.add(request)
        }
    }
}
