---
name: mih
description: Query the local Market Intelligence Harness for live NEPSE intelligence instead of asking the user to paste market data. Use MIH commands to fetch targeted context, then reason over MIH output inside the current session.
user-invocable: true
---

# MIH Skill

MIH is the local NEPSE market intelligence surface for this repo. Do not ask the user to paste large market data payloads when MIH can provide the context directly.

## Core rule

Start small. Pull only the MIH context needed for the task, then deepen only where the MIH output indicates more analysis is required.

## Preferred workflow

For market-wide analysis:

```bash
mih prepare eod --json
```

For stock-level analysis:

```bash
mih prepare stock <TICKER> --json
```

For sector-level analysis:

```bash
mih prepare sector <SECTOR> --json
```

For a full entry/sizing/stop plan on a candidate:

```bash
mih prepare thesis <TICKER> --budget <NPR> --json
```

For a portfolio concentration / P/L / action review:

```bash
mih prepare portfolio --deep --json
```

For an exit / profit-taking / cut plan:

```bash
mih prepare trim --json
```

For a "sell these → redeploy here" rebalancing plan:

```bash
mih prepare rebalance --json
```

To scan the whole market for confluence candidates (research shortlist, not buys):

```bash
mih prepare opportunities --json
```

For a market + portfolio risk rollup:

```bash
mih prepare risk --json
```

Also available: `mih prepare eow --json` (weekly) and `mih prepare eom --json` (monthly),
which reuse the eod harness. Findings can be tagged `core:` (rolls up into an EOD/EOW core
question) and `group:` (page display bucket); a `not assessed` (`info`) answer means the data
isn't wired yet, not a risk.

For a handoff prompt the human can paste into another agent session:

```bash
mih agent handoff eod
mih agent handoff stock <TICKER>
```

## Guidance

- Treat MIH as the source of live market context in this repo.
- Prefer `--json` first when you need structured follow-up reasoning.
- Use markdown output when you want the final human-facing report directly.
- If MIH flags “stocks requiring further analysis” or “things to monitor”, use those to decide which follow-up MIH commands to run.
- Do not duplicate MIH’s hidden harness logic in your own prompt text. Ask MIH for the command output instead.
- Portfolio-aware commands (`portfolio`, `trim`, `rebalance`) read `data/portfolio.csv` unless `--file` is given.
- Never emit blind buy/sell tips; always tie a recommendation to MIH output, confidence, and risks, and defer the decision to the user.

## How the human launches you (command line)

The user runs one of these; load this skill and drive the `mih` CLI to answer:

```bash
claude -p "Use the mih skill to analyze today's NEPSE market and flag names to watch." --allowedTools "Bash(mih:*)"
claude -p "Use the mih skill: review my portfolio, what should I trim and rebalance?" --allowedTools "Bash(mih:*)"
claude -p "Use the mih skill to build a thesis on SHINE for a 60k buy." --allowedTools "Bash(mih:*)"
```

