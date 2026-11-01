from mih.connectors.nepalstock import NepalstockProvider


class _Client:
    def __init__(self, rows):
        self.rows = rows
        self.calls = 0

    def getFloorSheet(self):
        self.calls += 1
        return self.rows


def _provider(rows):
    provider = NepalstockProvider.__new__(NepalstockProvider)
    provider._client = _Client(rows)
    return provider


ROW = {"stockSymbol": "NABIL", "buyerMemberId": "1", "sellerMemberId": "2", "contractQuantity": "10", "contractAmount": "5000", "businessDate": "2026-11-01"}


def test_second_run_reuses_the_saved_sheet(tmp_path, monkeypatch):
    monkeypatch.setenv("MIH_STATE_DIR", str(tmp_path))
    first = _provider([ROW])
    assert first.fetch_floorsheet().data[0]["symbol"] == "NABIL"
    second = _provider([])
    result = second.fetch_floorsheet()
    assert second._client.calls == 0
    assert result.data[0]["amount"] == 5000.0 and not result.is_partial


def test_stale_or_broken_cache_downloads_again(tmp_path, monkeypatch):
    monkeypatch.setenv("MIH_STATE_DIR", str(tmp_path))
    _provider([ROW]).fetch_floorsheet()
    monkeypatch.setenv("MIH_FLOORSHEET_CACHE_SECS", "-1")
    stale = _provider([ROW])
    stale.fetch_floorsheet()
    assert stale._client.calls == 1
    monkeypatch.delenv("MIH_FLOORSHEET_CACHE_SECS")
    (tmp_path / "cache" / "floorsheet.json").write_text("{not json")
    broken = _provider([ROW])
    broken.fetch_floorsheet()
    assert broken._client.calls == 1


def test_an_empty_sheet_is_not_saved(tmp_path, monkeypatch):
    monkeypatch.setenv("MIH_STATE_DIR", str(tmp_path))
    _provider([]).fetch_floorsheet()
    assert not (tmp_path / "cache" / "floorsheet.json").exists()
