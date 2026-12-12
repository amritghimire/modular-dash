from __future__ import annotations

from pathlib import Path

from mih.config import _project_root, load_settings


def test_project_root_from_source_tree():
    root = _project_root()
    assert (root / "src" / "mih" / "data" / "harnesses").is_dir()
    assert (root / "skills" / "mih" / "SKILL.md").is_file()


def test_project_root_when_frozen(monkeypatch, tmp_path):
    monkeypatch.setattr("mih.config.sys.frozen", True, raising=False)
    monkeypatch.setattr("mih.config.sys._MEIPASS", str(tmp_path), raising=False)
    assert _project_root() == Path(str(tmp_path))


def test_project_root_frozen_without_meipass_falls_back_to_executable_dir(monkeypatch):
    monkeypatch.setattr("mih.config.sys.frozen", True, raising=False)
    monkeypatch.delattr("mih.config.sys._MEIPASS", raising=False)
    assert _project_root() == Path(__import__("sys").executable).resolve().parent


def test_cache_dir_is_writable_state_when_frozen(monkeypatch, tmp_path):
    monkeypatch.setattr("mih.config.sys.frozen", True, raising=False)
    monkeypatch.setattr("mih.config.sys._MEIPASS", str(tmp_path / "bundle"), raising=False)
    for key in ("MIH_DATA_DIR", "MIH_STATE_DIR", "MIH_CACHE_DIR"):
        monkeypatch.delenv(key, raising=False)
    monkeypatch.setenv("XDG_STATE_HOME", str(tmp_path / "state"))
    assert load_settings().cache_dir == tmp_path / "state" / "mih" / "cache"
