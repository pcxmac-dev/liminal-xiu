"""The users (the user, 2026-11-04: "username and password are the first things that identify" a
user; "the login app is going to need a database for storing user/passwords/account info"; 2026-11-06:
"sign up lets you put in an email and sends an email to an email account, which you then enter the
4-6 digit code back in to the signup prompt to generate a new user, password, etcc"): a SQLite file of
users, each with the salt and parameters of their unlock key, the verifier of their password, their
vault key wrapped under the unlock key (crypto.py), their email and when it was verified; and the
sign-ups under way: an email, the code mailed to it (kept as a salted hash, with its expiry and the
tries made) and, once the code came back right, the proof of that for the step that chooses the
name and the password. Nothing in the file opens a vault without the password. The pairs themselves
are each user's own store (vault.py)."""
from __future__ import annotations

import base64
import json
import os
import re
import sqlite3
import threading
from dataclasses import dataclass, field
from datetime import datetime, timedelta, timezone
from pathlib import Path

from . import crypto

NAME_MAX = 40
PASSWORD_MIN = 8
PASSWORD_MAX = 512
EMAIL_MAX = 254
CONTROL = re.compile(r"[\x00-\x1f\x7f]")
EMAIL = re.compile(r"^[^@\s]+@[^@\s]+\.[^@\s]+$")
CODE_MINUTES = 15.0  # a code's life
CODE_TRIES = 5  # wrong codes before a code is spent: its sign-up then waits for a new one
RESEND_SECONDS = 60.0  # no new code sooner than this after the last went out, or after its tries were spent
NEW_CODE = f"a new one can be sent in {int(RESEND_SECONDS)} seconds"  # said with the wrong code that spends a code's tries
COMPLETE_MINUTES = 30.0  # after the code came back right: this long to choose the name and the password

SCHEMA = """
CREATE TABLE IF NOT EXISTS users (
    name TEXT PRIMARY KEY COLLATE NOCASE,
    salt BLOB NOT NULL,
    kdf TEXT NOT NULL,              -- the unlock key's derivation (json: name, n, r, p, length)
    verifier BLOB NOT NULL,         -- a hash of the unlock key, never the password
    vault_nonce BLOB NOT NULL,
    vault_wrapped BLOB NOT NULL,    -- the vault key, sealed under the unlock key
    created_at TEXT NOT NULL,
    seen_at TEXT,                   -- the last sign-in
    email TEXT COLLATE NOCASE,      -- the address the account was made with (0.1.0: none)
    verified_at TEXT                -- when its code came back
);
CREATE TABLE IF NOT EXISTS signups (
    email TEXT PRIMARY KEY COLLATE NOCASE,
    code_salt BLOB NOT NULL,
    code_hash BLOB NOT NULL,        -- the code mailed, as a salted hash
    tries INTEGER NOT NULL DEFAULT 0,
    sent_at TEXT NOT NULL,          -- when its code went out; its tries spent, when the last was (0.20.0)
    expires_at TEXT NOT NULL,
    created_at TEXT NOT NULL,
    verified_at TEXT,               -- when the code came back right
    token_hash BLOB                 -- the proof given then, for the step that makes the account
);
CREATE TABLE IF NOT EXISTS settings (
    key TEXT PRIMARY KEY,           -- the login's own values: the secret user's name and password (0.14.1)
    value TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
"""
SECRET_NAME = "secret"  # the secret user's name the first time; after that, the value kept in settings
SECRET_KEYS = ("secret_user", "secret_password")
# A second user in without a password (0.17.0; the user, 2026-11-15: "create a second 'default' user with no login, to
# test multiple logins and see if the code holds"): made the first time its name is typed, like the secret user, its
# random password kept under PASSWORDLESS + its name. Any name kept so comes in without a password; only this one is
# made when asked for. It is an ordinary user: the secret user alone is the login's admin.
DEFAULT_NAME = "default"
PASSWORDLESS = "passwordless:"
ADDED_COLUMNS = (("email", "TEXT COLLATE NOCASE"), ("verified_at", "TEXT"))  # 0.2.0, on a 0.1.0 file


