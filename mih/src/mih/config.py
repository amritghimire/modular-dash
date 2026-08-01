from __future__ import annotations

import os
import sys
from dataclasses import dataclass
from pathlib import Path


@dataclass(frozen=True)
class Settings:
    project_root: Path
    data_dir: Path
    cache_dir: Path
    provider_mode: str
    ollama_host: str
    ollama_model: str
    intraday_cache_secs: int
    request_timeout_secs: int


def _project_root() -> Path:
    # In a PyInstaller build, __file__ points into a temp extraction dir, so the
    # source-tree walk below is wrong. Bundled data is unpacked under _MEIPASS at
    # the same relative layout, so resolve from there when frozen.
    if getattr(sys, "frozen", False):
        return Path(getattr(sys, "_MEIPASS", Path(sys.executable).resolve().parent))
    return Path(__file__).resolve().parents[2]


def load_settings() -> Settings:
    project_root = _project_root()
    data_dir = Path(os.environ.get("MIH_DATA_DIR", project_root / "data"))
    cache_dir = Path(os.environ.get("MIH_CACHE_DIR", data_dir / "cache"))
    return Settings(
        project_root=project_root,
        data_dir=data_dir,
        cache_dir=cache_dir,
        provider_mode=os.environ.get("MIH_PROVIDER_MODE", "live").strip().lower(),
        ollama_host=os.environ.get("OLLAMA_HOST", "http://127.0.0.1:11434").rstrip("/"),
        ollama_model=os.environ.get("MIH_OLLAMA_MODEL", "llama3.1").strip(),
        intraday_cache_secs=int(os.environ.get("MIH_INTRADAY_CACHE_SECS", "30")),
        request_timeout_secs=int(os.environ.get("MIH_REQUEST_TIMEOUT_SECS", "15")),
    )

