"""Validate the release before using Docker Hub credentials."""
import os
import re
import tomllib
from pathlib import Path

tag = os.environ["TAG"]
number = r"(?:0|[1-9][0-9]*)"
version = rf"v{number}\.{number}\.{number}"
if os.environ["PRERELEASE"] == "true":
    version += rf"-(?:alpha|beta|rc)\.{number}"
if not re.fullmatch(version, tag) or len(tag) > 128:
    raise SystemExit(f"Invalid tag for this release type: {tag}")

package = tomllib.loads(Path("Cargo.toml").read_text(encoding="utf-8"))["package"]
if tag != "v" + package["version"]:
    raise SystemExit("Release tag must match Cargo.toml")
if "${MONITOR_IMAGE:-hurttttr/caseradar:latest}" not in Path("compose.yaml").read_text(encoding="utf-8"):
    raise SystemExit("Compose must default to the latest stable image")