def now_iso() -> str:
    return datetime.now(timezone.utc).isoformat(timespec="seconds")


class WrongCode(ValueError):
    """A code typed that is not the one mailed: a try spent. Told apart from the other refusals of a code (no sign-up
    under way, a code expired or spent) because it is the one that was a guess: the app counts it as it counts a wrong
    password (throttle.py)."""


class WrongPassword(ValueError):
    """The current password given for a change is not the user's. Told apart from a new password refused (too short)
    because it is the one that was a guess: the app counts it as a failed sign-in (throttle.py; item 14's review, A6)."""


def _refuse_again(row, sooner_than: float) -> None:
    """Whether a sign-up under way may be begun again or given a new code (the review of 2026-11-21, item 26): anyone
    could begin one again at once, with no time check, so the limit on new codes was nothing, a stranger could send
    codes to an address as fast as they liked, and a sign-up already verified (its name and password being chosen) was
    wiped, its proof made worthless. Now one that has expired may always begin again; one verified never, until it
    expires; and a new code waits `sooner_than` seconds after the last went out, or, its tries spent, after the last
    of them (0.20.0: `sent_at` is moved there and the sign-up kept that long, verify_signup). ValueError says which."""
    now = datetime.now(timezone.utc)
    if datetime.fromisoformat(row["expires_at"]) < now:
        return
    if row["verified_at"] is not None:
        raise ValueError("that address was verified already and its account is being made: finish that, "
                         "or ask again once it has expired")
    if (now - datetime.fromisoformat(row["sent_at"])).total_seconds() < sooner_than:
        if row["tries"] >= CODE_TRIES:
            raise ValueError(f"the tries of the last code are spent, and a new one goes out no sooner than "
                             f"{int(sooner_than)} seconds after the last of them: ask again then")
        raise ValueError(f"a code went out less than {int(sooner_than)} seconds ago: look for it, then ask again")


def _at(minutes: float) -> str:
    return (datetime.now(timezone.utc) + timedelta(minutes=minutes)).isoformat(timespec="seconds")


def clean_name(name) -> str:
    """A user's name: 1 to 40 characters, no control characters and no @, spaces trimmed. An @ is what says a user of
    another login (name@their.domain), whose password goes to their own login: a user here named so had their
    password sent to that host at every sign-in (0.17.3; the review of 2026-11-21, item 26)."""
    name = str(name or "").strip()
    if not name or len(name) > NAME_MAX or CONTROL.search(name):
        raise ValueError(f"a user's name is 1 to {NAME_MAX} characters")
    if "@" in name:
        raise ValueError("a user's name has no @ (name@domain is a user of another login); the address goes in email")
    return name


def clean_email(email) -> str:
    email = str(email or "").strip().lower()
    if not email or len(email) > EMAIL_MAX or not EMAIL.match(email):
        raise ValueError("an email address is needed, like you@example.com")
    return email


def check_password(password) -> str:
    password = str(password or "")
    if len(password) < PASSWORD_MIN:
        raise ValueError(f"a password is at least {PASSWORD_MIN} characters")
    if len(password) > PASSWORD_MAX:
        raise ValueError(f"a password is at most {PASSWORD_MAX} characters")
    return password


@dataclass
class User:
    """A signed-in user: who, since when, and the keys that open their store (in memory only)."""

    name: str
    created_at: str
    seen_at: str | None
    kdf: dict
    salt: bytes = field(repr=False)
    unlock_key: bytes = field(repr=False)
    vault_key: bytes = field(repr=False)
    email: str | None = None
    verified_at: str | None = None

    @property
    def unlock_fingerprint(self) -> str:
        return crypto.fingerprint(self.unlock_key)

    @property
    def vault_fingerprint(self) -> str:
        return crypto.fingerprint(self.vault_key)

    def as_dict(self) -> dict:
        """What the page and the clients see: never a key."""
        return {"name": self.name, "createdAt": self.created_at, "seenAt": self.seen_at, "email": self.email,
                "verified": self.verified_at is not None}


