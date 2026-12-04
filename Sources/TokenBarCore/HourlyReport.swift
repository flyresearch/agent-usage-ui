import Foundation

// Per-hour report (`HourlyReport` in types.ts).

public struct HourlyReportEntry: Decodable, Sendable {
    /// "YYYY-MM-DD HH:00" local-time slot.
    public let hour: String
    public let clients: [String]
    public let models: [String]
    public let input: Int64
    public let output: Int64
    public let cacheRead: Int64
    public let cacheWrite: Int64
    public let reasoning: Int64
    public let total: Int64
    public let messageCount: Int
    public let turnCount: Int
    public let costEstimate: Double?
    public let messageCountComplete: Bool?
    public let cost: Double

    public init(
        hour: String, clients: [String], models: [String], input: Int64, output: Int64,
        cacheRead: Int64, cacheWrite: Int64, reasoning: Int64, total: Int64, messageCount: Int,
        turnCount: Int, costEstimate: Double?, messageCountComplete: Bool?, cost: Double
    ) {
        self.hour = hour
        self.clients = clients
        self.models = models
        self.input = input
        self.output = output
        self.cacheRead = cacheRead
        self.cacheWrite = cacheWrite
        self.reasoning = reasoning
        self.total = total
        self.messageCount = messageCount
        self.turnCount = turnCount
        self.costEstimate = costEstimate
        self.messageCountComplete = messageCountComplete
        self.cost = cost
    }
}

public struct HourlyReport: Decodable, Sendable {
    public let entries: [HourlyReportEntry]
    public let unallocatedTokens: Int64?
    public let hourCoverageComplete: Bool?
    public let costEstimate: Double?
    public let totalCost: Double

    public init(
        entries: [HourlyReportEntry], unallocatedTokens: Int64?, hourCoverageComplete: Bool?,
        costEstimate: Double?, totalCost: Double
    ) {
        self.entries = entries
        self.unallocatedTokens = unallocatedTokens
        self.hourCoverageComplete = hourCoverageComplete
        self.costEstimate = costEstimate
        self.totalCost = totalCost
    }
}
