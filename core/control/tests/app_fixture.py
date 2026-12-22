# SPDX-License-Identifier: AGPL-3.0-or-later
"""Make the signed app packages used by app_install.txt.

usage: app_fixture.py OSCAIRN-SIGN OUTPUT-FOLDER
The key seed is replay.cpp's deterministic test seed (replay.cpp:433); its public key was
derived with oscairn-sign file/verify-file. All builds come from rules.rs's PLATFORMS (line 64),
so the archive is identical on every replay host.
"""
import json
import subprocess
import sys
import tempfile
from pathlib import Path

sign = Path(sys.argv[1]).resolve()
out = Path(sys.argv[2]).resolve()
out.mkdir(parents=True, exist_ok=True)
platforms = ("linux-arm64", "linux-x86_64", "macos-arm64", "macos-x86_64", "windows-x86_64")

with tempfile.TemporaryDirectory(prefix="app-fixture-", dir=out.parent) as temporary:
    root = Path(temporary)
    key = root / "replay.key"
    subprocess.run([str(sign), "key", str(key)], check=True, stdout=subprocess.DEVNULL)  # a file private to this user, then the fixed seed in it
    key.write_bytes(b"oscairn-key-1\n4ccd089b28ff96da9db6c346ec114e0f5b8a319f35aba624da8cf6ed4fb8a6fb\n")
    for version in ("1.0.0", "2.0.0"):
        command = [str(sign), "package", "--key", str(key), "--id", "com.example.gig-package",
                   "--name", "Gig", "--release", version, "--license", "MIT"]
        for platform in platforms:
            folder = root / version / platform
            (folder / "bin").mkdir(parents=True)
            manifest = {
                "format": "oscairn.app",
                "version": 1,
                "id": "com.example.gig",
                "appVersion": version,
                "name": "Gig",
                "builds": {platform: "bin/gig"},
                "permissions": ["library"],
            }
            # Padded to the longest platform name, so the host's installed size is the same on every host.
            (folder / "app.json").write_text(json.dumps(manifest) + " " * (len(max(platforms, key=len)) - len(platform)))
            program = folder / "bin" / "gig"
            program.write_bytes(b"#!/bin/sh\nexit 0\n")
            program.chmod(0o755)
            subprocess.run([str(sign), "app", str(key), platform, str(folder)], check=True)
            command += ["--app", f"{platform}={folder}"]
        archive = out / f"app-v{version[0]}.olib"
        archive.unlink(missing_ok=True)
        command.append(str(archive))
        subprocess.run(command, check=True)
