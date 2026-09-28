# PyInstaller spec for the standalone `mih` binary.
#
# Bundles the packaged runtime data (harnesses/lessons/scoring YAML + the agent
# SKILL.md) at the SAME relative layout the source tree uses, so config._project_root()
# resolves `project_root / "src/mih/data"` and `project_root / "skills/mih/SKILL.md"`
# unchanged inside a frozen build. Also pulls in the lazily-imported live `nepse`
# provider (submodules + its package data) via collect_all.
#
# Build: pyinstaller mih.spec   ->   dist/mih
from PyInstaller.utils.hooks import collect_all

datas = [
    ("src/mih/data", "src/mih/data"),
    ("skills/mih/SKILL.md", "skills/mih"),
]
binaries = []
# `mih.store` and `mih.costs` are imported inside functions (lazily, so a missing store
# never breaks a fetch), and `sqlite3` only through `mih.store`. Named explicitly for the
# same reason `nepse` is: a frozen build that silently drops them would lose the price
# history and the fee engine at runtime, not at build time.
hiddenimports = [
    "nepse",
    "sqlite3",
    "mih.costs",
    "mih.store",
    "mih.store.prices",
    "mih.store.sync",
    "mih.backtest",
    "mih.backtest.engine",
    "mih.backtest.signals",
    "mih.backtest.validate",
    "mih.normalize.riskmetrics",
]

# nepse is imported lazily inside NepalstockProvider and ships package data used
# for request signing; collect_all grabs its modules, data, and dynamic libs.
try:
    nepse_datas, nepse_binaries, nepse_hidden = collect_all("nepse")
    datas += nepse_datas
    binaries += nepse_binaries
    hiddenimports += nepse_hidden
except Exception as exc:  # nepse not installed -> core-only binary, live degrades gracefully
    print(f"[mih.spec] nepse not bundled ({exc}); live market breadth will degrade at runtime")

a = Analysis(
    ["src/mih/cli.py"],
    pathex=["src"],
    binaries=binaries,
    datas=datas,
    hiddenimports=hiddenimports,
    hookspath=[],
    runtime_hooks=[],
    excludes=[],
    noarchive=False,
)

pyz = PYZ(a.pure)

# onedir: keep Python and bundled data beside the executable, without unpacking on each run.
exe = EXE(
    pyz,
    a.scripts,
    [],
    exclude_binaries=True,
    name="mih",
    debug=False,
    bootloader_ignore_signals=False,
    strip=False,
    upx=False,
    console=True,
)
coll = COLLECT(exe, a.binaries, a.datas, strip=False, upx=False, name="mih")