def _material(name: str, password: str) -> tuple:
    """What a user's row keeps of a password (the salt, the KDF, the verifier, the vault key
    wrapped), and the two keys themselves for the caller that signs the user in at once."""
    salt = crypto.new_salt()
    kdf = dict(crypto.KDF)
    unlock = crypto.derive(password, salt, kdf)
    vault_key = crypto.new_key()
    nonce, wrapped = crypto.seal(unlock, vault_key, name.encode("utf-8"))
    return salt, kdf, crypto.verifier(unlock), nonce, wrapped, unlock, vault_key


SEALED = "sealed1:"  # 0.23.4 (G2): a kept password sealed with this account's key, never in the clear
SEAL_DIR = "LIMINAL_SEAL_DIR"  # where the sealing key is kept: ~/.liminal/seal by default, never beside users.db
JOURNALS = ("-wal", "-shm", "-journal")  # SQLite's files beside a database, made with its mode


def private_file(path: Path) -> None:
    """0.23.4 (Grok Bot's G2): a database file of the login kept this account's alone, made so before SQLite opens it.
    Its folder: off Windows 0700 (an older login's too); on Windows a new one gets the private list (SYSTEM,
    Administrators and this account), an existing one keeps its own (the profile's, private already). The file and its
    journals: 0600 off Windows, made so before anything is written."""
    path = Path(path)
    folder = path.parent
    if not folder.exists():
        folder.parent.mkdir(parents=True, exist_ok=True)
        if os.name == "nt":
            try:
                from liminal_libs.logbook import winacl

                winacl.make_private(folder)
            except FileExistsError:
                pass
            except OSError:
                folder.mkdir(exist_ok=True)
        else:
            folder.mkdir(exist_ok=True, mode=0o700)
    if os.name != "posix":
        return
    try:
        os.chmod(folder, 0o700)
    except OSError:  # a folder of another account's, given by a plugin: its own mode stays
        pass
    try:
        os.close(os.open(path, os.O_RDWR | os.O_CREAT, 0o600))
    except OSError:  # one SQLite cannot open either: it says so itself
        return
    for p in (path, *(path.with_name(path.name + j) for j in JOURNALS)):
        try:
            os.chmod(p, 0o600)
        except OSError:  # not there (a journal), or not this account's
            pass


def _seal_key() -> bytes:
    """This account's sealing key (G2): 32 bytes kept owner-only under LIMINAL_SEAL_DIR (~/.liminal/seal), apart from
    the users' file, so a copy of users.db alone opens no vault."""
    from liminal_libs import config, host

    where = Path(config.setting(SEAL_DIR) or Path.home() / ".liminal" / "seal")
    return bytes.fromhex(host.owner_key(where / "key").decode("ascii"))


def kept_password(key: str) -> bool:
    """Whether a value of the login's own (`key`) is a password it keeps: the secret user's, a passwordless user's."""
    return key == SECRET_KEYS[1] or key.startswith(PASSWORDLESS)


