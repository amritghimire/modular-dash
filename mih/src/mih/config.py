from __future__ import annotations

import os
import sys
from dataclasses import dataclass
from pathlib import Path


@dataclass(frozen=True)
class Settings:
    project_root: Path
    data_dir: Path
    state_dir: Path
    price_db: Path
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


def _state_dir(data_dir: Path) -> Path:
    """Where MIH may *write*.

    `data_dir` is bundled, read-only data. In a PyInstaller build it resolves inside the
    `_MEIPASS` extraction directory, which is temporary and not writable — so anything
    durable (the price store) must not default there.
    """
    explicit = os.environ.get("MIH_STATE_DIR")
    if explicit:
        return Path(explicit)
    if getattr(sys, "frozen", False) and "MIH_DATA_DIR" not in os.environ:
        base = os.environ.get("XDG_STATE_HOME")
        return (Path(base) if base else Path.home() / ".local" / "state") / "mih"
    return data_dir


def load_settings() -> Settings:
    project_root = _project_root()
    data_dir = Path(os.environ.get("MIH_DATA_DIR", project_root / "data"))
    state_dir = _state_dir(data_dir)
    cache_dir = Path(os.environ.get("MIH_CACHE_DIR", state_dir / "cache"))
    return Settings(
        project_root=project_root,
        data_dir=data_dir,
        state_dir=state_dir,
        price_db=Path(os.environ.get("MIH_PRICE_DB", state_dir / "prices.db")),
        cache_dir=cache_dir,
        provider_mode=os.environ.get("MIH_PROVIDER_MODE", "live").strip().lower(),
        ollama_host=os.environ.get("OLLAMA_HOST", "http://127.0.0.1:11434").rstrip("/"),
        ollama_model=os.environ.get("MIH_OLLAMA_MODEL", "llama3.1").strip(),
        intraday_cache_secs=int(os.environ.get("MIH_INTRADAY_CACHE_SECS", "30")),
        request_timeout_secs=int(os.environ.get("MIH_REQUEST_TIMEOUT_SECS", "15")),
    )

