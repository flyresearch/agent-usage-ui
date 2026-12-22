# Versioned offline usage estimates

The UI adapts the original Syrtis cost fields from normalized collector rows.
The collector never contacts a pricing endpoint. The bundled catalog is
`offline-ui/Sources/UsageCore/Resources/prices-v1.json`; each exact model entry
carries its official source URL. The [automated audit](knowledge/offline-agent-usage.md#automatic-reference-prices)
updates verified standard rates in USD per million tokens. Both desktop clients
check daily by default and hourly when a named model lacks a rate. The settings
toggle preserves an explicit opt-out.

This is current-directory repricing of known tokens, not historical actual
spend, a subscription bill or provider-specific reseller pricing. The baseline
is standard short-context inference, short-duration cache writes and peak-period
prices where applicable. Long-context premiums, fast/batch/flex modes, region,
residency, tool charges, tax and negotiated/subscription discounts are not
reconstructed from daily aggregate rows. DeepSeek's retired model IDs are not
silently mapped to their replacements. Unknown model labels stay unpriced.

Rates were verified against official model pages and the following price pages:

- The `deepseek-v4.1-flash` model label uses DeepSeek-V4.1-Flash official peak rates as a model-level reference, not a WorkBuddy reseller quote; the official endpoint is named `deepseek-flash`.
- The exact labels `qwen3.8-27b-direct` and `qwen4-35b-a3b-direct` reference their respective base models. Other suffixes require separate review. [Qwen3.8-27B](https://www.alibabacloud.com/help/en/model-studio/qwen3-8-27b) uses Singapore international rates, including $0.625 for explicit cache creation and $0.10 for ordinary cache hits per million tokens. The snapshot cannot separate implicit from explicit cache hits.
- Qwen4-35B-A3B uses the Singapore international list price, with five-minute explicit cache writes and reasoning at the output rate. [Alibaba Cloud Model Studio](https://www.alibabacloud.com/help/en/model-studio/qwen4-35b-a3b)
- GPT-6.3 Astra, GPT-6.2 Astra, Sol and Astra for Law use Standard short-context rates and the 30-minute cache-write rate. OpenAI lists the Law configuration at promotional rates through at least 2026-12-31.
- [OpenAI pricing](https://developers.openai.com/api/docs/pricing), with individual model-page URLs retained in the catalog.
- [Claude pricing](https://platform.claude.com/docs/en/about-claude/pricing).
- The self-hosted `qwen3.8-27b-uncensored` uses the [TokenFlow capability rate](https://tokenflow.dev/capabilities) already used by the deployed macOS catalogs.
- The catalog's `references` map lists exact model IDs and their base rates. Antigravity's `gemini-4-helium` references the official `gemini-helium` rate, and `gemini-4-hydrogen-tiered-high` uses Gemini 4 Hydrogen as a reference estimate. The two pre-existing Opus effort labels also reference their respective base models. Each target must have a direct rate.
- [Gemini API pricing](https://ai.google.dev/gemini-api/docs/pricing), paid tier.
  Gemini 3.6/3.8 Flash use the list price valid through 2026-12-31 and Gemini 4
  Argon and Carbon use the December 2026 standard rates. Gemini has no separate
  cache-write price, so `cache_write` is null. `gemini-helium` ($1.50 input,
  $0.075 cache read, $7.50 output/reasoning per 1M tokens, implicit caching only),
  `gemini-4-hydrogen` ($1.50 input,
  $0.075 cache read, $7.50 output/reasoning per 1M tokens) and `gemini-4-neon`
  ($3.00 input, $0.15 cache read, $15.00 output/reasoning per 1M tokens) use the
  global standard paid-tier list rates. The agy label `gemini-4-argon-trial` is not listed
  separately. Its estimate retains the earlier Argon rates ($2 input, $0.10
  cache read and $10 output per million tokens) pending review on 2026-12-15. `gemini-3.8-flash-n` has no official
  price and stays unpriced. `gpt-5.4-codex` is not on the OpenAI price page and
  stays unpriced.

`PriceCatalog` validates schema, currency, version, labels and decimal rates,
then multiplies the five mutually exclusive buckets once. Reasoning uses the
output rate. Missing rates are acceptable only for a zero-sized bucket; a
nonzero unpriced cache-write bucket leaves the whole row unpriced. Decimal
arithmetic precedes conversion to the original Syrtis presentation DTO.

The UI prefixes monetary displays with an estimate marker, shows the catalog
version and priced-token percentage for the selected machine/Agent/year, and
excludes unpriced rows from the amount. The percentage measures token coverage,
not percentage of a hypothetical full bill. Daily/monthly/model cost views use
the same row-level calculation after filtering. Unknown amounts must not appear
as measured zero. The original DTO's internal zero placeholder is accompanied
by the explicit coverage note and per-model unavailable display.

Message fields count metered assistant responses/API calls, not all conversation
messages, user turns, tool calls or JSONL lines. They are deduplicated by each
adapter's existing identity rules. Count completeness is independent from token
coverage and price coverage. Hermes uses an optional explicit api_call_count;
legacy cumulative Codex records and unattributable residuals remain unknown.

Run `make fleet-ui-check` for original-target projection checks and
`make offline-integration COLLECTOR_BINARY=ABSOLUTE_BINARY` for core pricing,
counting and collector checks. `Syrtis --fleet-report-check PRIVATE_REPORT`
validates an actual fleet envelope through the shipping projection without
printing machine IDs, usage amounts or source paths. Keep private reports and
host deployment evidence outside Git.

The catalog also includes the official short-context standard text rates for Claude Opus 4.6 and Sonnet 4.6, GPT-6.1 Terra, Gemini 2.5 Flash/Pro, Gemini 3 Flash Preview, Gemini 3.1 Flash-Lite and Gemini 3.1 Pro Preview. Gemini 2.5 Flash/Pro are scheduled to route to other models on 2026-12-01; recheck prices then. Aggregates cannot distinguish longer prompts or multimedia pricing. Internal or ambiguous model labels remain unpriced unless their model identity and pricing basis are established.

### Installed catalog verification

Build macOS and Windows from the same `prices-v1.json`. After installing each executable, run
`python3 scripts/check-installed-pricing.py EXECUTABLE offline-ui/Sources/UsageCore/Resources/prices-v1.json`
against the release checkout. The check uses the application’s bundled catalog and a synthetic row to verify the version, USD estimate, exact reference label, missing cache-write rate and unknown suffix.
