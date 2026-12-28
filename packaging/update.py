"""Points Homebrew, Scoop and WinGet at a new release.

    python3 packaging/update.py 0.1.0 <folder with the downloads>

Only touches what the folder has a download for: Windows and Mac are published
separately.
"""

import hashlib
import pathlib
import re
import sys

version, folder = sys.argv[1], pathlib.Path(sys.argv[2])
root = pathlib.Path(__file__).resolve().parent.parent


def sha(name):
    return hashlib.sha256((folder / name).read_bytes()).hexdigest()


def edit(path, *changes):
    text = (root / path).read_text()
    for pattern, new in changes:
        text, n = re.subn(pattern, new, text, flags=re.M)
        if not n:
            sys.exit(f"{path}: nothing matches {pattern}")
    (root / path).write_text(text, newline="\n")


if (folder / "Halflight-mac.dmg").exists():
    edit(
        "Casks/halflight.rb",
        (r'^  version ".*"', f'  version "{version}"'),
        (r"^  sha256 .*", f'  sha256 "{sha("Halflight-mac.dmg")}"'),
    )

if (folder / "Halflight-windows.exe").exists():
    edit(
        "bucket/halflight.json",
        (r'^    "version": ".*"', f'    "version": "{version}"'),
        (r"download/v[0-9][^/]*/", f"download/v{version}/"),
        (r'"hash": ".*"', f'"hash": "{sha("Halflight-windows-portable.zip")}"'),
    )
    name = "packaging/winget/divine-benevolence.Halflight"
    for part in ("", ".installer", ".locale.en-US"):
        edit(f"{name}{part}.yaml", (r"^PackageVersion: .*", f"PackageVersion: {version}"))
    edit(
        f"{name}.installer.yaml",
        (r"download/v[^/]*/", f"download/v{version}/"),
        (r"InstallerSha256: .*", f"InstallerSha256: {sha('Halflight-windows.exe').upper()}"),
    )
