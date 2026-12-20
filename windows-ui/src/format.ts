export function fmtTokens(n: number | null | undefined): string {
  if (n === null || n === undefined) return "—";
  if (n >= 1_000_000_000) return `${(n / 1_000_000_000).toFixed(2)}B`;
  if (n >= 1_000_000) return `${(n / 1_000_000).toFixed(2)}M`;
  if (n >= 1_000) return `${(n / 1_000).toFixed(1)}K`;
  return n.toLocaleString();
}

export function fmtUsd(n: number | null | undefined): string {
  if (n === null || n === undefined) return "—";
  if (n >= 1000) return `$${n.toLocaleString(undefined, { maximumFractionDigits: 0 })}`;
  if (n >= 100) return `$${n.toFixed(1)}`;
  if (n >= 1) return `$${n.toFixed(2)}`;
  if (n > 0) return `$${n.toFixed(3)}`;
  return "$0.00";
}

export function fmtInt(n: number | null | undefined): string {
  if (n === null || n === undefined) return "—";
  return n.toLocaleString();
}

export function fmtTime(iso: string | null | undefined): string {
  if (!iso) return "—";
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return iso;
  return d.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", second: "2-digit" });
}

export function fmtAgentLabel(agent: string): string {
  const map: Record<string, string> = {
    codex: "Codex",
    claude: "Claude",
    agy: "Agy",
    hermes: "Hermes",
    openclaw: "OpenClaw",
    workbuddy: "WorkBuddy",
    dsh: "DSH",
    pi: "Pi",
    opencode: "OpenCode",
    kimi: "Kimi",
    qwen: "Qwen Code",
    grok: "Grok Build",
    gemini: "Gemini CLI",
    copilot: "GitHub Copilot",
    cursor: "Cursor",
    antigravity: "Antigravity IDE",
  };
  return map[agent] ?? agent;
}

const MODEL_PALETTE = [
  "#4f8cff",
  "#22c55e",
  "#f59e0b",
  "#a855f7",
  "#ec4899",
  "#14b8a6",
  "#f97316",
  "#6366f1",
];

export function colorForKey(key: string): string {
  let h = 0;
  for (let i = 0; i < key.length; i++) {
    h = (h * 31 + key.charCodeAt(i)) >>> 0;
  }
  return MODEL_PALETTE[h % MODEL_PALETTE.length];
}

export function esc(text: string): string {
  return text
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;");
}

export function computePresetStartDay(lastDay: string | null, preset: "7d" | "30d" | "90d" | "all"): string | null {
  if (preset === "all") return null;
  const anchor = lastDay ? new Date(`${lastDay}T00:00:00Z`) : new Date();
  if (Number.isNaN(anchor.getTime())) return null;
  const days = preset === "7d" ? 6 : preset === "30d" ? 29 : 89;
  anchor.setUTCDate(anchor.getUTCDate() - days);
  return anchor.toISOString().slice(0, 10);
}
