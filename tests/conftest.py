"""The login app's tests: every store in a folder of the test's own (never store/data), the app on a
free port in a thread, no delay after a failed sign-in, no process started, nothing opened in a
browser, no message sent anywhere (a stand-in mailer keeps what it would have sent)."""
from __future__ import annotations

import os

import pytest

from liminal_libs import secrets as _secrets
from liminal_libs.apps import Scope
from liminal_libs.mail import Mailer, MailSettings

from liminal_login.app import LoginApp


class FakeMailer(Mailer):
    """The mailer as a test sees it: configured or not, every message kept, never sent."""

    def __init__(self, configured: bool = True):
        settings = MailSettings(host="smtp.example.test", user="liminal@example.test", password="x", sender="liminal@example.test") \
            if configured else MailSettings()
        super().__init__(settings, log=lambda m: None)
        self.sent: list[tuple[str, str, str]] = []
        self.refuse: str | None = None  # a MailError's reason, when the server should refuse

    def send(self, to: str, subject: str, text: str):
        from liminal_libs.mail import MailError, Sent

        if not self.configured:
            raise MailError("email sending is not set up: " + "; ".join(self.settings.problems()))
        if self.refuse:
            raise MailError(self.refuse)
        self.sent.append((to, subject, text))
        return Sent(to, self.settings.host, self.settings.port, 250, "2.0.0 OK queued as fake-1", "2026-11-06T21:00:00+00:00",
                    "<fake-1@example.test>")

    def last_code(self) -> str:
        """The six-digit code in the last message (the line of its own)."""
        text = self.sent[-1][2]
        return next(line.strip() for line in text.splitlines() if line.strip().isdigit() and len(line.strip()) == 6)


def _port(url: str) -> int:
    return int(url.split("127.0.0.1:", 1)[1].split("/", 1)[0])


@pytest.fixture
def folder(tmp_path, monkeypatch):
    monkeypatch.setenv("LIMINAL_LOGIN_DIR", str(tmp_path / "login"))
    for name in ("LIMINAL_LOGIN_PORT", "LIMINAL_LOGIN_SESSION_MINUTES", "LIMINAL_LOGIN_FOR", "LIMINAL_LOGIN_FOR_TITLE",
                 "LIMINAL_LOGIN_FOR_URL", "LIMINAL_SMTP_HOST", "LIMINAL_SMTP_USER", "LIMINAL_SMTP_PASSWORD", "LIMINAL_SMTP_FROM"):
        monkeypatch.delenv(name, raising=False)
    return tmp_path / "login"


@pytest.fixture
def served(folder):
    """The login on its own (no app inherits it), without a mail account (the first user made on the page)."""
    lines: list[str] = []
    app = LoginApp(folder, log=lines.append, failure_delay=0, mailer=FakeMailer(configured=False))
    url = app.start(0)
    yield app, _port(url), lines
    app.close()


@pytest.fixture
def served_mail(folder):
    """The login on its own for a domain, with a mail account: accounts are made with a code."""
    lines: list[str] = []
    mailer = FakeMailer(configured=True)
    app = LoginApp(folder, log=lines.append, failure_delay=0, mailer=mailer, scope=Scope.for_domain("example.test"))
    url = app.start(0)
    yield app, _port(url), lines, mailer
    app.close()


@pytest.fixture(autouse=True)
def _a_sealing_key_of_the_tests_own(tmp_path, monkeypatch):
    """0.23.4 (G2): the kept passwords are sealed with a key in the test's own folder, never this account's."""
    monkeypatch.setenv("LIMINAL_SEAL_DIR", str(tmp_path / "seal"))


@pytest.fixture(autouse=True)
def _not_this_machines_mail_account(monkeypatch):
    """The tests never read this machine's mail account: no saved user variables, no secret store, no SMTP
    variables in the environment (the stand-in mailers say what they are)."""
    from liminal_libs import mail

    monkeypatch.setattr(mail, "_saved", lambda: {})
    monkeypatch.setattr(mail, "_secret", lambda name: None)
    monkeypatch.setenv("LIMINAL_LOGIN_CFG", "")  # nor this machine's login file: a test's login is local to its folder
    monkeypatch.delenv("LIMINAL_LOGIN_SCOPE", raising=False)  # nor a scope said over it (docker/compose.yaml's)
    monkeypatch.delenv("LIMINAL_LOGIN_SIGNUP", raising=False)  # nor its word on sign-up by email
    monkeypatch.setattr(Scope, "find", classmethod(lambda cls, start=None, env=None: None))
    for v in mail.ALL_VARS:
        monkeypatch.delenv(v, raising=False)


