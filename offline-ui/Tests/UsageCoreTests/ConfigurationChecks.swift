import Foundation
import UsageCore

func configurationChecks(_ check: (String, () throws -> Void) -> Void) {
    check("automatic_harness_sources_and_model_policy") {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        let url = dir.appendingPathComponent("config.json")
        let settings = CollectorSettings(executable: "/bin/echo", configuration: url.path, stateDirectory: dir.path)
        for mode in ["explicit", "passthrough"] {
            let sources = SourceDraft.automaticAdapters.filter { !SourceDraft.ruleAdapters.contains($0) }
                .map { ["id": $0, "adapter": $0, "paths": []] as [String:Any] }
            try require(sources.count == 10)
            let config: [String:Any] = ["schema_version":1, "host_id":"fixture", "sources":sources,
                                        "model_name_policy":["mode":mode]]
            try JSONSerialization.data(withJSONObject: config).write(to:url)
            var draft = try ConfigurationEditor.load(settings:settings)
            try ConfigurationEditor.validate(draft)
            try require(draft.hosts[0].modelPolicyMode == mode && !draft.hosts[0].allowAllModelIDs)
            for prefixes in [["bad"], ["a/b/"], ["a:/"], ["../"], ["a/", "a/"], ["/"]] {
                draft.hosts[0].modelStripPrefixes = prefixes
                try rejects { try ConfigurationEditor.validate(draft) }
            }
            draft.hosts[0].modelStripPrefixes = ["gateway/"]
            if mode == "explicit" { try rejects { try ConfigurationEditor.validate(draft) } }
            draft.hosts[0].modelStripPrefixes = []
            draft.hosts[0].sources[0].adapter = "pi-jsonl"
            try rejects { try ConfigurationEditor.validate(draft) }
        }
    }
    check("fixed_automatic_sources_follow_read_adapter_paths") {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let logs = root.appendingPathComponent("logs"), db = root.appendingPathComponent("state.db")
        try FileManager.default.createDirectory(at: logs, withIntermediateDirectories: true)
        try Data().write(to: db)
        defer { try? FileManager.default.removeItem(at: root) }
        let settings = CollectorSettings(executable: "/bin/echo", configuration: root.appendingPathComponent("config.json").path, stateDirectory: root.path)
        func draft(_ adapter: String, _ path: String) -> ConfigurationDraft {
            var host = HostDraft(name: "fixture", executable: "/bin/echo")
            host.sources = [SourceDraft(name: "s", adapter: adapter, paths: [path])]
            return ConfigurationDraft(settings: settings, hosts: [host])
        }
        // An extra Hermes path is a database file; an extra Qwen path a directory.
        try ConfigurationEditor.validate(draft("hermes-auto", db.path))
        try rejects { try ConfigurationEditor.validate(draft("hermes-auto", logs.path)) }
        try ConfigurationEditor.validate(draft("qwen-auto", logs.path))
        try rejects { try ConfigurationEditor.validate(draft("qwen-auto", db.path)) }
        try ConfigurationEditor.validate(draft("agy-auto", logs.path))
        try ConfigurationEditor.validate(draft("agy-auto", db.path))
    }
    check("rule_discovery_sources_take_scan_roots") {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let scan = root.appendingPathComponent("scan"), sessions = scan.appendingPathComponent("tool/codex/sessions")
        try FileManager.default.createDirectory(at: sessions, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: root) }
        let settings = CollectorSettings(executable: "/bin/echo", configuration: root.appendingPathComponent("config.json").path, stateDirectory: root.path)
        var host = HostDraft(name: "fixture", executable: "/bin/echo")
        // A scan root may contain a manual source's root; the collector keeps
        // that root with the manual source after expansion.
        host.sources = [SourceDraft(name: "codex", adapter: "codex-auto", paths: [scan.path, root.path + "/*/tool"]),
                        SourceDraft(name: "claude", adapter: "claude-auto"),
                        SourceDraft(name: "manual", adapter: "codex-jsonl", paths: [sessions.path])]
        try ConfigurationEditor.validate(ConfigurationDraft(settings: settings, hosts: [host]))
        var invalid = host; invalid.sources[0].name = String(repeating: "c", count: 56)
        try rejects { try ConfigurationEditor.validate(ConfigurationDraft(settings: settings, hosts: [invalid])) }
        invalid = host; invalid.sources[1].adapter = "codex-auto"
        try rejects { try ConfigurationEditor.validate(ConfigurationDraft(settings: settings, hosts: [invalid])) }
        invalid = host; invalid.sources[0].paths = ["relative/root"]
        try rejects { try ConfigurationEditor.validate(ConfigurationDraft(settings: settings, hosts: [invalid])) }
        invalid = host; invalid.sources[0].paths = [sessions.appendingPathComponent("missing").path]
        do { try ConfigurationEditor.validate(ConfigurationDraft(settings: settings, hosts: [invalid])); throw CheckFailure.failed }
        catch ConfigurationEditError.sourceMissing {}
        invalid = host; invalid.sources[0].adapter = "codex-magpie-auto"
        try rejects { try ConfigurationEditor.validate(ConfigurationDraft(settings: settings, hosts: [invalid])) }
    }
    check("model_ids_are_distinct_from_host_labels") {
        var value = fixture()
        var rows = value["rows"] as! [[String:Any]]
        for id in ["vendor/model:free","gemma4:12b-it-qat",String(repeating:"x",count:192)] {
            rows[0]["model"] = id
            value["rows"] = rows
            let snapshot = try decode(value)
            try require(snapshot.rows[0].model == id)
        }
        for id in ["/private/path","https://example.org","user@example.org","a/../b","a//b",String(repeating:"x",count:193)] {
            rows[0]["model"] = id
            value["rows"] = rows
            try rejects { _ = try decode(value) }
        }
        var host = fixture()
        host["host_id"] = "vendor/model"
        try rejects { _ = try decode(host) }
    }
    check("coverage_fresh_does_not_mean_complete_and_empty_sources_remain_visible") {
        var value = fixture()
        value["sources"] = [["source_id": "main", "status": "ok", "files": 1, "cache_hits": 0,
                              "coverage": ["unclassified_usage_records": 2, "mirrored_usage_records": 7]],
                            ["source_id": "no-rows", "status": "unmetered", "files": 1, "cache_hits": 0,
                              "coverage": ["unmetered_files": 1]]]
        let report = CoverageReport(fleet: nil, snapshot: try decode(value))
        try require(report.available && report.current && !report.complete && report.sources.count == 2)
        try require(report.sources[0].hasGap && report.sources[0].details.first?.count == 2)
        try require(report.sources[0].details.last?.isGap == false)
        try require(report.sources[1].statusLabel == "用量未计量")
    }
    check("coverage_scope_excludes_old_configuration_and_keeps_stale_label") {
        var value = fleetFixture(); var hosts = value["hosts"] as! [[String: Any]]
        hosts[0]["state"] = "stale"; hosts[0]["error"] = "source_unreadable"; hosts[0]["failed_source_id"] = "main"
        value["hosts"] = hosts; value["complete"] = false
        let stale = CoverageReport(fleet: try decodeFleet(value), snapshot: nil)
        try require(stale.available && !stale.current && stale.sources[0].failed && stale.sources[0].retained)
        hosts[0]["state"] = "configuration_changed"; hosts[0]["included"] = false
        value["hosts"] = hosts; value["totals"] = NSNull()
        let changed = CoverageReport(fleet: try decodeFleet(value), snapshot: nil)
        try require(!changed.available && changed.sources.isEmpty && changed.unavailableHosts.count == 1)
        let absent = CoverageReport(fleet: try decodeFleet(fleetFixture()), snapshot: nil, host: "absent")
        try require(!absent.available && !absent.complete && absent.sources.isEmpty)
    }
    check("coverage_informational_counters_do_not_signal_gaps") {
        var value = fixture(); value["coverage_complete"] = true
        value["sources"] = [["source_id": "main", "status": "ok", "files": 1, "cache_hits": 1,
                              "coverage": ["mirrored_usage_records": 8, "usage_records": 9]]]
        let report = CoverageReport(fleet: nil, snapshot: try decode(value))
        try require(report.complete && !report.sources[0].hasGap)
        let failed = CoverageReport(fleet: nil, snapshot: try decode(value), refreshFailed: true)
        try require(failed.available && !failed.current && !failed.complete && failed.sources[0].retained)
        value["sources"] = [["source_id": "main", "status": "ok", "files": 1, "cache_hits": 0,
                              "coverage": ["future-diagnostic": 1]]]
        try require(!CoverageReport(fleet: nil, snapshot: try decode(value)).complete)
    }
    check("coverage_selected_host_does_not_inherit_other_hosts_gaps") {
        var value = fleetFixture()
        var hosts = value["hosts"] as! [[String: Any]]
        var other = hosts[0]; other["host_id"] = "clean-host"
        var clean = fixture(); clean["host_id"] = "clean-host"; clean["coverage_complete"] = true
        clean["sources"] = [["source_id": "main", "status": "ok", "files": 1, "cache_hits": 0, "coverage": [:]]]
        other["snapshot"] = clean; hosts.append(other); value["hosts"] = hosts
        value["totals"] = ["input": 60, "cache_read": 200, "cache_write": 0, "output": 14, "reasoning": 0]
        let fleet = try decodeFleet(value)
        let selected = CoverageReport(fleet: fleet, snapshot: nil, host: "clean-host")
        try require(selected.complete && selected.sources.count == 1 && selected.sources[0].host == "clean-host")
        try require(!CoverageReport(fleet: fleet, snapshot: nil).complete)
    }
    check("configuration_import_and_validation_preserve_sources_and_aliases") {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: root) }
        let config = root.appendingPathComponent("config.json")
        let data = try JSONSerialization.data(withJSONObject: ["schema_version": 1, "host_id": "fixture",
            "sources": [["id": "main", "adapter": "workbuddy-jsonl", "paths": [root.path]]], "model_aliases": ["raw-model": "display-model"]])
        try data.write(to: config)
        let settings = CollectorSettings(executable: "/bin/echo", configuration: config.path, stateDirectory: root.appendingPathComponent("state").path)
        var draft = try ConfigurationEditor.load(settings: settings)
        try ConfigurationEditor.validate(draft)
        try require(draft.inputs[config.path] == data && draft.hosts[0].aliases[0].name == "display-model")
        draft.hosts[0].sources.append(draft.hosts[0].sources[0])
        try rejects { try ConfigurationEditor.validate(draft) }
        draft.hosts[0].sources.removeLast(); draft.hosts[0].sources[0].paths.append(root.path + "/child")
        try FileManager.default.createDirectory(at: root.appendingPathComponent("child"), withIntermediateDirectories: true)
        try rejects { try ConfigurationEditor.validate(draft) }
        try Data("{\"schema_version\":1,\"host_id\":\"fixture\",\"sources\":[],\"new_private_option\":true}".utf8).write(to: config)
        try rejects { _ = try ConfigurationEditor.load(settings: settings) }
    }
    check("configuration_legacy_pattern_discarded_on_import") {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: root) }
        let file=root.appendingPathComponent("config.json")
        let value: [String: Any] = ["schema_version":1, "host_id":"fixture", "sources":[["id":"main", "adapter":"codex-jsonl", "paths":[root.path]]], "model_name_policy":["mode":"pattern", "sources":["main":["gpt-"]]]]
        try JSONSerialization.data(withJSONObject:value).write(to:file)
        let settings=CollectorSettings(executable:"/bin/echo", configuration:file.path, stateDirectory:root.appendingPathComponent("state").path)
        var draft=try ConfigurationEditor.load(settings:settings)
        try require(draft.hosts[0].modelPolicyMode == "passthrough" && draft.hosts[0].modelPolicySources.isEmpty)
        draft.hosts[0].sources[0].name = "renamed"
        try ConfigurationEditor.validate(draft)
        draft.hosts[0].modelPolicySources = ["main"]
        try rejects { try ConfigurationEditor.validate(draft) }

    }
    check("configuration_import_rejects_malformed_optional_fields_and_reads_backups") {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: root) }
        let source = root.appendingPathComponent("source.json"), file = root.appendingPathComponent("fleet.json")
        let local: [String: Any] = ["schema_version": 1, "host_id": "fixture", "sources": [["id": "main", "adapter": "codex-jsonl", "paths": [root.path]]]]
        try JSONSerialization.data(withJSONObject: local).write(to: source)
        let transport: [String: Any] = ["kind": "local", "executable": "/bin/echo", "config": source.path]
        var object: [String: Any] = ["schema_version": 1, "hosts": [["host_id": "fixture", "transport": transport]]]
        let settings = CollectorSettings(executable: "/bin/echo", configuration: file.path, stateDirectory: root.appendingPathComponent("state").path, fleetMode: true)
        for invalid in ["120" as Any, true, 1.5] {
            object["timeout_seconds"] = invalid
            try JSONSerialization.data(withJSONObject: object).write(to: file)
            try rejects { _ = try ConfigurationEditor.load(settings: settings) }
        }
        object.removeValue(forKey: "timeout_seconds")
        try JSONSerialization.data(withJSONObject: object).write(to: file)
        let backup = root.appendingPathComponent("connection-backup.json")
        let bytes = try JSONEncoder().encode(settings); try bytes.write(to: backup)
        let restored = try ConfigurationEditor.importDraft(backup, using: settings)
        try require(restored.hosts.count == 1 && restored.inputs[backup.path] == bytes)
        let sourceDraft = try ConfigurationEditor.importDraft(source, using: settings)
        try require(sourceDraft.settings.fleetMode == false && sourceDraft.hosts[0].name == "fixture")
    }
    check("configuration_remote_arguments_quote_paths_and_reject_destination_options") {
        var host = HostDraft(name: "remote", remote: true, executable: "/some path/collector'file")
        host.destination = "example-host"; host.configuration = "/config/with ' quote.json"
        let args = ConfigurationEditor.remoteIdentityArguments(host)
        try require(args.contains("StrictHostKeyChecking=yes") && args.last!.contains("'\"'\"'"))
        host.shell = "powershell"
        let encoded = ConfigurationEditor.remoteIdentityArguments(host).last!.split(separator: " ").last!
        let script = String(data: Data(base64Encoded: String(encoded))!, encoding: .utf16LittleEndian)!
        try require(script.contains("collector''file") && script.contains("exit $LASTEXITCODE"))
        host.destination = "-oProxyCommand=invalid"
        let settings = CollectorSettings(executable: "/bin/echo", configuration: "", stateDirectory: "/tmp/fixture", fleetMode: true)
        try rejects { try ConfigurationEditor.validate(ConfigurationDraft(settings: settings, hosts: [host])) }
    }
    if let binary = ProcessInfo.processInfo.environment["AGENT_USAGE_TEST_COLLECTOR"] {
        check("legacy_pattern_not_restored_after_save") {
            let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
            let logs = root.appendingPathComponent("logs")
            try FileManager.default.createDirectory(at: logs, withIntermediateDirectories: true)
            defer { try? FileManager.default.removeItem(at: root) }
            let row = #"{"type":"message","timestamp":"2026-01-01T00:00:00Z","id":"one","message":{"role":"assistant","model":"newvendor/model:free","usage":{"input":4,"output":2}}}"#
            try Data((row + "\n").utf8).write(to: logs.appendingPathComponent("test.jsonl"))
            let file = root.appendingPathComponent("original.json")
            let config: [String:Any] = ["schema_version":1, "host_id":"fixture",
                "sources":[["id":"pi","adapter":"pi-jsonl","paths":[logs.path]]],
                "model_name_policy":["mode":"pattern","sources":["deleted":["gpt-"]]]]
            try JSONSerialization.data(withJSONObject:config).write(to:file)
            let settings = CollectorSettings(executable:binary,configuration:file.path,stateDirectory:root.appendingPathComponent("state").path)
            let draft = try ConfigurationEditor.load(settings: settings)
            let prepared = try ConfigurationEditor.prepare(draft, root:root.appendingPathComponent("candidate"))
            guard case .local(let snapshot) = prepared.result else { throw CheckFailure.failed }
            try require(snapshot.rows.first?.model == "newvendor/model:free")
            let saved = try ConfigurationEditor.read(URL(fileURLWithPath:prepared.settings.configuration))
            let object = try JSONSerialization.jsonObject(with:saved) as? [String:Any]
            try require(object != nil && object?["model_name_policy"] == nil)
        }
        check("gateway_prefixes_survive_save_and_all_sources_opt_in") {
            let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
            let logs = root.appendingPathComponent("logs")
            try FileManager.default.createDirectory(at: logs, withIntermediateDirectories: true)
            defer { try? FileManager.default.removeItem(at: root) }
            let row = #"{"type":"message","timestamp":"2026-01-01T00:00:00Z","id":"one","message":{"role":"assistant","model":"gateway/vendor/model:free","usage":{"input":4,"output":2}}}"#
            try Data((row + "\n").utf8).write(to: logs.appendingPathComponent("test.jsonl"))
            let file = root.appendingPathComponent("original.json")
            let prefixes = ["gateway/", "other/"]
            let settings = CollectorSettings(executable: binary, configuration: file.path, stateDirectory: root.appendingPathComponent("state").path)
            for scoped in [false, true] {
                var policy: [String: Any] = ["mode": "passthrough", "strip_prefixes": prefixes]
                if scoped { policy["sources"] = ["pi": [String]()] }
                let config: [String: Any] = ["schema_version": 1, "host_id": "fixture", "model_name_policy": policy,
                    "sources": [["id": "pi", "adapter": "pi-jsonl", "paths": [logs.path]]]]
                try JSONSerialization.data(withJSONObject: config).write(to: file)
                var draft = try ConfigurationEditor.load(settings: settings)
                draft.hosts[0].allowAllModelIDs = scoped
                let prepared = try ConfigurationEditor.prepare(draft, root: root.appendingPathComponent("candidate"))
                guard case .local(let snapshot) = prepared.result else { throw CheckFailure.failed }
                let saved = try ConfigurationEditor.load(settings: prepared.settings)
                try require(saved.hosts[0].modelPolicySources.isEmpty && saved.hosts[0].modelStripPrefixes == prefixes)
                try require(snapshot.rows.map(\.model) == ["vendor/model:free"])
            }
        }
        check("model_fallbacks_survive_save_and_follow_source_names") {
            let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString).resolvingSymlinksInPath()
            let logs = root.appendingPathComponent("logs"), session = logs.appendingPathComponent("sessions/group/session")
            try FileManager.default.createDirectory(at: session, withIntermediateDirectories: true)
            defer { try? FileManager.default.removeItem(at: root) }
            // A legacy Kimi status record names no model; 2026-01-02 in the collector's day.
            let row = #"{"timestamp":1767283200,"message":{"type":"StatusUpdate","payload":{"message_id":"one","token_usage":{"input_other":5,"output":2}}}}"#
            try Data((row + "\n").utf8).write(to: session.appendingPathComponent("wire.jsonl"))
            let fallbacks = ["kimi": [["until": "2026-01-05", "model": "model-a"], ["from": "2026-01-05", "model": "model-b"]]]
            let file = root.appendingPathComponent("original.json")
            let config: [String:Any] = ["schema_version":1, "host_id":"fixture",
                "sources":[["id":"kimi","adapter":"kimi-jsonl","paths":[logs.path]]], "model_fallbacks":fallbacks]
            try JSONSerialization.data(withJSONObject:config).write(to:file)
            let settings = CollectorSettings(executable:binary,configuration:file.path,stateDirectory:root.appendingPathComponent("state").path)
            var draft = try ConfigurationEditor.load(settings: settings)
            try require(draft.hosts[0].modelFallbacks == fallbacks)
            for (name, model, kept) in [("kimi", "model-a", true), ("renamed", "unknown", false)] {
                draft.hosts[0].sources[0].name = name
                let prepared = try ConfigurationEditor.prepare(draft, root: root.appendingPathComponent("candidate-\(name)"))
                guard case .local(let snapshot) = prepared.result else { throw CheckFailure.failed }
                let saved = try JSONSerialization.jsonObject(with: ConfigurationEditor.read(URL(fileURLWithPath: prepared.settings.configuration))) as? [String:Any]
                try require(snapshot.rows.map(\.model) == [model]
                            && (saved?["model_fallbacks"] as? [String:[[String:String]]] == (kept ? fallbacks : nil)))
            }
        }
        check("rule_discovery_expands_extra_roots_through_actual_collector") {
            // The app's collector always sees the real HOME; assert only on the
            // fixture root so this holds on machines with or without sessions.
            let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString).resolvingSymlinksInPath()
            let day = root.appendingPathComponent("extra/tool/codex/sessions/2026/01/01")
            try FileManager.default.createDirectory(at: day, withIntermediateDirectories: true)
            defer { try? FileManager.default.removeItem(at: root) }
            let usage = #"{"input_tokens":10,"cached_input_tokens":0,"cache_write_input_tokens":0,"output_tokens":2,"reasoning_output_tokens":0,"total_tokens":12}"#
            let rows = [#"{"type":"turn_context","payload":{"turn_id":"ui-turn","model":"ui-fixture-model"}}"#,
                #"{"type":"token_usage_record","timestamp":"2026-01-01T00:00:00Z","payload":{"thread_id":"ui-thread","turn_id":"ui-turn","session_id":"ui-session","root_turn_id":"ui-turn","response_id":"ui-response","usage":\#(usage),"turn_token_usage":\#(usage),"thread_token_usage":\#(usage)}}"#]
            try Data((rows.joined(separator: "\n") + "\n").utf8).write(to: day.appendingPathComponent("rollout-2026-01-01T00-00-00-ui.jsonl"))
            let settings = CollectorSettings(executable: binary, configuration: "", stateDirectory: root.appendingPathComponent("state").path)
            var host = HostDraft(name: "fixture", executable: binary)
            host.sources = [SourceDraft(name: "codex", adapter: "codex-auto", paths: [root.appendingPathComponent("*").path])]
            let prepared = try ConfigurationEditor.prepare(ConfigurationDraft(settings: settings, hosts: [host]), root: root.appendingPathComponent("candidate"))
            guard case .local(let snapshot) = prepared.result else { throw CheckFailure.failed }
            let fixture = snapshot.rows.filter { $0.model == "ui-fixture-model" }
            try require(fixture.count == 1 && fixture[0].agent == "codex" && (try fixture[0].tokens.total) == 12)
            let id = fixture[0].source_id
            try require(id.hasPrefix("codex.") && id.utf8.count == 14 && snapshot.sources.contains { $0.source_id == id && $0.files == 1 })
        }
        check("every_editor_automatic_adapter_is_accepted_by_actual_collector") {
            // A host where none of the harnesses has been used yet: every
            // automatic source the editor offers is empty and not a gap.
            let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString).resolvingSymlinksInPath()
            let home = root.appendingPathComponent("home")
            try FileManager.default.createDirectory(at: home, withIntermediateDirectories: true)
            defer { try? FileManager.default.removeItem(at: root) }
            let sources = SourceDraft.automaticAdapters.map { ["id": $0, "adapter": $0, "paths": []] as [String:Any] }
            let config = root.appendingPathComponent("config.json")
            try JSONSerialization.data(withJSONObject: ["schema_version":1, "host_id":"fixture", "sources":sources]).write(to: config)
            let process = Process(), pipe = Pipe()
            process.executableURL = URL(fileURLWithPath: binary)
            process.arguments = ["collect", "--config", config.path]
            process.environment = ["HOME": home.path, "PATH": "/usr/bin:/bin", "TMPDIR": NSTemporaryDirectory()]
            process.standardOutput = pipe
            try process.run()
            let output = pipe.fileHandleForReading.readDataToEndOfFile()
            process.waitUntilExit()
            let snapshot = try JSONSerialization.jsonObject(with: output) as? [String:Any] ?? [:]
            let statuses = (snapshot["sources"] as? [[String:Any]] ?? []).map { $0["status"] as? String }
            try require(snapshot["complete"] as? Bool == true && snapshot["coverage_complete"] as? Bool == true
                        && statuses.count == SourceDraft.automaticAdapters.count && statuses.allSatisfy { $0 == "empty" })
        }
        check("fleet_automatic_reuse_and_manual_refresh") {
            let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
            let logs = root.appendingPathComponent("logs")
            try FileManager.default.createDirectory(at: logs, withIntermediateDirectories: true)
            defer { try? FileManager.default.removeItem(at: root) }
            func write(_ count: Int) throws {
                let value = #"{"type":"message","id":"one","timestamp":"2026-01-01T00:00:00Z","message":{"role":"assistant","model":"test","usage":{"input":\#(count),"output":1}}}"#
                try Data((value + "\n").utf8).write(to: logs.appendingPathComponent("test.jsonl"))
            }
            try write(1)
            let settings = CollectorSettings(executable:binary,configuration:"",stateDirectory:root.appendingPathComponent("state").path,fleetMode:true)
            var host = HostDraft(name:"example",executable:binary)
            host.sources = [SourceDraft(name:"example",adapter:"pi-jsonl",paths:[logs.path])]
            let candidate = try ConfigurationEditor.prepare(ConfigurationDraft(settings:settings,hosts:[host]),root:root.appendingPathComponent("trial"))
            try write(100)
            let auto = try LocalCollector.fleet(candidate.settings,refresh:true)
            let manual = try LocalCollector.fleet(candidate.settings,refresh:true,force:true)
            try require(auto.totals?.total == 2 && manual.totals?.total == 101)
        }
        check("configuration_actual_collector_prepare_publish_and_conflict") {
            let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
            let logs = root.appendingPathComponent("logs")
            try FileManager.default.createDirectory(at: logs, withIntermediateDirectories: true)
            defer { try? FileManager.default.removeItem(at: root) }
            try Data("{\"type\":\"event_msg\",\"timestamp\":\"2026-01-01T00:00:00Z\",\"payload\":{\"type\":\"token_count\",\"info\":{\"total_token_usage\":{\"input_tokens\":10,\"output_tokens\":2}}}}\n".utf8).write(to: logs.appendingPathComponent("a.jsonl"))
            let settings = CollectorSettings(executable: binary, configuration: "", stateDirectory: root.appendingPathComponent("live-state").path, fleetMode: true)
            var host = HostDraft(name: "fixture", executable: binary); host.sources = [SourceDraft(name: "source", paths: [logs.path])]
            host.modelPolicySources = ["source"]
            host.modelStripPrefixes = ["gateway/"]
            let draft = ConfigurationDraft(settings: settings, hosts: [host])
            let prepared = try ConfigurationEditor.prepare(draft, root: root.appendingPathComponent("candidates"))
            guard case .fleet(let fleet) = prepared.result else { throw CheckFailure.failed }
            try require(fleet.complete && fleet.totals?.total == 12)
            try require(!FileManager.default.fileExists(atPath: settings.stateDirectory))
            let connection = root.appendingPathComponent("connection.json")
            // A candidate changed AFTER successful collection cannot be published.
            let candidate = URL(fileURLWithPath: prepared.settings.configuration)
            let candidateBytes = try ConfigurationEditor.read(candidate)
            try Data("changed".utf8).write(to: candidate)
            try rejects { try ConfigurationEditor.publish(prepared, connection: connection, expected: nil) }
            try require(!FileManager.default.fileExists(atPath: connection.path))
            try candidateBytes.write(to: candidate)
            let published = try ConfigurationEditor.publish(prepared, connection: connection, expected: nil)
            try require(published == ConfigurationEditor.read(connection))
            let saved = try ConfigurationEditor.read(connection)
            let restored = try ConfigurationEditor.load(settings: JSONDecoder().decode(CollectorSettings.self, from: saved))
            try require(restored.hosts[0].sources[0].paths == [logs.path])
            try require(restored.hosts[0].modelPolicySources == ["source"])
            try require(restored.hosts[0].modelStripPrefixes == ["gateway/"])
            try rejects { try ConfigurationEditor.publish(prepared, connection: connection, expected: nil) }
            try require(ConfigurationEditor.read(connection) == saved)
            // A change to an imported source config fences both prepare and publication.
            let sourceConfig = Array(restored.inputs.keys).first(where: { $0.hasSuffix("config.json") })!
            let old = try ConfigurationEditor.read(URL(fileURLWithPath: sourceConfig))
            try Data("changed".utf8).write(to: URL(fileURLWithPath: sourceConfig))
            try rejects { _ = try ConfigurationEditor.prepare(restored, root: root.appendingPathComponent("candidates")) }
            try old.write(to: URL(fileURLWithPath: sourceConfig))
            let next = try ConfigurationEditor.prepare(restored, root: root.appendingPathComponent("candidates"))
            try Data("changed".utf8).write(to: URL(fileURLWithPath: sourceConfig))
            try rejects { try ConfigurationEditor.publish(next, connection: connection, expected: saved) }
            try require(ConfigurationEditor.read(connection) == saved)
            try old.write(to: URL(fileURLWithPath: sourceConfig))
            try ConfigurationEditor.publish(next, connection: connection, expected: saved)
            let backups = try FileManager.default.contentsOfDirectory(at: root, includingPropertiesForKeys: nil).filter { $0.lastPathComponent.hasPrefix("connection-backup-") }
            try require(backups.count == 1 && ConfigurationEditor.read(backups[0]) == saved)
            let attributes = try FileManager.default.attributesOfItem(atPath: connection.path)
            try require((attributes[.posixPermissions] as? NSNumber)?.intValue == 0o600)
            var single = draft; single.settings.fleetMode = false
            let local = try ConfigurationEditor.prepare(single, root: root.appendingPathComponent("candidates"))
            guard case .local(let snapshot) = local.result else { throw CheckFailure.failed }
            try require(snapshot.totals.total == 12)
            let loadedLocal = try ConfigurationEditor.load(settings: local.settings)
            try require(loadedLocal.hosts.count == 1 && loadedLocal.hosts[0].modelPolicySources == ["source"])
        }
        check("configuration_failed_trial_keeps_live_connection_and_removes_candidate") {
            let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
            let logs = root.appendingPathComponent("logs"), candidates = root.appendingPathComponent("candidates")
            try FileManager.default.createDirectory(at: logs, withIntermediateDirectories: true)
            defer { try? FileManager.default.removeItem(at: root) }
            try Data("invalid JSON\n".utf8).write(to: logs.appendingPathComponent("a.jsonl"))
            let settings = CollectorSettings(executable: binary, configuration: "", stateDirectory: root.appendingPathComponent("live-state").path, fleetMode: true)
            var host = HostDraft(name: "fixture", executable: binary); host.sources = [SourceDraft(name: "source", paths: [logs.path])]
            try rejects { _ = try ConfigurationEditor.prepare(ConfigurationDraft(settings: settings, hosts: [host]), root: candidates) }
            try require(FileManager.default.contentsOfDirectory(atPath: candidates.path).isEmpty)
            try require(!FileManager.default.fileExists(atPath: settings.stateDirectory))
        }
    }
}
