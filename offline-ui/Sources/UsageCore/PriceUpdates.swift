import Foundation

public struct PriceChannel: Decodable, Sendable {
  public let url: URL
  let bundled_at: Int64
  let deadlines: [String: Int64]
  public static func bundled() throws -> Self {
    try JSONDecoder().decode(Self.self, from: PriceCatalog.resource("price-channel"))
  }
}

public struct ActivePrices: Sendable {
  public let catalog: PriceCatalog
  public let sequence, issued: Int64
  public let stale, damaged: Bool
  public let expired: Int
  public var identity: String { "\(sequence)-\(catalog.version)-\(expired)" }
}

private struct PriceEdition: Sendable {
  let catalog: PriceCatalog
  let sequence, issued: Int64
  let deadlines: [String: Int64]

  func active(now: Int64, damaged: Bool) -> ActivePrices {
    let rates = catalog.rates.filter { now < (deadlines[$0.key] ?? .max) }
    let refs = catalog.references?.filter {
      now < (deadlines[$0.key] ?? .max) && rates[$0.value] != nil
    }
    let filtered = PriceCatalog(
      schema_version: catalog.schema_version, version: catalog.version,
      currency: catalog.currency, basis: catalog.basis, references: refs, rates: rates)
    return ActivePrices(
      catalog: filtered, sequence: sequence, issued: issued,
      stale: now - issued >= 7 * 86400, damaged: damaged,
      expired: catalog.rates.count - rates.count + (catalog.references?.count ?? 0)
        - (refs?.count ?? 0))
  }
}

/// Fetches `prices-v1.json` over HTTPS with strict schema and size checks.
/// Prefers the bundled catalog whenever it is newer than the cached copy.
public final class PriceStore: @unchecked Sendable {
  public static let limit = 512 * 1024
  public static let shared: PriceStore? = try? PriceStore(
    root: FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
      .appendingPathComponent("AgentUsageOffline/prices"), channel: .bundled(), bundled: .bundled())
  public let channel: PriceChannel
  private let root: URL
  private let lock = NSLock()
  private var current: PriceEdition
  private var damaged = false

  private static func catalogOrder(_ version: String) -> (String, Int)? {
    let pattern = "^([0-9]{4}-[0-9]{2}-[0-9]{2})\\..*-v([0-9]+)$"
    guard let regex = try? NSRegularExpression(pattern: pattern),
      let match = regex.firstMatch(
        in: version, range: NSRange(version.startIndex..., in: version)),
      let dateRange = Range(match.range(at: 1), in: version),
      let revRange = Range(match.range(at: 2), in: version),
      let rev = Int(version[revRange])
    else { return nil }
    return (String(version[dateRange]), rev)
  }

  public static func isOlder(_ lhs: String, than rhs: String) -> Bool {
    if let a = catalogOrder(lhs), let b = catalogOrder(rhs) {
      return a.0 != b.0 ? a.0 < b.0 : a.1 < b.1
    }
    return false
  }

  private var cacheFile: URL { root.appendingPathComponent("prices-v1.json") }

  public init(
    root: URL, channel: PriceChannel, bundled: PriceCatalog,
    now: Int64 = Int64(Date().timeIntervalSince1970)
  ) {
    self.root = root
    self.channel = channel
    current = PriceEdition(
      catalog: bundled, sequence: 0, issued: channel.bundled_at, deadlines: channel.deadlines)
    let file = root.appendingPathComponent("prices-v1.json")
    guard FileManager.default.fileExists(atPath: file.path) else { return }
    guard let attrs = try? FileManager.default.attributesOfItem(atPath: file.path),
      let size = attrs[.size] as? Int, size > 0, size <= Self.limit,
      let data = try? Data(contentsOf: file),
      let catalog = try? PriceCatalog.decode(data)
    else {
      damaged = true
      return
    }
    if !Self.isOlder(catalog.version, than: bundled.version) {
      let modified = (attrs[.modificationDate] as? Date).map { Int64($0.timeIntervalSince1970) }
      let issued = min(modified ?? now, now)
      current = PriceEdition(
        catalog: catalog, sequence: 1, issued: issued, deadlines: channel.deadlines)
    }
  }

  public static func checkDue(
    elapsed: TimeInterval, failed: Bool, missing: @autoclosure () -> Bool
  ) -> Bool {
    if elapsed < 0 || elapsed >= 86400 { return true }
    if failed { return elapsed >= 900 }
    return elapsed >= 3600 && missing()
  }

  public func snapshot(now: Int64 = Int64(Date().timeIntervalSince1970)) -> ActivePrices {
    lock.withLock { current.active(now: now, damaged: damaged) }
  }

  public func install(_ data: Data, now: Int64 = Int64(Date().timeIntervalSince1970)) throws {
    guard !data.isEmpty, data.count <= Self.limit else { throw UsageError.invalidSnapshot }
    let catalog = try PriceCatalog.decode(data)
    try lock.withLock {
      if Self.isOlder(catalog.version, than: current.catalog.version) {
        throw UsageError.invalidSnapshot
      }
      try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
      try data.write(to: cacheFile, options: .atomic)
      damaged = false
      current = PriceEdition(
        catalog: catalog, sequence: 1, issued: now, deadlines: channel.deadlines)
    }
  }

  private final class NoRedirect: NSObject, URLSessionTaskDelegate {
    func urlSession(
      _ session: URLSession, task: URLSessionTask,
      willPerformHTTPRedirection response: HTTPURLResponse,
      newRequest request: URLRequest, completionHandler: @escaping @Sendable (URLRequest?) -> Void
    ) {
      completionHandler(nil)
    }
  }

  public func refresh() async throws {
    guard channel.url.scheme == "https" else { throw UsageError.invalidSnapshot }
    let config = URLSessionConfiguration.ephemeral
    config.httpCookieStorage = nil
    config.urlCredentialStorage = nil
    config.urlCache = nil
    config.timeoutIntervalForResource = 20
    let session = URLSession(configuration: config, delegate: NoRedirect(), delegateQueue: nil)
    defer { session.invalidateAndCancel() }
    let (bytes, response) = try await session.bytes(from: channel.url)
    guard (response as? HTTPURLResponse)?.statusCode == 200,
      response.expectedContentLength <= Self.limit
    else { throw UsageError.invalidSnapshot }
    var data = Data()
    for try await byte in bytes {
      guard data.count < Self.limit else { throw UsageError.invalidSnapshot }
      data.append(byte)
    }
    try Task.checkCancellation()
    try install(data)
  }
}
