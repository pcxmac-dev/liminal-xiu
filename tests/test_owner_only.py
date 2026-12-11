"""Grok Bot's G1 and G2 (2026-12-10): the login is this OS account's alone.

- G1: a passwordless sign-in is refused (403) to a loopback request of another OS account (web.this_account, libs
  1.119.0), and taken from this account's (this process's own requests, the live check).
- G2: the passwords the login keeps (the secret user's, each passwordless user's) are sealed with this account's key,
  kept apart from users.db: the file holds no password in the clear; one an older login kept in the clear is sealed when
  the file is opened, and opens the same; under another key it opens as nothing (that user is then refused without a
  password, never let in).
- G2: users.db, a vault and their folders are this account's alone: 0600/0700 off Windows (an older login's 0644 file
  and 0755 folder too); on Windows a new folder has no one else in its list.

Every file is in the test's own folder (conftest: the login's, the sealing key's). No test starts a process."""
from __future__ import annotations

import os
import sqlite3
import stat

import pytest

from liminal_libs import web
from liminal_login import users as users_mod
from liminal_login.users import PASSWORDLESS, SEALED, SECRET_KEYS, UserStore
from liminal_login.vault import KeyPairStore

from test_app import _call


def _raw(path):
    con = sqlite3.connect(str(path))
    try:
        return dict(con.execute("SELECT key, value FROM settings").fetchall())
    finally:
        con.close()


def test_kept_passwords_are_sealed_and_open_the_same(tmp_path):
    store = UserStore(tmp_path / "login" / "users.db")
    name, password = store.make_secret()
    _, plain = store.make_passwordless("default")
    raw = _raw(store.path)
    assert raw[SECRET_KEYS[1]].startswith(SEALED) and raw[PASSWORDLESS + "default"].startswith(SEALED)
    assert password not in store.path.read_bytes().decode("latin-1") and plain not in str(raw)
    assert store.secret_kept() == (name, password) and store.passwordless_kept()["default"] == plain
    assert store.verify(name, password) is not None


def test_an_older_logins_clear_passwords_are_sealed_on_opening(tmp_path):
    path = tmp_path / "login" / "users.db"
    store = UserStore(path)
    name, password = store.make_secret()
    store._con.execute("UPDATE settings SET value = ? WHERE key = ?", (password, SECRET_KEYS[1]))  # as 0.23.3 kept it
    store._con.commit()
    store._con.close()
    assert _raw(path)[SECRET_KEYS[1]] == password
    again = UserStore(path)
    assert _raw(path)[SECRET_KEYS[1]].startswith(SEALED) and again.secret_kept() == (name, password)


def test_under_another_key_a_kept_password_opens_as_nothing(tmp_path, monkeypatch):
    path = tmp_path / "login" / "users.db"
    UserStore(path).make_secret()
    monkeypatch.setenv(users_mod.SEAL_DIR, str(tmp_path / "another"))  # a copy of users.db on another account
    stolen = UserStore(path)
    assert stolen.secret_kept() is None
    with pytest.raises(ValueError):  # the secret user is now one with a password of its own: refused without it
        stolen.make_secret()


@pytest.mark.skipif(os.name != "posix", reason="file modes: off Windows")
def test_the_files_and_folders_are_this_accounts_alone(tmp_path):
    folder = tmp_path / "login"
    folder.mkdir(mode=0o755)
    (folder / "users.db").touch(mode=0o644)  # an older login's
    os.chmod(folder / "users.db", 0o644)
    UserStore(folder / "users.db")
    KeyPairStore(folder / "users" / "ada.db", os.urandom(32))
    for p in (folder, folder / "users"):
        assert stat.S_IMODE(p.stat().st_mode) == 0o700
    for p in (folder / "users.db", folder / "users" / "ada.db"):
        assert stat.S_IMODE(p.stat().st_mode) == 0o600


@pytest.mark.skipif(os.name != "nt", reason="access lists: Windows")
def test_a_new_folder_on_windows_lets_no_one_else_in(tmp_path):
    from liminal_libs.logbook import winacl

    UserStore(tmp_path / "login" / "users.db")
    assert winacl.others(tmp_path / "login") == []


def test_g1_another_accounts_loopback_request_gets_no_passwordless_sign_in(served, monkeypatch):
    app, port, lines = served
    assert _call(port, "POST", "/api/sign-in/secret", {"name": "secret"})[0] == 200  # this account's (live)
    monkeypatch.setattr(web, "this_account", lambda handler: False)
    assert _call(port, "POST", "/api/sign-in/secret", {"name": "secret"})[0] == 403
    assert _call(port, "POST", "/api/sign-in/secret", {"name": "default"})[0] == 403
