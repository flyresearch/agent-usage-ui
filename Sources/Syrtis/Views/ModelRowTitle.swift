import SwiftUI
import TokenBarCore

/// Resolve collisions after filtering, without changing the accounting groups.
struct ModelRowTitle: View {
    let model: String
    let clients: Set<String>

    nonisolated static func repeated(_ names: [String]) -> Set<String> {
        var seen = Set<String>()
        return Set(names.filter { !seen.insert($0).inserted })
    }

    nonisolated static func agentLabel(_ clients: Set<String>) -> String {
        clients.sorted().map { $0 == "dsh" ? "DSH" : ClientRegistry.shortName($0) }
            .joined(separator: " + ")
    }

    var body: some View {
        HStack(spacing: 5) {
            Text(model)
                .lineLimit(1)
                .truncationMode(.middle)
            if !clients.isEmpty {
                Text(Self.agentLabel(clients))
                    .font(.caption2.weight(.medium))
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                    .minimumScaleFactor(0.85)
                    .padding(.horizontal, 5)
                    .padding(.vertical, 1)
                    .background(.secondary.opacity(0.1), in: Capsule())
                    .layoutPriority(1)
            }
        }
        .accessibilityElement(children: .combine)
    }
}