class UserStore:
    """The users' file. One connection, used from the server's threads under a lock."""

    def __init__(self, path: Path):
        self.path = Path(path)
        private_file(self.path)
        self._lock = threading.Lock()
        self._key: bytes | None = None
        self._con = sqlite3.connect(str(self.path), check_same_thread=False)
        self._con.row_factory = sqlite3.Row
        with self._lock:
            self._con.executescript(SCHEMA)
            self._seal_kept()
            have = {r["name"] for r in self._con.execute("PRAGMA table_info(users)")}
            for column, kind in ADDED_COLUMNS:
                if column not in have:
                    self._con.execute(f"ALTER TABLE users ADD COLUMN {column} {kind}")
            have = {r["name"] for r in self._con.execute("PRAGMA table_info(signups)")}
            if "token_hash" not in have:  # a 0.2.0 file: its sign-ups under way are dropped
                self._con.execute("DROP TABLE signups")
                self._con.executescript(SCHEMA)
            self._con.commit()

    def close(self) -> None:
        with self._lock:
            self._con.close()

    # -- the users ---------------------------------------------------------------------------------
    def count(self) -> int:
        with self._lock:
            return self._con.execute("SELECT COUNT(*) FROM users").fetchone()[0]

    def names(self) -> list[dict]:
        """Every user, the last signed in first: name, createdAt, seenAt, email, verified; nothing of
        their keys."""
        with self._lock:
            rows = self._con.execute("SELECT name, created_at, seen_at, email, verified_at FROM users "
                                     "ORDER BY seen_at IS NULL, seen_at DESC, created_at").fetchall()
        return [{"name": r["name"], "createdAt": r["created_at"], "seenAt": r["seen_at"], "email": r["email"],
                 "verified": r["verified_at"] is not None} for r in rows]

    def has_email(self, email: str) -> bool:
        """Whether a user here signs in with this address (an @ typed may be theirs, not another login's user)."""
        with self._lock:
            return self._con.execute("SELECT 1 FROM users WHERE email = ?", (str(email or "").strip(),)).fetchone() is not None

    def exists(self, name: str) -> bool:
        with self._lock:
            return self._con.execute("SELECT 1 FROM users WHERE name = ?", (str(name or "").strip(),)).fetchone() is not None

    def _row(self, who: str):
        """A user's row by name, or by email when `who` holds an @ (and by name then too: a user made before 0.17.3 may
        be named with one)."""
        who = str(who or "").strip()
        with self._lock:
            if "@" in who:
                row = self._con.execute("SELECT * FROM users WHERE email = ?", (who,)).fetchone()
                if row is not None:
                    return row
            return self._con.execute("SELECT * FROM users WHERE name = ?", (who,)).fetchone()

    def _refuse_taken(self, name: str | None, email: str | None) -> None:
        """Under the lock: ValueError when the name or the email is a user's already."""
        if name and self._con.execute("SELECT 1 FROM users WHERE name = ?", (name,)).fetchone():
            raise ValueError(f"there is a user named {name!r} already")
        if email and self._con.execute("SELECT 1 FROM users WHERE email = ?", (email,)).fetchone():
            raise ValueError("there is a user with that email address already: sign in instead")

    def _insert(self, name: str, email: str | None, verified_at: str | None, material: tuple, seen: str | None = None) -> str:
        """Under the lock: the user's row from the password's material; returns created_at."""
        salt, kdf, verifier, nonce, wrapped, _, _ = material
        created = now_iso()
        self._con.execute("INSERT INTO users (name, salt, kdf, verifier, vault_nonce, vault_wrapped, created_at, seen_at, "
                          "email, verified_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                          (name, salt, json.dumps(kdf), verifier, nonce, wrapped, created, seen, email, verified_at))
        return created

    def create(self, name, password, email=None) -> User:
        """A new user without a code (the command line, a signed-in user adding one): a salt, the
        unlock key from the password, a vault key wrapped under it; the email, if given, unverified."""
        name, password = clean_name(name), check_password(password)
        email = clean_email(email) if email else None
        material = _material(name, password)
        with self._lock:
            self._refuse_taken(name, email)
            created = self._insert(name, email, None, material)
            self._con.commit()
        return User(name, created, None, material[1], material[0], material[5], material[6], email)

    def verify(self, who, password) -> User | None:
        """The user when the name (or email) and password are theirs (their sign-in noted), else None.
        A wrong name and a wrong password cost the same (the key is derived either way)."""
        row = self._row(who)
        salt = row["salt"] if row else crypto.new_salt()
        kdf = json.loads(row["kdf"]) if row else dict(crypto.KDF)
        unlock = crypto.derive(str(password or ""), salt, kdf)
        if row is None or not crypto.same(crypto.verifier(unlock), row["verifier"]):
            return None
        try:
            vault_key = crypto.unseal(unlock, row["vault_nonce"], row["vault_wrapped"], row["name"].encode("utf-8"))
        except crypto.Locked:
            return None
        seen = now_iso()
        with self._lock:
            self._con.execute("UPDATE users SET seen_at = ? WHERE name = ?", (seen, row["name"]))
            self._con.commit()
        return User(row["name"], row["created_at"], seen, kdf, salt, unlock, vault_key, row["email"], row["verified_at"])

    def change_password(self, name, old, new) -> User:
        """A new password: a new salt and unlock key, the same vault key wrapped again under it; the
        pairs stay as they are. WrongPassword (a ValueError) when the old one is wrong, ValueError when the
        new one is too short."""
        user = self.verify(name, old)
        if user is None:
            raise WrongPassword("the current password is wrong")
        moved = self._rewrapped(user, new)
        with self._lock:
            self._rewrap(moved)
            self._con.commit()
        return moved

    @staticmethod
    def _rewrapped(user: User, new) -> User:
        """The user under a new password: a new salt and unlock key, the same vault key wrapped again (nothing written)."""
        new = check_password(new)
        salt = crypto.new_salt()
        kdf = dict(crypto.KDF)
        unlock = crypto.derive(new, salt, kdf)
        return User(user.name, user.created_at, user.seen_at, kdf, salt, unlock, user.vault_key, user.email, user.verified_at)

    def _rewrap(self, user: User) -> None:
        """Under the lock, uncommitted: the user's row moved onto `user`'s new password."""
        nonce, wrapped = crypto.seal(user.unlock_key, user.vault_key, user.name.encode("utf-8"))
        self._con.execute("UPDATE users SET salt = ?, kdf = ?, verifier = ?, vault_nonce = ?, vault_wrapped = ? "
                          "WHERE name = ?", (user.salt, json.dumps(user.kdf), crypto.verifier(user.unlock_key), nonce,
                                             wrapped, user.name))

    def rename(self, name, new_name, password) -> User:
        """A new name (the vault key's wrap binds the name, so it is wrapped again)."""
        user = self.verify(name, password)
        if user is None:
            raise ValueError("the password is wrong")
        new_name = clean_name(new_name)
        nonce, wrapped = crypto.seal(user.unlock_key, user.vault_key, new_name.encode("utf-8"))
        with self._lock:
            if new_name.lower() != user.name.lower() and \
                    self._con.execute("SELECT 1 FROM users WHERE name = ?", (new_name,)).fetchone():
                raise ValueError(f"there is a user named {new_name!r} already")
            self._con.execute("UPDATE users SET name = ?, vault_nonce = ?, vault_wrapped = ? WHERE name = ?",
                              (new_name, nonce, wrapped, user.name))
            self._con.commit()
        return User(new_name, user.created_at, user.seen_at, user.kdf, user.salt, user.unlock_key, user.vault_key,
                    user.email, user.verified_at)

    # -- the login's own values (0.14.1; the user: "the user and the password should be values in the database for
    # login"): the secret user's name and password live here, never in the code ---------------------------------------
    def setting(self, key: str) -> str | None:
        with self._lock:
            row = self._con.execute("SELECT value FROM settings WHERE key = ?", (key,)).fetchone()
        return self._unsealed(key, row["value"]) if row else None

    # 0.23.4 (Grok Bot's G2): the passwords kept here are sealed with this account's key (AES-GCM, the setting's key as
    # its associated data, so a value moved to another key does not open), never in the clear --------------------------
    def _sealing_key(self) -> bytes:
        if self._key is None:
            self._key = _seal_key()
        return self._key

    def _sealed(self, key: str, value: str) -> str:
        if not kept_password(key) or str(value).startswith(SEALED):
            return str(value)
        nonce, sealed = crypto.seal(self._sealing_key(), str(value).encode("utf-8"), key.encode("utf-8"))
        return SEALED + base64.urlsafe_b64encode(nonce + sealed).decode("ascii")

    def _unsealed(self, key: str, value):
        """A value as kept, opened when it is a sealed password; None when it cannot be (another account's key, a
        key lost): that user is then one with a password of their own, refused without it."""
        if value is None or not kept_password(key) or not str(value).startswith(SEALED):
            return value
        try:
            raw = base64.urlsafe_b64decode(str(value)[len(SEALED):].encode("ascii"))
            n = crypto.NONCE_BYTES
            return crypto.unseal(self._sealing_key(), raw[:n], raw[n:], key.encode("utf-8")).decode("utf-8")
        except Exception:
            return None

    def _seal_kept(self) -> None:
        """(under the lock, at the start) Every password an older login kept in the clear, sealed in place."""
        rows = self._con.execute("SELECT key, value FROM settings WHERE key = ? OR key LIKE ?",
                                 (SECRET_KEYS[1], PASSWORDLESS + "%")).fetchall()
        clear = [(r["key"], r["value"]) for r in rows if r["value"] and not str(r["value"]).startswith(SEALED)]
        for key, value in clear:
            self._put_setting(key, value)
        if clear:
            self._con.commit()

    def setting_keys(self, prefix: str) -> list[str]:
        """The keys of the login's own values that begin with `prefix` (0.18.0: what its plugins keep), in order."""
        with self._lock:
            rows = self._con.execute("SELECT key FROM settings WHERE substr(key, 1, ?) = ? ORDER BY key",
                                     (len(prefix), prefix)).fetchall()
        return [r["key"] for r in rows]

    def set_setting(self, key: str, value: str) -> None:
        with self._lock:
            self._put_setting(key, value)
            self._con.commit()

    def _put_setting(self, key: str, value: str) -> None:
        """Under the lock, uncommitted: a value of the login's own."""
        self._con.execute("INSERT INTO settings (key, value, updated_at) VALUES (?, ?, ?) "
                          "ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
                          (key, self._sealed(key, value), now_iso()))

    def _made_with(self, writes) -> None:
        """A user made (or moved onto a new password) and its password kept, all in one transaction (the review of
        2026-11-21, item 26): the row was committed first and the password kept after it, so a failure between them
        left a user whose password nobody had, refused at every sign-in without one for good (and, moved off a
        legacy password, its pairs unreadable). `writes` runs under the lock; any failure undoes all of it."""
        with self._lock:
            try:
                writes()
                self._con.commit()
            except BaseException:
                self._con.rollback()
                raise

    def secret_kept(self) -> tuple[str, str] | None:
        """The secret user's name and password as this file keeps them, None before it is made."""
        name, password = (self.setting(k) for k in SECRET_KEYS)
        return (name, password) if name and password else None

    def secret_name(self) -> str:
        """The name that signs the secret user in: the one kept here, else `secret` (the first time)."""
        kept = self.secret_kept()
        return kept[0] if kept else SECRET_NAME

    def make_secret(self, legacy: tuple[str, ...] = ()) -> tuple[str, str]:
        """The secret user made, its name and a random password kept here (0.23.4: sealed with this account's key,
        G2; before, in the clear). A user of that name made with one of the
        `legacy` passwords (0.14.0 wrote one in its code) moves onto the new one, its pairs kept; one with a password of
        their own: ValueError, nothing kept."""
        import secrets as _secrets

        kept = self.secret_kept()
        if kept:
            return kept
        name, password = SECRET_NAME, _secrets.token_urlsafe(24)
        if self.exists(name):
            user = next((u for u in (self.verify(name, p) for p in legacy) if u is not None), None)
            if user is None:
                raise ValueError(f"there is a user named {name!r} with a password of their own")
            moved = self._rewrapped(user, password)

            def row():
                self._rewrap(moved)
        else:
            material = _material(name, check_password(password))

            def row():
                self._refuse_taken(name, None)
                self._insert(name, None, None, material)

        def writes():
            row()
            self._put_setting(SECRET_KEYS[0], name)
            self._put_setting(SECRET_KEYS[1], password)

        self._made_with(writes)
        return name, password

    def passwordless_kept(self) -> dict[str, str]:
        """Every user that comes in without a password, as this file keeps them: {name: the password kept for it}; the
        secret user first (0.17.0)."""
        out: dict[str, str] = {}
        kept = self.secret_kept()
        if kept:
            out[kept[0]] = kept[1]
        with self._lock:  # the name as its user's row has it (the key is lowercased); the key's own when the row is gone
            rows = self._con.execute(
                "SELECT s.key AS key, s.value AS value, u.name AS name FROM settings s "
                "LEFT JOIN users u ON u.name = substr(s.key, ?) WHERE s.key LIKE ? ORDER BY s.key",
                (len(PASSWORDLESS) + 1, PASSWORDLESS + "%")).fetchall()
        taken = {n.lower() for n in out}
        for row in rows:
            name = row["name"] or row["key"][len(PASSWORDLESS):]
            value = self._unsealed(row["key"], row["value"])
            if name and value and name.lower() not in taken:
                out[name] = value
                taken.add(name.lower())
        return out

    def make_passwordless(self, name: str = DEFAULT_NAME) -> tuple[str, str]:
        """A user in without a password, made as the secret user is: `name` created with a random password kept here
        (sealed, like the secret user's, 0.23.4). Made already: what is kept. A user
        of that name with a password of their own: ValueError, nothing kept."""
        import secrets as _secrets

        kept = next(((n, p) for n, p in self.passwordless_kept().items() if n.lower() == name.lower()), None)
        if kept:
            return kept
        if self.exists(name):
            raise ValueError(f"there is a user named {name!r} with a password of their own")
        name, password = clean_name(name), _secrets.token_urlsafe(24)
        material = _material(name, check_password(password))

        def writes():
            self._refuse_taken(name, None)
            self._insert(name, None, None, material)
            self._put_setting(PASSWORDLESS + name.lower(), password)

        self._made_with(writes)
        return name, password

    # -- the sign-ups: an email, its code, then the name and the password --------------------------
    def start_signup(self, email, minutes: float = CODE_MINUTES, sooner_than: float = RESEND_SECONDS) -> str:
        """A sign-up begun with an email: the code to mail (kept as a salted hash alone). An address
        that is a user's already is refused; a sign-up begun again replaces the one under way only as a
        new code would (_refuse_again: not sooner than `sooner_than` seconds after the last, never one
        verified until it expires), else ValueError and nothing is changed or sent."""
        email = clean_email(email)
        code = crypto.new_code()
        code_salt = crypto.new_salt()
        now = now_iso()
        with self._lock:
            self._refuse_taken(None, email)
            r = self._con.execute("SELECT tries, sent_at, expires_at, verified_at FROM signups WHERE email = ?", (email,)).fetchone()
            if r is not None:
                _refuse_again(r, sooner_than)
            self._con.execute("INSERT OR REPLACE INTO signups (email, code_salt, code_hash, tries, sent_at, expires_at, created_at) "
                              "VALUES (?, ?, ?, 0, ?, ?, ?)", (email, code_salt, crypto.code_hash(code, code_salt), now, _at(minutes), now))
            self._con.commit()
        return code

    def forget_signup(self, email) -> bool:
        """The sign-up under way for `email` dropped (its code never went out): nothing waits for it."""
        try:
            email = clean_email(email)
        except ValueError:
            return False
        with self._lock:
            n = self._con.execute("DELETE FROM signups WHERE email = ?", (email,)).rowcount
            self._con.commit()
        return n > 0

    def signup(self, email) -> dict | None:
        """The sign-up under way for `email`: when its code was sent (its tries spent: when the last
        was) and expires, the tries made, whether the code came back right; None when there is none."""
        try:
            email = clean_email(email)
        except ValueError:
            return None
        with self._lock:
            r = self._con.execute("SELECT tries, sent_at, expires_at, verified_at FROM signups WHERE email = ?", (email,)).fetchone()
        return None if r is None else {"email": email, "tries": r["tries"], "sentAt": r["sent_at"], "expiresAt": r["expires_at"],
                                       "verified": r["verified_at"] is not None}

    def resend_signup(self, email, minutes: float = CODE_MINUTES, sooner_than: float = RESEND_SECONDS) -> str:
        """A new code for the sign-up under way (the old one no longer counts); ValueError when none
        is under way, the last went out less than `sooner_than` seconds ago, or it was verified and has
        not expired (_refuse_again)."""
        email = clean_email(email)
        with self._lock:
            r = self._con.execute("SELECT tries, sent_at, expires_at, verified_at FROM signups WHERE email = ?", (email,)).fetchone()
            if r is None:
                raise ValueError("no sign-up is under way for that address: start one first")
            _refuse_again(r, sooner_than)
            code = crypto.new_code()
            code_salt = crypto.new_salt()
            self._con.execute("UPDATE signups SET code_salt = ?, code_hash = ?, tries = 0, sent_at = ?, expires_at = ?, "
                              "verified_at = NULL, token_hash = NULL WHERE email = ?",
                              (code_salt, crypto.code_hash(code, code_salt), now_iso(), _at(minutes), email))
            self._con.commit()
        return code

    def verify_signup(self, email, code) -> str:
        """The code typed: right, the address is verified and the proof for the next step is
        returned; wrong, a try is spent (WrongCode, a ValueError). After CODE_TRIES the code is spent:
        it is no longer compared, and its sign-up is kept, for RESEND_SECONDS from that last try at the
        least, so no new code follows sooner (_refuse_again), never dropped (0.20.0; the last check of
        LOG-C1's fix, 2026-11-25: dropped at the fifth wrong code, a sign-up was begun again at once,
        five more tries with each new code and no minute between them). Past the expiry the sign-up is
        dropped (ValueError says to ask again)."""
        email = clean_email(email)
        with self._lock:
            r = self._con.execute("SELECT * FROM signups WHERE email = ?", (email,)).fetchone()
            if r is None:
                raise ValueError("no sign-up is under way for that address: start one first")
            if datetime.fromisoformat(r["expires_at"]) < datetime.now(timezone.utc):
                self._con.execute("DELETE FROM signups WHERE email = ?", (email,))
                self._con.commit()
                raise ValueError("that code has expired: ask for a new one")
            if r["tries"] >= CODE_TRIES:  # spent: not a guess, whatever was typed
                raise ValueError(f"the tries of that code are spent: a new one can be sent {int(RESEND_SECONDS)} "
                                 "seconds after the last of them")
            if not crypto.same(crypto.code_hash(code, r["code_salt"]), r["code_hash"]):
                tries = r["tries"] + 1
                if tries >= CODE_TRIES:
                    # spent: its minute starts again here (`sent_at`), and the sign-up lives that long at the least
                    # (`expires_at`), so the next code waits RESEND_SECONDS from this try however late it came
                    self._con.execute("UPDATE signups SET tries = ?, sent_at = ?, expires_at = MAX(expires_at, ?) "
                                      "WHERE email = ?", (tries, now_iso(), _at(RESEND_SECONDS / 60), email))
                    self._con.commit()
                    raise WrongCode(f"that was the last try for that code: {NEW_CODE}")
                self._con.execute("UPDATE signups SET tries = ? WHERE email = ?", (tries, email))
                self._con.commit()
                raise WrongCode(f"wrong code ({CODE_TRIES - tries} tries left)")
            token = crypto.new_token()
            self._con.execute("UPDATE signups SET verified_at = ?, token_hash = ?, expires_at = ? WHERE email = ?",
                              (now_iso(), crypto.token_hash(token), _at(COMPLETE_MINUTES), email))
            self._con.commit()
        return token

    def complete_signup(self, email, token, name, password) -> User:
        """The name and the password chosen once the code came back right (`token` proves it): the
        user is made, their email verified, and returned with their keys (signed in at once)."""
        email = clean_email(email)
        with self._lock:
            r = self._con.execute("SELECT * FROM signups WHERE email = ?", (email,)).fetchone()
            if r is None or r["verified_at"] is None or r["token_hash"] is None \
                    or not crypto.same(crypto.token_hash(token), r["token_hash"]):
                raise ValueError("that address has not been verified: start the sign-up again")
            if datetime.fromisoformat(r["expires_at"]) < datetime.now(timezone.utc):
                self._con.execute("DELETE FROM signups WHERE email = ?", (email,))
                self._con.commit()
                raise ValueError("the sign-up took too long: start it again")
        name, password = clean_name(name), check_password(password)
        material = _material(name, password)
        now = now_iso()
        with self._lock:
            self._refuse_taken(name, email)
            created = self._insert(name, email, now, material, seen=now)
            self._con.execute("DELETE FROM signups WHERE email = ?", (email,))
            self._con.commit()
        return User(name, created, now, material[1], material[0], material[5], material[6], email, now)
