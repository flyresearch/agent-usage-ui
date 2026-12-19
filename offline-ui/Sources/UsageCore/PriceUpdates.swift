import CryptoKit
import Foundation

public struct PriceChannel: Decodable, Sendable {
  public let url: URL
  let key: Data
  let bundled_at: Int64
  let deadlines: [String: Int64]
  public static func bundled() throws -> Self {
    try JSONDecoder().decode(Self.self, from: PriceCatalog.resource("price-channel"))
  }
}

private struct PriceManifest: Decodable {
  let schema: Int
  let version, sha256: String
  let sequence, issued, expires: Int64
  let deadlines: [String: Int64]
}

public struct ActivePrices: Sendable {
  public let catalog: PriceCatalog
  public let sequence, issued: Int64
  public let stale, damaged: Bool
  public let expired: Int
  public var identity: String { "\(sequence)-\(catalog.version)-\(expired)" }
}

private struct PriceEdition: Sendable {
  let manifest: PriceManifest
  let catalog: PriceCatalog

  func active(now: Int64, damaged: Bool) -> ActivePrices {
    let m = manifest
    let rates = catalog.rates.filter { now < m.expires && now < (m.deadlines[$0.key] ?? .max) }
    let refs = catalog.references?.filter {
      now < (m.deadlines[$0.key] ?? .max) && rates[$0.value] != nil
    }
    let filtered = PriceCatalog(
      schema_version: catalog.schema_version, version: catalog.version,
      currency: catalog.currency, basis: catalog.basis, references: refs, rates: rates)
    return ActivePrices(
      catalog: filtered, sequence: m.sequence, issued: m.issued,
      stale: now - m.issued >= 7 * 86400, damaged: damaged,
      expired: catalog.rates.count - rates.count + (catalog.references?.count ?? 0)
        - (refs?.count ?? 0))
  }
}

/// Each file is a complete signed edition. Its sequence remains a rollback floor
/// even if a later disk error makes that edition unreadable.
public final class PriceStore: @unchecked Sendable {
  public static let limit = 512 * 1024
  public static let shared: PriceStore? = try? PriceStore(
    root: FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
      .appendingPathComponent("AgentUsageOffline/prices"), channel: .bundled(), bundled: .bundled())
  public let channel: PriceChannel
  private let root: URL
  private let lock = NSLock()
  private var current: PriceEdition
  private var floor: Int64 = 0
  private var damaged = false

  public init(
    root: URL, channel: PriceChannel, bundled: PriceCatalog,
    now: Int64 = Int64(Date().timeIntervalSince1970)
  ) {
    self.root = root
    self.channel = channel
    current = PriceEdition(
      manifest: PriceManifest(
        schema: 1, version: bundled.version, sha256: "",
        sequence: 0, issued: channel.bundled_at, expires: .max, deadlines: channel.deadlines),
      catalog: bundled)
    let files = (try? FileManager.default.contentsOfDirectory(atPath: root.path)) ?? []
    let ids = files.compactMap { $0.hasSuffix(".aup") ? Int64($0.dropLast(4)) : nil }.filter {
      $0 > 0
    }.sorted(by: >)
    floor = ids.first ?? 0
    for id in ids {
      let url = path(id)
      guard let size = try? url.resourceValues(forKeys: [.fileSizeKey]).fileSize,
        size <= Self.limit,
        let data = try? Data(contentsOf: url), let edition = try? verify(data, now: now),
        edition.manifest.sequence == id
      else {
        damaged = true
        continue
      }
      if edition.manifest.issued >= channel.bundled_at {
        current = edition
      }
      break
    }
  }

  private func path(_ id: Int64) -> URL { root.appendingPathComponent("\(id).aup") }
  private func verify(_ data: Data, now: Int64) throws -> PriceEdition {
    guard data.count > 64, data.count <= Self.limit else { throw UsageError.invalidSnapshot }
    let body = data.dropFirst(64)
    let key = try Curve25519.Signing.PublicKey(rawRepresentation: channel.key)
    guard key.isValidSignature(data.prefix(64), for: body), let split = body.firstIndex(of: 10)
    else { throw UsageError.invalidSnapshot }
    let meta = Data(body[..<split])
    let raw = Data(body[body.index(after: split)...])
    // Signed packets use compact ASCII JSON. Re-encoding rejects duplicate keys.
    for part in [meta, raw] {
      guard part.allSatisfy({ $0 < 128 }),
        try JSONSerialization.data(
          withJSONObject: JSONSerialization.jsonObject(with: part),
          options: [.sortedKeys, .withoutEscapingSlashes]) == part
      else { throw UsageError.invalidSnapshot }
    }
    let m = try JSONDecoder().decode(PriceManifest.self, from: meta)
    let catalog = try PriceCatalog.decode(raw)
    guard m.schema == 1, m.sequence > 0, m.issued > 0, m.issued <= now + 300, m.expires > m.issued,
      m.expires - m.issued <= 45 * 86400, m.version == catalog.version,
      m.sha256 == SHA256.hash(data: raw).map({ String(format: "%02x", $0) }).joined()
    else { throw UsageError.invalidSnapshot }
    return PriceEdition(manifest: m, catalog: catalog)
  }

  public func snapshot(now: Int64 = Int64(Date().timeIntervalSince1970)) -> ActivePrices {
    lock.withLock { current.active(now: now, damaged: damaged) }
  }

  public func install(_ data: Data, now: Int64 = Int64(Date().timeIntervalSince1970)) throws {
    let next = try verify(data, now: now)
    try lock.withLock {
      let id = next.manifest.sequence
      guard next.manifest.expires > now, id >= floor else { throw UsageError.invalidSnapshot }
      if id == floor && current.manifest.sequence == id {
        guard try Data(contentsOf: path(id)) == data else { throw UsageError.invalidSnapshot }
        return
      }
      guard id > floor else { throw UsageError.invalidSnapshot }
      try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
      try data.write(to: path(id), options: .atomic)
      let previous = current.manifest.sequence
      floor = id
      damaged = false
      current = next
      for name in (try? FileManager.default.contentsOfDirectory(atPath: root.path)) ?? [] {
        if name.hasSuffix(".aup"), let old = Int64(name.dropLast(4)), old < id, old != previous {
          try? FileManager.default.removeItem(at: path(old))
        }
      }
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
