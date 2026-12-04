import Foundation

// Per-(sub-)agent report (`AgentsReport` in types.ts).

public struct AgentReportEntry: Decodable, Sendable {
    public let agent: String
    public let clients: [String]
    public let input: Int64
    public let output: Int64
    public let cacheRead: Int64
    public let cacheWrite: Int64
    public let reasoning: Int64
    public let total: Int64
    public let costEstimate: Double?
    public let messageCountComplete: Bool?
    public let cost: Double
    public let messages: Int

    public init(
        agent: String, clients: [String], input: Int64, output: Int64, cacheRead: Int64,
        cacheWrite: Int64, reasoning: Int64, total: Int64, costEstimate: Double?,
        messageCountComplete: Bool?, cost: Double, messages: Int
    ) {
        self.agent = agent
        self.clients = clients
        self.input = input
        self.output = output
        self.cacheRead = cacheRead
        self.cacheWrite = cacheWrite
        self.reasoning = reasoning
        self.total = total
        self.costEstimate = costEstimate
        self.messageCountComplete = messageCountComplete
        self.cost = cost
        self.messages = messages
    }
}

public struct AgentsReport: Decodable, Sendable {
    public let entries: [AgentReportEntry]
    public let unclassifiedTokens: Int64?
    public let costEstimate: Double?
    public let totalCost: Double
    public let totalMessages: Int

    public init(
        entries: [AgentReportEntry], unclassifiedTokens: Int64?, costEstimate: Double?,
        totalCost: Double, totalMessages: Int
    ) {
        self.entries = entries
        self.unclassifiedTokens = unclassifiedTokens
        self.costEstimate = costEstimate
        self.totalCost = totalCost
        self.totalMessages = totalMessages
    }
}
