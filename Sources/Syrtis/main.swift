import AppKit
import UsageCore
import TokenBarCore

// Entry point. `--smoke` keeps the Phase 1 CLI bridge check available for CI,
// `--selftest` runs the TokenBarCore logic checks; anything else boots the
// menu-bar app (no storyboard, no .app bundle yet).

// Apply the credential boundary before diagnostic entry points as well as the GUI.
if AgentUsageProduct.enabled {
    guard setenv("AGENT_USAGE_CLAUDE_BRIDGE_ONLY", "1", 1) == 0 else {
        FileHandle.standardError.write(Data("claude_privacy_policy_unavailable\n".utf8))
        exit(1)
    }
}

// Exercise the same signed channel as Settings without opening the UI or collecting.
if CommandLine.arguments.dropFirst() == ["--refresh-prices"] {
    Task.detached {
        do {
            guard let store = PriceStore.shared else { exit(1) }
            try await store.refresh()
            let current = store.snapshot()
            let result: [String: Any] = ["sequence": current.sequence, "version": current.catalog.version]
            try FileHandle.standardOutput.write(contentsOf: JSONSerialization.data(withJSONObject: result))
            exit(0)
        } catch {
            FileHandle.standardError.write(Data("price_refresh_failed\n".utf8))
            exit(1)
        }
    }
    dispatchMain()
}

// Read one synthetic row for installed-catalog verification, before GUI startup.
let checkActivePrices = CommandLine.arguments.dropFirst() == ["--active-price-check"]
if checkActivePrices || CommandLine.arguments.dropFirst() == ["--price-check"] {
    do {
        let row = try JSONDecoder().decode(UsageRow.self, from: FileHandle.standardInput.readDataToEndOfFile())
        let catalog: PriceCatalog
        if checkActivePrices {
            guard let active = PriceStore.shared?.snapshot() else { exit(1) }
            catalog = active.catalog
        } else {
            catalog = try PriceCatalog.bundled()
        }
        let result: [String: Any] = [
            "version": catalog.version,
            "reference": catalog.references?[row.model] as Any? ?? NSNull(),
            "usd": try catalog.estimate(row).map(NSDecimalNumber.init(decimal:)) as Any? ?? NSNull()
        ]
        try FileHandle.standardOutput.write(contentsOf: JSONSerialization.data(withJSONObject: result))
        exit(0)
    } catch { exit(1) }
}

if CommandLine.arguments.contains("--agent-usage-runtime-check") {
    Task { @MainActor in
        do {
            let value:[String:Any] = ["independent_product":AgentUsageProduct.enabled,
                "claude_quota_source":AgentUsageProduct.enabled ? "statusline-only":"upstream",
                "scope":FleetMode.enabled ? "fleet":"native",
                "native_source_selected":UsageDataSources.current is LiveUsageDataSource,
                "engine_source_count":try TBCore.engineClientIds().count,
                "quota_provider_count":try TBCore.quotaProviderIds().count,
                "independent_update_enabled":UpdaterService.isAvailable]
            let data=try JSONSerialization.data(withJSONObject:value,options:.sortedKeys)
            print(String(decoding:data,as:UTF8.self));exit(0)
        } catch {print("{\"error\":\"runtime_check_failed\"}");exit(1)}
    }
    dispatchMain()
}
if CommandLine.arguments.contains("--fleet-login-roundtrip") {
    Task { @MainActor in
        _ = NSApplication.shared
        let result=AutostartService.registrationRoundTrip()
        if let data=try? JSONSerialization.data(withJSONObject:result,options:.sortedKeys),let output=String(data:data,encoding:.utf8) {print(output)}
        exit(result["test_ran"] as? Bool != true ? 2 : result["restoration_verified"] as? Bool == true ? 0:1)
    }
    dispatchMain()
}
if CommandLine.arguments.contains("--fleet-desktop-check") {
    Task { @MainActor in exit(await FleetProjectionCheck.desktopReadback()) }
    dispatchMain()
}
if let index=CommandLine.arguments.firstIndex(of:"--fleet-quota-history-preview"),CommandLine.arguments.count>index+1 {
    let path=CommandLine.arguments[index+1]
    Task { @MainActor in exit(FleetProjectionCheck.renderQuotaHistory(directory:path)) }
    dispatchMain()
}
if let index=CommandLine.arguments.firstIndex(of:"--fleet-source-preview"),CommandLine.arguments.count>index+1 {
    let path=CommandLine.arguments[index+1]
    Task { @MainActor in exit(FleetProjectionCheck.renderSources(directory:path)) }
    dispatchMain()
}
if let index=CommandLine.arguments.firstIndex(of:"--fleet-report-check"),CommandLine.arguments.count>index+1 {
    let path=CommandLine.arguments[index+1]
    Task {exit(await FleetProjectionCheck.runFile(path))}
    dispatchMain()
}
if CommandLine.arguments.contains("--fleet-projection-check") {
    Task {exit(await FleetProjectionCheck.run())}
    dispatchMain()
}
AppLanguage.prepareDirectRunResources()

if CommandLine.arguments.contains("--smoke") {
    exit(Smoke.run())
}
// Measurement lane, not a prototype: prints the current quota window's
// attributed totals and the scan timings the feature's performance comments
// quote. See `WindowProbe`.
if CommandLine.arguments.contains("--window-probe") {
    WindowProbe.run()
}
// Same kind of lane: times the synchronous quota refresh a window switch
// runs on the main actor. See `RefreshTimingProbe`.
if CommandLine.arguments.contains("--refresh-timing") {
    RefreshTimingProbe.start()
}
// Same kind of lane: when each part of the dashboard becomes drawable after
// a cold start, with the popover's tasks contending. See `LaunchTimelineProbe`.
if CommandLine.arguments.contains("--launch-timeline") {
    LaunchTimelineProbe.start()
}
if CommandLine.arguments.contains("--selftest") {
    // Some assertions compare against English UI copy, so on a non-English Mac
    // they would fail for the wrong reason. Say so instead of looking broken.
    if Bundle.main.preferredLocalizations.first != "en" {
        FileHandle.standardError.write(
            Data("warning: re-run with -AppleLanguages \"(en)\" (or `make selftest`) — string assertions expect English\n".utf8))
    }
    SelfTest.run()
}

if DemoData.ignoresLocalVisibility {
    DemoData.ignoreLocalVisibility()
}

// First launch after the Syrtis rename: move TokenBar.app to Syrtis.app and
// relaunch from there (exits on success). Before NSApplication, so nothing has
// loaded a resource through the old path yet.
if !AgentUsageProduct.enabled {BundleRename.runIfNeeded()}
do {try AgentUsageProduct.prepareNativeStorage()}
catch {FileHandle.standardError.write(Data("native_storage_unavailable\n".utf8));exit(1)}

Format.usesEstimatePrefix=FleetMode.enabled
let app = NSApplication.shared
let delegate = AppDelegate()
app.delegate = delegate
app.run()
