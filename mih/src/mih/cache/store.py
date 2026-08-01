from __future__ import annotations

import json
from pathlib import Path
from typing import Any


class FileCache:
    def __init__(self, root: Path) -> None:
        self.root = root
        self.root.mkdir(parents=True, exist_ok=True)

    def write_json(self, key: str, payload: dict[str, Any]) -> Path:
        path = self.root / f"{key}.json"
        path.write_text(json.dumps(payload, indent=2))
        return path

    def read_json(self, key: str) -> dict[str, Any] | None:
        path = self.root / f"{key}.json"
        if not path.exists():
            return None
        return json.loads(path.read_text())

