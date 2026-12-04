import Foundation

public struct MessageCount:Codable,Equatable,Sendable {
    public let known:UInt64
    public let complete:Bool
    public init(known:UInt64=0,complete:Bool=false) {self.known=known;self.complete=complete}
    public func adding(_ other:Self) throws -> Self {
        let (n,overflow)=known.addingReportingOverflow(other.known);guard !overflow else {throw UsageError.overflow}
        return Self(known:n,complete:complete && other.complete)
    }
    public static func total(_ rows:[UsageRow]) throws -> Self {
        try rows.reduce(Self(known:0,complete:true)) {try $0.adding($1.messages ?? Self())}
    }
}
public struct PriceCatalog:Decodable,Sendable {
    public struct Rate:Decodable,Sendable {
        public let input:String
        public let cache_read:String
        public let cache_write:String?
        public let output:String
        public let reasoning:String
        public let source:String
        var values:[String?] {[input,cache_read,cache_write,output,reasoning]}
    }
    private struct ParsedRate:Sendable {
        let input:Decimal
        let cacheRead:Decimal
        let cacheWrite:Decimal?
        let output:Decimal
        let reasoning:Decimal
    }
    public let schema_version:Int
    public let version:String
    public let currency:String
    public let basis:String
    public let rates:[String:Rate]
    private var parsedRates:[String:ParsedRate] = [:]
    private enum CodingKeys:String,CodingKey {
        case schema_version,version,currency,basis,rates
    }
    private static let posixLocale = Locale(identifier:"en_US_POSIX")
    private static let million = Decimal(1_000_000)
    private static func parseRate(_ text:String) throws -> Decimal {
        guard text.range(of:"^[0-9]+(\\.[0-9]{1,9})?$",options:.regularExpression) != nil,
              let n=Decimal(string:text,locale:posixLocale),n>=0,n<=1_000_000 else {throw UsageError.invalidSnapshot}
        return n
    }
    public static func decode(_ data:Data) throws -> Self {
        var c=try JSONDecoder().decode(Self.self,from:data)
        guard c.schema_version==1,c.currency=="USD",label(c.version),c.basis=="current-list-short-context-5m-cache-peak",!c.rates.isEmpty else {throw UsageError.invalidSnapshot}
        var parsed:[String:ParsedRate]=[:]
        parsed.reserveCapacity(c.rates.count)
        for (key,rate) in c.rates {
            guard label(key),URL(string:rate.source)?.scheme=="https" else {throw UsageError.invalidSnapshot}
            let input=try parseRate(rate.input)
            let cacheRead=try parseRate(rate.cache_read)
            let cacheWrite=try rate.cache_write.map(parseRate)
            let output=try parseRate(rate.output)
            let reasoning=try parseRate(rate.reasoning)
            parsed[key]=ParsedRate(input:input,cacheRead:cacheRead,cacheWrite:cacheWrite,output:output,reasoning:reasoning)
        }
        c.parsedRates=parsed
        return c
    }
    public static func bundled() throws -> Self {
        let resources: Bundle
        if Bundle.main.bundleURL.pathExtension == "app" {
            // SwiftPM's generated accessor can fall back to the development checkout.
            // Both macOS packagers install the module inside Contents/Resources.
            let moduleNames = ["Syrtis_UsageCore", "AgentUsageOffline_UsageCore"]
            guard let packaged = moduleNames.lazy.compactMap({ name in
                Bundle.main.url(forResource: name, withExtension: "bundle").flatMap(Bundle.init(url:))
            }).first else { throw UsageError.invalidSnapshot }
            resources = packaged
        } else {
            resources = Bundle.module
        }
        guard let url = resources.url(forResource: "prices-v1", withExtension: "json", subdirectory: "Resources") else {
            throw UsageError.invalidSnapshot
        }
        return try decode(Data(contentsOf:url))
    }
    public func estimate(_ row:UsageRow) throws -> Decimal? {
        let total=try row.tokens.total
        guard let rate=parsedRates[row.model] else {return total==0 ? Decimal.zero:nil}
        var result=Decimal.zero
        if row.tokens.input>0 {result += Decimal(row.tokens.input)*rate.input/Self.million}
        if row.tokens.cache_read>0 {result += Decimal(row.tokens.cache_read)*rate.cacheRead/Self.million}
        if row.tokens.cache_write>0 {
            guard let cacheWrite=rate.cacheWrite else {return nil}
            result += Decimal(row.tokens.cache_write)*cacheWrite/Self.million
        }
        if row.tokens.output>0 {result += Decimal(row.tokens.output)*rate.output/Self.million}
        if row.tokens.reasoning>0 {result += Decimal(row.tokens.reasoning)*rate.reasoning/Self.million}
        guard !result.isNaN else {throw UsageError.overflow}
        return result
    }
    public func summary(_ rows:[UsageRow]) throws -> CostEstimate {
        var sum=Decimal.zero;var priced:UInt64=0;var total:UInt64=0;var any=false;var complete=true
        for row in rows {
            let tokens=try row.tokens.total
            let (next,overflow)=total.addingReportingOverflow(tokens);guard !overflow else {throw UsageError.overflow};total=next
            if let value=try estimate(row) {sum+=value;priced+=tokens;any=true} else {complete=false}
        }
        return CostEstimate(usd:any || rows.isEmpty ? sum:nil,pricedTokens:priced,totalTokens:total,complete:complete,version:version)
    }
}
public struct CostEstimate:Sendable {
    public let usd:Decimal?
    public let pricedTokens:UInt64
    public let totalTokens:UInt64
    public let complete:Bool
    public let version:String
    public var doubleValue:Double? {usd.map{NSDecimalNumber(decimal:$0).doubleValue}}
}
