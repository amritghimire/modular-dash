from __future__ import annotations


def build_handoff_prompt(target: str, symbol: str | None = None) -> str:
    if target == "stock" and symbol:
        return (
            "I have MIH available locally in this repo. Load the MIH skill and use MIH to "
            f"analyze stock `{symbol.upper()}` for me. Start with `mih prepare stock {symbol.upper()} --json`, "
            "then pull only the additional MIH context needed to explain the setup, risks, and next actions."
        )
    return (
        "I have MIH available locally in this repo. Load the MIH skill and use MIH to analyze "
        "the NEPSE market for me. Start with `mih prepare eod --json`, then pull deeper stock or sector "
        "context only where MIH indicates further analysis is needed."
    )

