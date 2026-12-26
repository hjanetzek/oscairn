#!/usr/bin/env python3
"""Runs the boot test's UI count with stand-ins for pidof and /proc: the UI and the two log readers, which BusyBox's
pidof lists under oscairn-ui since oscairn-log links to it, count as one UI (#935)."""
import ast
from pathlib import Path
import subprocess
import tempfile

tree = ast.parse((Path(__file__).resolve().parent / "boot-test.py").read_text())
command = next(n.value.value for n in tree.body if isinstance(n, ast.Assign) and n.targets[0].id == "UI_COUNT")

with tempfile.TemporaryDirectory(prefix="oscairn-boot-ui-count-") as temporary:
    root = Path(temporary)
    for pid, name in ((101, "oscairn-ui"), (102, "oscairn-log"), (103, "oscairn-log")):
        (root / str(pid)).mkdir()
        (root / str(pid) / "comm").write_text(name + "\n")
    out = subprocess.run(["/bin/sh", "-c", 'pidof() { echo 103 102 101; }\n' + command.replace("/proc/", f"{root}/")],
                         capture_output=True, text=True, timeout=10).stdout.strip()
assert out == "ui 1", out
print("ok:", out)
