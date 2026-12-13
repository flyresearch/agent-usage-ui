export interface Tokens {
  input: number;
  cache_read: number;
  cache_write: number;
  output: number;
  reasoning: number;
}

export interface MessageCount {
  known: number;
  complete: boolean;
}

export interface CostEstimate {
  usd: number | null;
  priced_tokens: number;
  total_tokens: number;
  complete: boolean;
  version: string;
}

export interface HostSummary {
  host_id: string;
  state: string;
  included: boolean;
  last_success_at: string | null;
  last_attempt_at: string | null;
  error: string | null;
  failed_source_id: string | null;
  total_tokens: number | null;
  estimated_usd: number | null;
  coverage_complete: boolean;
  source_count: number;
}

export interface OverviewSummary {
  tokens: Tokens;
  total_tokens: number;
  messages: MessageCount;
  cost: CostEstimate;
  unallocated_tokens: number;
  unallocated_hour_tokens: number;
  active_days: number;
}

export interface DailyEntry {
  day: string;
  tokens: Tokens;
  total_tokens: number;
  messages: MessageCount;
  estimated_usd: number | null;
  by_agent: Record<string, number>;
}

export interface HourlyEntry {
  hour: number;
  tokens: Tokens;
  total_tokens: number;
  messages: MessageCount;
  estimated_usd: number | null;
}

export interface ModelEntry {
  model: string;
  tokens: Tokens;
  total_tokens: number;
  messages: MessageCount;
  estimated_usd: number | null;
  priced: boolean;
  reference_model: string | null;
  missing_rate: "model" | "cache_write" | null;
  share_pct: number;
}

export interface RoleEntry {
  role: string;
  tokens: Tokens;
  total_tokens: number;
  messages: MessageCount;
  share_pct: number;
}

export interface AgentEntry {
  agent: string;
  tokens: Tokens;
  total_tokens: number;
  messages: MessageCount;
  estimated_usd: number | null;
  share_pct: number;
  roles: RoleEntry[];
}

export interface SourceDiagnostic {
  host_id: string;
  source_id: string;
  status: string;
  files: number;
  cache_hits: number;
  warning_count: number;
}

export interface DashboardProjection {
  mode: "local" | "fleet";
  generated_at: string;
  complete: boolean;
  coverage_complete: boolean;
  has_data: boolean;
  available_hosts: string[];
  available_agents: string[];
  available_models: string[];
  first_day: string | null;
  last_day: string | null;
  hosts: HostSummary[];
  overview: OverviewSummary;
  daily: DailyEntry[];
  hourly: HourlyEntry[];
  models: ModelEntry[];
  agents: AgentEntry[];
  roles: RoleEntry[];
  sources: SourceDiagnostic[];
}

export type SyncMode = "local" | "fleet" | "mirror";

export interface AppSettings {
  executable: string;
  configuration: string;
  state_directory: string;
  fleet_mode: boolean;
  sync_mode: SyncMode;
  mirror_ssh_destination: string;
  mirror_remote_executable: string;
  mirror_remote_config: string;
  mirror_remote_store: string;
  auto_prices: boolean;
  auto_refresh: boolean;
  refresh_interval_seconds: number;
  launch_at_login: boolean;
  language: "system" | "en" | "zh-Hans" | "zh-Hant";
  theme: "system" | "dark" | "light";
  pin_window: boolean;
}

export interface AppStatePayload {
  settings: AppSettings;
  price_status: string;
  refreshing: boolean;
  last_error: string | null;
  last_refresh_at: string | null;
  projection: DashboardProjection | null;
}

export interface FilterParams {
  host_id?: string | null;
  agent?: string | null;
  model?: string | null;
  start_day?: string | null;
  end_day?: string | null;
  preset?: DatePreset | null;
}

export type TabId = "overview" | "daily" | "hourly" | "models" | "agents" | "settings";
export type DatePreset = "7d" | "30d" | "90d" | "all";
