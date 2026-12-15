# Rule packs

A rule pack holds the limits, thresholds and risk-matrix bands a client sets, so the calculators
(`hse-calculators`) and, later, incident severity (C4) use the client's figures and not generic ones.
The format is `hse_calculators::packs::RulePack`; `cargo test -p hse-calculators --features packs`
loads and validates every `*.toml` file here.

| file | client | status |
|---|---|---|
| `generic.toml` | none: OSHA, ACGIH, NIOSH and ASME fallbacks, plus two planning defaults | draft (never approved by a client) |

## Adding a client pack (Aramco first)

1. Copy `generic.toml` to `<client>.toml` and set `[pack]`: `id` (the file stem), `version` (`1.0.0`),
   `client`, `effective`, and `document`: the client documents and their revisions.
2. Replace each value with the client's figure, and its `source` with the document, clause and page.
   Delete a section the client does not set; the calculators then use their fallback and the console
   says which.
3. Replace the risk matrix with the client's: its size, every band's `max_score` (likelihood ×
   severity), the client's band name and required action, the generic `band` it corresponds to, and
   the `incident_severity` (low, medium, high, critical) an incident in that band gets.
4. Leave `status = "draft"` until two people have checked every value against the documents; then set
   `status = "approved"` and list both in `approved_by`. A pack that says approved with fewer than two
   different approvers does not load.
5. Never edit an approved version in place: raise `version` and approve again. The server writes
   each pack's SHA-256 to the evidence log at start-up, so every record can be traced to the exact file.

A site picks its pack in `site.toml`:

```toml
[hse]
pack = "rules/packs/aramco.toml"
```
