from __future__ import annotations

from pathlib import Path

from mih.config import Settings


def read_skill(settings: Settings) -> str:
    path = settings.project_root / "skills" / "mih" / "SKILL.md"
    return path.read_text()

