"""The distribution is liminal-xiu (0.21.0, D10; it was liminal-login), while the module liminal_login and the command
liminal-login keep their names until T26. pip takes a package's name from its own metadata, so a dependent naming it
liminal-login (a requirement or a direct reference) no longer installs it: the apps' and the datastore plugin's
manifests name liminal-xiu since this release."""
from __future__ import annotations

from pathlib import Path

import pytest

tomllib = pytest.importorskip("tomllib")

ROOT = Path(__file__).resolve().parent.parent


def test_the_distribution_is_liminal_xiu_and_the_module_and_command_keep_their_names():
    project = tomllib.loads((ROOT / "pyproject.toml").read_text(encoding="utf-8"))["project"]
    assert project["name"] == "liminal-xiu"
    assert project["scripts"] == {"liminal-login": "liminal_login.cli:main"}
    assert (ROOT / "src" / "liminal_login" / "__init__.py").is_file()