APP_PORTS = frozenset({8765, 8775, 8785, 8795, *range(9765, 9796)})  # the apps on this PC, and in its WSL suite


@pytest.fixture(autouse=True)
def _not_this_machines_apps(monkeypatch):
    """Every test (0.20.5, Monday list item 12): the apps running on this PC are never asked anything. `status` with
    no --port asks whether something answers at the login's own port (cli.cmd_status: liminal_libs.web.listening, a
    connection to 127.0.0.1:8795), which is the user's running login: two tests asked it so, and what they saw hung
    on whether it ran. In a test nothing answers at the apps' ports (APP_PORTS), said without asking; any other port
    is asked as before (a test's own server on a free one)."""
    from liminal_libs import web

    asked = web.listening
    monkeypatch.setattr(web, "listening", lambda port: False if int(port) in APP_PORTS else asked(port))


# Windows' Credential Manager as the library reaches it (liminal_libs.secrets), kept before any test stands in for it:
# the guard's own test refuses its every use
REAL_CREDENTIAL_MANAGER = _secrets._CredentialManager


class KeptHere:
    """Windows' Credential Manager as a test has it (`_nothing_kept_in_this_users_credentials`): what a test puts is
    kept in this process alone, in a stand-in of the test's own, gone when the test ends."""

    def __init__(self):
        self.rows: dict = {}

    def write(self, target, user, blob):
        self.rows[target] = (user, bytes(blob))

    def read(self, target):
        return self.rows[target][1] if target in self.rows else None

    def delete(self, target):
        return self.rows.pop(target, None) is not None


@pytest.fixture(autouse=True)
def _nothing_kept_in_this_users_environment(monkeypatch):
    """Every test (0.20.5, Monday list item 12; the platform's suite has had its own since 2026-11-26, when two
    stand-in plugins' grants were found in the user's real environment): `mail setup` and `mail dkim init` keep the
    mail account's settings as the user's environment variables (cli.save_user_variable: on Windows this user's
    Environment key in the registry, liminal_libs.config.UserEnvironment.save), and the tests of them stand in for it,
    each its own. In any test such a save is kept in this process's environment alone, and that is undone when the
    test ends. A stand-in registry a test hands the code is written as before, and off Windows nothing changes."""
    if os.name != "nt":
        return
    from liminal_libs import config

    save = config.UserEnvironment.save

    def kept_here(self, name, value):
        if not self.real:
            return save(self, name, value)  # a test's stand-in registry
        if value is None:
            monkeypatch.delenv(name, raising=False)
        else:
            monkeypatch.setenv(name, value)

    monkeypatch.setattr(config.UserEnvironment, "save", kept_here)


@pytest.fixture(autouse=True)
def _nothing_kept_in_this_users_credentials(monkeypatch):
    """Every test (0.20.5, Monday list item 12): `mail setup` keeps the mail account's password in this user's
    Credential Manager on Windows (cli.secrets.put, liminal_libs.secrets), and the tests of it stand in for it, each
    its own. In any test the Credential Manager is a stand-in in this process (KeptHere), one for each test: a
    password put is kept nowhere else, and none of this user's is read. Off Windows there is no store, as before."""
    if os.name != "nt":
        return
    kept = KeptHere()
    monkeypatch.setattr(_secrets, "_CredentialManager", lambda: kept)
    monkeypatch.setattr(_secrets, "_STORE", None)  # made again, on the stand-in, when first asked


@pytest.fixture(autouse=True)
def installed_logs(monkeypatch):
    """serve installs no logging handler or excepthook in the test process (liminal-libs 1.115.0's logs.install):
    each call is recorded instead, as (source, log), for a test to see that serve asked for it."""
    from liminal_login import cli

    said = []
    monkeypatch.setattr(cli, "install_logs", lambda source, log=None: said.append((source, log)))
    return said
