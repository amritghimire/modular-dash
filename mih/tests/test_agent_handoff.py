from mih.agent.handoff import build_handoff_prompt


def test_stock_handoff_includes_symbol():
    prompt = build_handoff_prompt("stock", symbol="NABIL")
    assert "NABIL" in prompt
    assert "MIH skill" in prompt

