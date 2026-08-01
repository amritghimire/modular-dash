from __future__ import annotations

import requests

from mih.config import Settings


class OllamaClient:
    def __init__(self, settings: Settings) -> None:
        self.settings = settings

    def generate(self, prompt: str, *, system: str | None = None) -> str:
        response = requests.post(
            f"{self.settings.ollama_host}/api/generate",
            json={
                "model": self.settings.ollama_model,
                "prompt": prompt,
                "system": system or "",
                "stream": False,
            },
            timeout=self.settings.request_timeout_secs,
        )
        response.raise_for_status()
        payload = response.json()
        return str(payload.get("response") or "")

