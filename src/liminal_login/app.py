"""The login app's page and API (the user, 2026-11-04: "the simpler ones like the login app, and just
have a port for that so that I can see just that one icon, that basically lets me log in, lets me
log out, gives me basic user information. When I click on the icon, when I'm logged in, gives me an
idea about the key value, database that's associated with my user, and the encrypted hash that is
used to mask the values"; 2026-11-06: "sign up lets you put in an email and sends an email to an
email account, which you then enter the 4-6 digit code back in to the signup prompt to generate a
new user, password, etcc"; 2026-11-10: "the log-in app should not point to platform, integrator or
charts, it should be standalone"; "when its inherited it can point to it's superclass, charts, platform,
or integrator"): an App of the library's frame (liminal_libs.apps) with the one master icon, the user.
On its own it knows no other app: its users live in its own folder, under its own cookie, and the page
names it by its scope's title. An app that inherits it (its superclass: charts, platform, integrator) holds it
as an object of its own, in its own process and at its own port (0.16.0; the user, 2026-11-14: "the platform and
integrator inherit the login function, they are separate login instances, class vs object"; "login doesn't point to
anything except the app that inherited it"; liminal_libs.apps.App.login_object): that superclass's users then live
in a folder of its own here, with its own cookie, the page names it, and the pairs its plugins ask for are asked of
that app itself, never read from a plugin here. A login run on its own for a superclass (LIMINAL_LOGIN_FOR and its
title and address, liminal_libs.apps.inherited_by) asks it at its address (GET /api/login/pairs) as before. A sign-up begins with an
email; a six-digit code goes to it through the user's own mail account (liminal_libs.mail); typed
back, the name and the password are chosen and the account is made and signed in. A domain's login
takes sign-ups unless its switch closes them (0.20.0: its file's `signup` line, or what its command line
was told), and a wrong code is counted as a wrong password is (throttle.py). Sessions live in
memory: a token in the page's cookie and in a client's X-Liminal-Session header, the user's vault
open for the session's life and closed at sign-out or once idle too long. The routes are the page's
and the library's LoginClient's, each a row of routes.py. Its own External API (apis.py) and Internal API
(GET /api/app/apis, the frame's, 0.20.1) are shown to one of its own users signed in to a local login, as its
code base is."""
from __future__ import annotations

import configparser
import json
import math
import os
import re
import secrets
import ssl
import threading
import time
import urllib.error
import urllib.request
from dataclasses import dataclass, field, replace
from http import HTTPStatus
from pathlib import Path
from urllib.parse import unquote, urlencode

from liminal_libs import __version__ as LIBS_VERSION
from liminal_libs import layout, web
from liminal_libs.apps import (PAIRS_PATH, REMOTES_VAR, SESSION_HEADER, SUPER_TITLE_VAR, SUPER_URL_VAR, SUPER_VAR, App,
                               Refused, Scope, remotes_from)
from liminal_libs.apps import remote_url as remote_address
from liminal_libs.apps.app import APIS_PATH, CODEBASE_PATH as CODEBASE, make_handler
from liminal_libs.layout import data_dir
from liminal_libs.mail import MailError, Mailer, mask, mx_records
from liminal_libs.web import WRITE_HEADER
from liminal_libs.apps import asking
from liminal_libs.sources.plugin import Keystore, LoginPlugin, LoginRefusal, UsersPlace, Viewer
from . import __version__
from .routes import ROUTES
from .xiu import with_xiu
from .throttle import Throttle
from .users import CODE_MINUTES, DEFAULT_NAME, User, UserStore, WrongCode, WrongPassword
from .vault import PAIR_NAME, KeyPairStore, VaultClosed, store_file

DIR_VAR = "LIMINAL_LOGIN_DIR"  # the login's folder (store/data/login by default): its own users, a superclass's folder each
FOR_VAR = SUPER_VAR  # LIMINAL_LOGIN_FOR: the app that inherits this login, when one does (its superclass)
NAMESPACE = re.compile(r"^[a-z][a-z0-9-]{1,23}$")  # a superclass's short name
RESERVED = frozenset({"users", "logs", "dkim"})  # the login's own folders: never a superclass's
PAIRS_SECONDS = 60.0  # the pairs a superclass's plugins ask for, asked of it again after this long
REMOTE_SECONDS = 15.0  # how long a remote login has to answer
SIGN_OUT_WAIT_SECONDS = 2.0  # at a stop: how long the sign-outs of remote users' sessions at their own logins are waited for
CA_VAR = "LIMINAL_LOGIN_CA"  # a certificate authority (PEM) trusted for remote logins besides the system's: a test front's own
REMOTE_MAX = 1_000_000  # the most of an answer read from it
# what a remote user's session asks of their own login (0.15.0): who they are, their password, their pairs; the rest
# (the status, signing in and out, signing up, the pairs a plugin here asks for) is this login's
REMOTE_ROUTES = ("/api/me", "/api/me/password", "/api/pairs")
SESSION_MINUTES_VAR = "LIMINAL_LOGIN_SESSION_MINUTES"
SESSION_MINUTES = 480.0  # a session ends after this long without a request
FAILURE_DELAY_S = 0.5  # after a wrong name or password: no guessing at speed
# The secret user (0.14.0; the user, 2026-11-10: "for now lets have a secret user, name - secret, no password entry, you
# type secret in to user and click on icon"; "that will be the default"): a local login's way in without a password,
# made the first time it is asked for. Its name and password are values in the login's database (0.14.1, the user: "the
# user and the password should be values in the database for login"; users.py, `settings`), its password random, never
# in the code; a user of that name who has a password of their own is never let in this way, nor is anyone on a
# domain's login. 0.14.0 wrote one password here: a secret user made with it moves onto a random one in the database.
LEGACY_SECRET_PASSWORDS = ("liminal-secret-user",)
# The secret user's password is never changed (0.16.1; the user, 2026-11-15: "secret should not be able to change it's own
# password under login"; 2026-11-10: it "exists but cannot be modified"): what a change is answered with
SECRET_PASSWORD_KEPT = "this user's password is a key the login keeps: it is never typed and cannot be changed"
# A second user in without a password, `default` (0.17.0; the user, 2026-11-15: "create a second 'default' user with no
# login, to test multiple logins and see if the code holds"): made the first time its name is typed, as the secret user
# is, and in the same way in (the name, then the icon). It is an ordinary user. The secret user is the login's admin
# (the same day: "let the secret user be the admin"): `admin` in /api/me, for what only the admin may change.
NOT_PASSWORDLESS = "only the secret and the default users come in without a password: sign in with yours"
# The login's plugins (0.18.0; Monday list item 12, item 30 step 8; liminal-libs 1.92.0's LoginPlugin): what each keeps
# through the login is kept in its own folder's users file, `settings`, under this prefix and the plugin's name (never a
# file of the plugin's); its pages and changes at these routes
PLUGIN_KEPT = "plugin:"
PLUGINS_PATH = "/api/login-plugins"  # GET: the login's plugins; /<name>/<tab>: GET its page, POST a change on it
ADMIN_ONLY = "only this login's admin, its secret user, may change this: anyone signed in sees it"
# its own External and Internal API (0.20.1) on a domain's login: refused, as its code base is
NO_OWN_APIS = "a domain's login shows no API views of its own: its users are anyone who signs up"
# Only at the login's own machine (LOG-C1, 2026-11-23; the user: "The two high ones"): a sign-in without a password and
# an account made without a session are a program's here, sent from this machine itself and not handed on by a front
# (liminal_libs.web.from_this_machine). docker/'s front, in the login's own network, connects from 127.0.0.1 as a page
# here does; it marks what it hands on (X-Liminal-Front), and everyone who reached it signs in with a password.
NOT_HERE = "nobody comes in without a password but at this login's own machine: sign in with your password"
NO_SESSION_HERE = "an account is made without a session only at this login's own machine: sign in to add a user"
FIRST_AT_THE_MACHINE = ("a domain's login makes its first user at its own machine: `liminal-login user add NAME` there "
                        "(in Docker: `docker compose exec login liminal-login user add NAME`)")
# The library this login needs, as pyproject.toml says it (a test holds the two together). Only pip checks that floor,
# and an install made without its dependencies (an editable one of two checkouts) runs whatever they hold: on an older
# library web has no from_this_machine, and every sign-in answered 500 with the reason in the log alone (the review of
# LOG-C1's fix, 2026-11-25). Said in words to whoever asks, until the library is the one it needs
LIBS_FLOOR = "1.119.0"  # 0.23.4: web.this_account (G1), host.owner_key (G2)
LIBS_TOO_OLD = (f"liminal-login {__version__} needs liminal-libs {LIBS_FLOOR} or newer, and this one is {LIBS_VERSION}: "
                "update the library, then start this app again")
# Sign-up by email, closed unless turned on (0.20.0; the last check of LOG-C1's fix, 2026-11-25; the user: "Closed
# unless turned on"). Made a domain's so that it has no user without a password, the Docker login took sign-ups by a
# mailed code as soon as its host had a mail record, with nothing else set. A domain's login now reads a switch, the
# `signup` line under its file's [login]: `open`, a code mailed to an address makes an account once the domain has an
# email server; `closed`, or any other word, none does. A file with no such line leaves it to whoever made the login:
# the command line hands on LIMINAL_LOGIN_SIGNUP (cli.py; docker/compose.yaml says `closed`), which closes it and
# never opens it. With neither, a domain's login takes sign-ups when it has an email server, as it always did (the
# user, 2026-11-06). So only the file's own `signup = open` opens what was closed; and a local login, which has no
# sign-up by email, reads neither.
SIGNUP_KEY = "signup"
SIGNUP_OPEN, SIGNUP_CLOSED = "open", "closed"
SIGNUP_HOW = ("`signup = open` under [login] in its liminal-login.cfg opens it (read when the login starts); until then "
              "accounts are made at its machine with `liminal-login user add NAME`")
SIGNUP_CLOSED_WHY = f"sign-up by email is closed on this login: {SIGNUP_HOW}"
SIGNUP_NO_WORD_WHY = ("sign-up by email is closed on this login: the `signup` line of its liminal-login.cfg says neither "
                      f"open nor closed; {SIGNUP_HOW}")
SIGNUP_UNREAD_WHY = ("sign-up by email is closed on this login: its liminal-login.cfg could not be read again for its "
                     f"`signup` line; {SIGNUP_HOW}")
# What a sign-up's code is held back for (0.20.0): a wrong code is counted where a wrong password is (throttle.py), by
# where it came from and by the address it was mailed to, so the two are said together
WRONG_CODES = "wrong codes or failed sign-ins"
# What a password change is held back for (item 14's review, A6): its current password, when wrong, is counted as a
# failed sign-in is, for the user's name and from where it came, so the two are said together
WRONG_PASSWORDS = "wrong passwords or failed sign-ins"
CODE_SUBJECT = "Your {title} code"
CODE_TEXT = ("Your code to create a {title} account is\n\n    {code}\n\n"
             "Type it on the page that asked for it within {minutes:g} minutes. If you did not ask for an "
             "account, nothing happens: ignore this message.\n")


def _pointer_words(pointer) -> str:
    """A pointer in words: a preferred location's kind and URL (0.19.0), engine:instance (0.18.0's), or "its own
    folder"; its fallback folder when the pointer says the preferred one could not be used."""
    if not isinstance(pointer, dict):
        return "its own folder"
    if pointer.get("fallback"):
        return "its fallback folder"
    instance = f"{pointer['engine']}:{pointer['instance']}" if pointer.get("engine") and pointer.get("instance") else ""
    if pointer.get("url"):
        return f"{pointer.get('kind') or 'a database'} at {pointer['url']}" + (f" ({instance})" if instance else "")
    return instance or "its own folder"


def _kept_words(kept) -> str:
    """What a plugin keeps of where the users are, in words with no location: 0.18.0's pointer (engine:instance), or
    0.19.0's preferred location by its kind alone ("a preferred postgres location")."""
    if isinstance(kept.get("pointer"), dict):
        return _pointer_words(kept["pointer"])
    store = kept.get("store")
    if isinstance(store, dict) and store.get("kind"):
        return f"a preferred {store['kind']} location"
    return "its own folder"


POINTER_SAID = ("kind", "engine", "instance", "fallback", "at", "by")  # a pointer's parts the status says (no location)


def login_dir() -> Path:
    """The login's folder: LIMINAL_LOGIN_DIR, else `login/` in the data folder (store/data), never
    in a repository; the login's own users in it, and a folder in it for each app that inherits it."""
    raw = (os.environ.get(DIR_VAR) or "").strip()
    return Path(raw) if raw else data_dir() / "login"


def signup_line(path) -> str | None:
    """What a login's file says of sign-up by email: the word of `signup` under its [login], trimmed and in lower case
    (`open`, `closed`, or whatever else is written there); None when it has no such line, or there is no file (`path`
    None: a scope made in code). The library's Scope keeps no such line (liminal-libs 1.98.0), so the file is read
    here, as the library reads it. OSError, or configparser's error, when it cannot be read."""
    if path is None:
        return None
    cfg = configparser.ConfigParser(interpolation=None, inline_comment_prefixes=(";", "#"))
    cfg.optionxform = str  # as liminal_libs.apps.Scope.parse reads the same file
    cfg.read_string(Path(path).read_text(encoding="utf-8"))
    login = {k.strip().lower(): v for k, v in cfg["login"].items()} if "login" in cfg else {}
    return login[SIGNUP_KEY].strip().lower() if SIGNUP_KEY in login else None


def keep_signup_line(path, said: str) -> None:
    """`signup = <said>` put back as the last line of the [login] section of a file the library's Scope has just
    written (`mail setup`): Scope.text writes no such line, so the file's own word on sign-up went with every write, a
    `closed` its owner wrote among them."""
    path = Path(path)
    lines = path.read_text(encoding="utf-8").split("\n")
    start = next((i for i, line in enumerate(lines) if line.strip().lower() == "[login]"), None)
    if start is None:
        return
    end = next((i for i in range(start + 1, len(lines)) if lines[i].strip().startswith("[")), len(lines))
    while end > start + 1 and not lines[end - 1].strip():
        end -= 1  # before the empty line that ends the section
    lines[end:end] = ["; sign-up by email on a domain's login: open (a code mailed to an address makes an account) or closed",
                      f"{SIGNUP_KEY} = {' '.join(str(said).split())}"]  # on one line, whatever was written
    path.write_text("\n".join(lines), encoding="utf-8")


MX_SECONDS = 600.0  # a domain's mail record is looked up again after this long


@dataclass(frozen=True)
class Superclass:
    """The app that inherits this login, its superclass (charts, platform, integrator, or an app to come): its short name
    (its users' folder and cookie here), how the page names it, and either the app itself (`app`, 0.16.0: the login an
    object in it, asked directly) or where it answers the pairs its plugins ask for (`url`, PAIRS_PATH: a login run on
    its own for it). The login knows nothing else of it, and points to nothing else."""

    name: str
    title: str = ""
    url: str = ""
    app: object = field(default=None, compare=False, repr=False)

    def describe(self) -> dict:
        return {"name": self.name, "title": self.title, "url": self.url}


def superclass_of(name=None, title=None, url=None, env=None) -> Superclass | None:
    """The app this login is inherited by: `name` (else LIMINAL_LOGIN_FOR), its title (else LIMINAL_LOGIN_FOR_TITLE, else
    "Liminal <Name>") and its address (else LIMINAL_LOGIN_FOR_URL). None: no app inherits it, the login on its own."""
    env = os.environ if env is None else env
    raw = str(name or env.get(SUPER_VAR) or "").strip().lower()
    if not raw:
        return None
    if not NAMESPACE.match(raw) or raw in RESERVED:
        raise ValueError(f"the app that inherits a login is named by a short name like charts, platform or integrator, not {raw!r}")
    shown = str(title or env.get(SUPER_TITLE_VAR) or "").strip() or f"Liminal {raw.replace('-', ' ').title()}"
    where = str(url or env.get(SUPER_URL_VAR) or "").strip().rstrip("/")
    if where and not where.lower().startswith(("http://", "https://")):
        raise ValueError(f"the address of the app that inherits a login is an http(s) URL, not {where!r}")
    return Superclass(raw, shown, where)


def superclass_from(given) -> Superclass | None:
    """The superclass a login is made with: a Superclass as given; the app object that inherits it (0.16.0: anything with
    a NAME, its TITLE how the page names it; the pairs asked of it directly, no address); else a short name, or the
    environment's (superclass_of)."""
    if isinstance(given, Superclass):
        return given
    if given is not None and not isinstance(given, str) and getattr(given, "NAME", ""):
        named = superclass_of(str(given.NAME), str(getattr(given, "TITLE", "") or "") or None, env={})
        return Superclass(named.name, named.title, "", given)
    return superclass_of(given)


def remote_tls() -> ssl.SSLContext:
    """How a remote login's certificate is checked: against the system's authorities and, when LIMINAL_LOGIN_CA names one,
    that authority too (0.15.2: a remote login in Docker behind Caddy's own authority, docker/; its root certificate
    copied out of the front once). ValueError when the file named cannot be read as one."""
    context = ssl.create_default_context()
    ca = (os.environ.get(CA_VAR) or "").strip()
    if ca:
        try:
            context.load_verify_locations(cafile=ca)
        except (OSError, ssl.SSLError) as e:
            raise ValueError(f"{CA_VAR} names no certificate authority that can be read ({ca}): {e}") from None
    return context


def folder_for(root: Path, scope: Scope, superclass: Superclass | None = None) -> Path:
    """Where the users live under `root`: the login's own folder on its own, the superclass's folder in it when one
    inherits it; a domain's login keeps a folder per domain first."""
    base = root / scope.domain if scope.kind == "domain" else root
    return base / superclass.name if superclass is not None else base


def _masked(token: str) -> str:
    """A session token this login makes or is given, masked in every record of the process (D23 §3.9: "the session
    tokens a login makes"; the T37 review's security M1; liminal-libs 1.116.1). Returned as it is."""
    try:
        from liminal_libs.logbook import redact

        redact.register(token)
    except Exception:  # noqa: BLE001 - an older library: no records to mask
        pass
    return token


@dataclass
class Session:
    """A signed-in user's session: its token, the user (with the keys that open their store), their
    store open, and when it was last used."""

    token: str
    user: User
    vault: KeyPairStore
    last: float
    passwordless: bool = False  # the secret user's: in without a password (its keys unprotected by one)

    def close(self) -> None:
        self.vault.close()


@dataclass
class RemoteUser:
    name: str  # as they signed in here: name@their.domain


@dataclass
class RemoteSession:
    """A session of a user of another login (0.15.0; the user, 2026-11-10: "login apps can connect to remote login apps";
    "and shift context to the remote execution"; "remote users are like email format user@remote.domain.tld"; "IPC turns
    in to encrypted internet comms"): their own login did the sign-in, over https, and does everything they ask after
    (who they are, their pairs) with the session it gave; nothing of theirs is kept here but that session's token."""

    token: str
    user: RemoteUser
    remote: str  # their login's address
    remote_token: str  # the session it gave
    last: float
    passwordless: bool = False
    vault = None  # their pairs are theirs, at their login

    def close(self) -> None:
        pass  # nothing of theirs is open here; the login signs them out at their own (LoginApp._sign_out_there)


class LoginApp(App):
    NAME, ICON = "login", "lambda"  # Liminal's sign (the user, 2026-11-10: "replace all user icons (login app) with the lambda sign")
    PORT = 8795
    PORT_VAR = "LIMINAL_LOGIN_PORT"
    STATIC = Path(__file__).parent / "static"
    API = "1.3"  # 1.3 (0.13.0): on its own unless inherited; `for` null on its own, `superclass` in the status
    READ_HOOKS = ("page", "place")  # its plugins' hooks that only read (0.18.0): noted as reads in who talks to whom
    # its own two views (0.20.1, Monday list item 17; liminal-libs 1.63.0's App): its routes (routes.py), the apps it
    # reaches, what its code calls and reads on its plugins (held to this file by tests/test_api_views.py) and a few
    # words; its External API is `apis` (apis.py). Shown to one of its own users signed in to a local login (_api)
    ROUTES = ROUTES
    LINKED = (
        ("its superclass", "the app it is run for on its own (LIMINAL_LOGIN_FOR, with its title and address): asked "
                           "at that address for the pairs its plugins ask for (GET /api/login/pairs), a minute apart "
                           "at the most. Held by that app as an object, it asks the app itself, in its process",
         SUPER_URL_VAR),
        ("other logins", "a user of another domain's login (name@their.domain) is signed in there and asked there over "
                         "https, its certificate checked: who they are, their password, their pairs; a domain not named "
                         "under [remotes] answers at https://its.domain", REMOTES_VAR),
    )
    CALLS = {
        "login": {
            "page": "a tab drawn for the one signed in (GET /api/login-plugins/{name}/{tab}), asked by name with who "
                    "they are and what the plugin keeps here: never a value of their pairs",
            "change": "a change asked on a tab (POST /api/login-plugins/{name}/{tab}), after the admin's check on a tab "
                      "only the admin may change; what it says to keep is kept in the login's own settings",
            "place": "where the login's users are, from what the plugin keeps here: read once as the login starts",
            "gives": "whether it answers place, before place is asked",
            "tab": "one of its tabs by its id, for the route that names it",
        },
    }
    ATTRIBUTES = {  # read, never called
        "login": ("app", "name", "title", "about", "version", "ICON", "TABS"),
    }
    INTERNAL_NOTES = (
        "On its own it answers at its own port (8795). Held by an app (the platform, the charts, the integrator) it is an "
        "object of this class made in that app's process: its page and its API under /login/ at that app's port, no "
        "port of its own, its users that app's own folder here, the pairs its plugins ask for asked of that app itself.",
        "Its users and their vaults are in its own folder (users.db, users/), unless one of its plugins points it at "
        "another place as it starts (place). A session is a token in the page's cookie or in a client's "
        "X-Liminal-Session header (the library's LoginClient); the user's vault stays open for the session's life.",
        "Its own two views and its code base are shown to one of its own users signed in to a local login: a domain's "
        "login shows neither (its users are anyone who signs up), and a user of another login is sent to their own. "
        "Its plugins' two views are the frame's, as every app answers them.",
    )

    def __init__(self, directory: Path | None = None, log=print, failure_delay: float = FAILURE_DELAY_S, mailer=None,
                 superclass: Superclass | str | None = None, scope: Scope | None = None, remotes: dict | None = None,
                 port: int | None = None, login_plugins=None, throttle: Throttle | None = None,
                 signup: str | None = None):
        super().__init__(log)
        # its plugins (0.18.0): those given (a test's), else the registry's login plugins, attached when first asked for
        self._given_plugins = list(login_plugins) if login_plugins is not None else None
        self._plugins_lock = threading.Lock()
        self._plugins_attached = False
        self._port_told = port  # the port it was told to answer at (`serve --port`): before its variable and its file
        # the app that inherits this login, as it said (a Superclass, or its short name), else LIMINAL_LOGIN_FOR; none:
        # the login on its own
        self.superclass = superclass_from(superclass)
        # What this login is tied to (liminal_libs.apps.scope; the user, 2026-11-06: "login apps tied to domains
        # (with email server) or local (file://project/folder)"): the scope given, else the file found (not
        # when the users' folder is given outright: a test's), else local to the folder, else to the workspace. No
        # variable says the scope over these: LIMINAL_LOGIN_SCOPE is the command line's alone (cli.scoped; the user,
        # 2026-11-24), so the login an app holds is never made another's by one left set on its machine
        self.scope = scope or (Scope.find() if directory is None else None) \
            or Scope.local(Path(directory) if directory else (layout.home() or login_dir()))
        # the failed sign-ins, counted (throttle.py); one given is kept though it has counted none yet (it has a length)
        self.throttle = throttle if throttle is not None else Throttle()
        # sign-up by email, closed unless turned on (0.20.0): the word of its file's `signup` line, else what the one
        # who made it says (`signup`: `closed`, the command line's LIMINAL_LOGIN_SIGNUP), else nothing said, and it is
        # as it always was; with the word, why it is closed
        self.signup, self._signup_closed = self._signup_switch(signup)
        sup = self.superclass
        self.title_for = sup.title if sup is not None else (self.scope.title or "Liminal")  # what the page names
        self.TITLE = f"Login: {sup.title}" if sup is not None else "Login"
        # cookies ignore ports: one a superclass, and the login's own (cookie_name adds the port where it must)
        self._cookie_base = f"liminal_login_{sup.name.replace('-', '_')}" if sup is not None else "liminal_login"
        self.root = Path(directory) if directory else (login_dir() if (os.environ.get(DIR_VAR) or "").strip()
                                                       else self.scope.data_dir(login_dir()))
        self.dir = folder_for(self.root, self.scope, sup)
        self.dir.mkdir(parents=True, exist_ok=True)
        # its own folder's users file: its users, unless a plugin of it points it elsewhere, and always its own settings
        # (the secret user's, and what its plugins keep: where it points among them)
        self.own_users = UserStore(self.dir / "users.db")
        # where its users and their keystores are (0.18.0): its own folder, or the central database a plugin points it
        # to, read once as it starts (a change takes the next start)
        self.place = self._users_place()
        self.users = self.own_users if self.place.own else self._open_place()
        self.stores_dir = Path(self.place.stores) if not self.place.own and self.place.stores else self.dir / "users"
        self.mailer = mailer or Mailer(log=self.log, cfg=self.scope.mail_variables())
        self._exchangers: tuple[float, list[str]] | None = None  # the domain's mail record, looked up now and then
        self.last_sent: dict | None = None  # the mail server's word on the last code sent (the status, the page)
        self.failure_delay = failure_delay
        self._sessions: dict[str, Session] = {}
        self._lock = threading.Lock()
        self._secret_lock = threading.Lock()  # the secret user made once, however many ask at the same time
        self._pairs_asked: tuple[float, list[dict]] | None = None  # the superclass's word on its plugins' pairs, and when
        # where the logins of other domains answer (0.15.0): the file's [remotes], LIMINAL_LOGIN_REMOTES, then those given;
        # a domain not named answers at https://its.domain
        self.remotes = {**self.scope.remotes, **remotes_from(os.environ.get(REMOTES_VAR)),
                        **{k.lower().strip("."): remote_address(v) for k, v in (remotes or {}).items()}}
        self._remote_opener = urllib.request.build_opener(urllib.request.ProxyHandler({}),  # https, its certificate checked
                                                          urllib.request.HTTPSHandler(context=remote_tls()))
        self._signing_out: list[threading.Thread] = []  # remote users' sessions being signed out at their own logins
        # Xiu in a browser at /xiu/ (0.22.0, xiu.py), also where an app holds this login as an object: the handler the
        # frame's serve_object makes for it the first time, made now with Xiu's paths
        self.__dict__["_inner_handler"] = with_xiu(make_handler(self), self)

    @property
    def namespace(self) -> str | None:
        """The superclass's short name (its users' folder here), None on its own."""
        return self.superclass.name if self.superclass is not None else None

    def describe(self) -> dict:
        return {**super().describe(), "for": self.namespace, "forTitle": self.title_for,
                "superclass": self.superclass.describe() if self.superclass is not None else None, "scope": self.scope.describe()}

    @property
    def apis(self) -> tuple:
        """What the login's own code associates with, for its own External API (apis.py, 0.20.1): imported when first
        asked, so a login made in another app's process loads nothing more for it."""
        from .apis import APIS

        return APIS

    @property
    def holder(self):
        """The app that holds this login as an object of its own (its superclass, 0.16.0); None for a login on its own."""
        return self.superclass.app if self.superclass is not None else None

    @property
    def cookie_name(self) -> str:
        """Its session cookie's name: `liminal_login` on its own, `liminal_login_<app>` held by an app; and, set to
        answer anywhere but at its usual port, with that port (`liminal_login_9795`, `liminal_login_platform_9775`;
        0.17.1). Cookies ignore ports: a second suite on the same machine (the one inside WSL beside Windows', both
        at 127.0.0.1; the user, 2026-11-15: "i need to run the same suite in a WSL container") took the first one's
        session with every sign-in, each signing the browser out of the other. The port is the one it is set to
        (`serve --port`, its variable, its scope's file; the holder's variable), not a test's free one."""
        port, usual = self._set_port()
        return self._cookie_base if port is None or port == usual else f"{self._cookie_base}_{port}"

    def _set_port(self) -> tuple[int | None, int | None]:
        """The port this login is set to answer at and its usual one: its own, or the app's that holds it."""
        holder = self.holder
        if holder is not None:
            if callable(getattr(holder, "port", None)) and isinstance(getattr(holder, "PORT", None), int):
                return holder.port(), holder.PORT
            return None, None
        if self._port_told is not None:
            return self._port_told, self.PORT
        raw = (os.environ.get(self.PORT_VAR) or "").strip()
        return (int(raw) if raw.isdecimal() else (self.scope.port or self.PORT)), self.PORT

    def port(self) -> int:
        """LIMINAL_LOGIN_PORT, else the scope's file's port, else 8795; a login held by the app that inherits it has no
        port of its own: that app's (0.16.0)."""
        if self.holder is not None:
            served = str(getattr(self.holder, "served", None) or "").rstrip("/")
            tail = served.rsplit(":", 1)[-1] if served.count(":") >= 2 else ""
            if tail.isdecimal():
                return int(tail)  # where the app is served (its own port, or a test's free one)
            if callable(getattr(self.holder, "port", None)):
                return self.holder.port()
        if self._port_told is not None:
            return self._port_told
        raw = (os.environ.get(self.PORT_VAR) or "").strip()
        return int(raw) if raw.isdecimal() else (self.scope.port or self.PORT)

    def url(self, port: int | None = None) -> str:
        """Where its page is: a login held by the app that inherits it, under that app's /login/ (0.16.0)."""
        if self.holder is not None and port is None:
            served = getattr(self.holder, "served", None) or self.holder.url()
            return served.rstrip("/") + "/login/"
        return super().url(port)

    # -- whether an account can be made with a code (the user, 2026-11-06: "only allow signup if the login app
    # is tied to an smtp server"; "domain w/ email server in mail record (lookup) or specified if none") -----
    def _signup_switch(self, told) -> tuple[str | None, str]:
        """(What is said of sign-up by email on this login, why that closes it or ""): the word of its file's `signup`
        line (signup_line), else `closed` when the one who made it was told anything (`told`: the command line's
        LIMINAL_LOGIN_SIGNUP, which only ever closes), else None: nothing said, and it goes by its email server as it
        always did. Only the file's `open` opens it: any other word there closes it, a file that cannot be read
        again too, and the why says how it is opened. A local login has no sign-up by email and reads neither."""
        if self.scope.kind != "domain":
            return None, ""
        try:
            said = signup_line(self.scope.path)
        except (OSError, configparser.Error):
            return SIGNUP_CLOSED, SIGNUP_UNREAD_WHY
        if said == SIGNUP_OPEN:
            return SIGNUP_OPEN, ""
        if said is not None:
            return SIGNUP_CLOSED, SIGNUP_CLOSED_WHY if said == SIGNUP_CLOSED else SIGNUP_NO_WORD_WHY
        if str(told or "").strip():
            return SIGNUP_CLOSED, SIGNUP_CLOSED_WHY
        return None, ""

    def _signup_switched_off(self) -> None:
        """Refused (503, with how it is opened) when this login's switch closes sign-up by email. Every step of a
        sign-up asks, so one begun while it was open (its code out, its address verified) makes no account once the
        login has been started again closed."""
        if self._signup_closed:
            raise Refused(HTTPStatus.SERVICE_UNAVAILABLE, self._signup_closed)

    def signup_closed_why(self) -> str:
        """Why no sign-up by email here, or "" when there is one: a local login takes none; a domain's whose switch
        closes it takes none, whatever email server it has (0.20.0: nothing of its mail is looked at then, and no mail
        record is asked for); else it needs an email server, the one its mail record names or the one its file's
        [mail] names."""
        if self.scope.kind != "domain":
            return (f"this login is local ({self.scope.label}): no sign-up by email; accounts are made here on the page "
                    "(Sign up) or with `liminal-login user add NAME`")
        if self._signup_closed:
            return self._signup_closed
        s = self.mailer.settings
        if not s.configured:
            return "email sending is not set up: " + "; ".join(s.problems()) + " (or `liminal-login user add NAME` here)"
        if s.direct and not self._domain_mail_record():
            return (f"no email server for {self.scope.domain}: none in its mail record (MX) and none named in "
                    "liminal-login.cfg's [mail] (or `liminal-login user add NAME` here)")
        return ""

    def signup_open(self) -> bool:
        return self.signup_closed_why() == ""

    def signup_status(self) -> dict:
        """The status's word on signing up: whether a code can make an account here, and why not. A local login sends no
        email, so it names no mail account (0.12.1: it named this machine's, the sender's address among them, though it
        never sends a message); a domain's says how its codes go out and the mail server's word on the last one."""
        why = self.signup_closed_why()
        if self.scope.kind != "domain":
            return {"email": False, "local": True, "configured": False, "lastSent": None, "why": why}
        return {"email": why == "", "local": False, **self.mailer.settings.describe(), "lastSent": self.last_sent, "why": why}

    def mail_words(self) -> str:
        """How the codes go out, in words for the start-up line (0.12.1: a local login said "passkeys through direct",
        this machine's mail account, though it sends none)."""
        if self.scope.kind != "domain":
            return "a local login: no email"
        if self._signup_closed:  # by its switch (0.20.0): no code goes out, whatever mail account is set
            return "sign-up by email closed (`signup = open` in liminal-login.cfg opens it): no passkeys"
        s = self.mailer.settings
        return f"passkeys through {s.host}" if s.configured else "no mail account set (LIMINAL_SMTP_*): no passkeys"

    def _domain_mail_record(self) -> list[str]:
        now = time.monotonic()
        if self._exchangers is None or now - self._exchangers[0] > MX_SECONDS:
            self._exchangers = (now, mx_records(self.scope.domain) or [])
        return self._exchangers[1]

    @property
    def session_seconds(self) -> float:
        raw = (os.environ.get(SESSION_MINUTES_VAR) or "").strip()
        try:
            minutes = float(raw) if raw else SESSION_MINUTES
        except ValueError:
            minutes = SESSION_MINUTES
        return max(minutes, 0.1) * 60

    # -- sessions --------------------------------------------------------------------------------
    def _tokens(self, handler) -> list[str]:
        """The session tokens a request carries: the header's, then every cookie of this app's name
        (a browser may hold more than one, from another path or an earlier sign-in: the live one counts)."""
        out = [handler.headers.get(SESSION_HEADER) or ""]
        for part in (handler.headers.get("Cookie") or "").split(";"):
            name, _, value = part.strip().partition("=")
            if name == self.cookie_name:
                out.append(value)
        return [t for t in out if t]

    def _token(self, handler) -> str | None:
        tokens = self._tokens(handler)
        with self._lock:
            live = [t for t in tokens if t in self._sessions]
        return live[0] if live else (tokens[0] if tokens else None)

    def session(self, handler) -> Session | None:
        """The request's session, its idle clock reset; None when there is none, or it idled out
        (closed then, with every other session idle too long)."""
        token = self._token(handler)
        now = time.monotonic()
        with self._lock:
            gone = self._sweep(now)
            s = self._sessions.get(token) if token else None
            if s is not None:
                s.last = now
        self._closed(gone)
        return s

    def user_login(self, handler):
        """The person at the browser of `handler` as the library's Login (0.17.7, Monday list item 21: what an app that
        holds this login reads and keeps of their preferences and licences: App.user_login): one of this login's own
        users over their store (SessionLogin), a user of another login over theirs (RemoteSessionLogin); else the
        frame's (this app's login: none for a login held by an app). The session is looked at, never kept alive by
        it: the pages' polls do not hold a session open that its user left."""
        from .userlogin import RemoteSessionLogin, SessionLogin

        token = self._token(handler) if handler is not None else None
        now = time.monotonic()
        with self._lock:
            s = self._sessions.get(token) if token else None
        if s is not None and now - s.last <= self.session_seconds:
            return RemoteSessionLogin(self, s) if isinstance(s, RemoteSession) else SessionLogin(self, s)
        return self.login  # the frame's: none for a login an app holds (that app's own is read then)

    def _sweep(self, now: float) -> list:
        """Under the lock: every session idle too long, taken out (the caller closes them once the lock is let go: a
        store's close waits for a request still using it). The review of 2026-11-21, item 26: a session was ended only
        when its own token came back, so one left without a sign-out kept its store open and its key in memory until
        the process stopped, and every sign-in added one; now each sign-in and each look at a session ends them all,
        a remote user's too (signed out at their own login as well: _closed)."""
        limit = self.session_seconds
        idle = [t for t, s in self._sessions.items() if now - s.last > limit]
        return [self._sessions.pop(t) for t in idle]

    def _closed(self, gone: list, why: str = "idle") -> None:
        for s in gone:
            s.close()
            self.log(f"login: {s.user.name}'s session ended ({why})")
            if isinstance(s, RemoteSession):
                self._sign_out_there(s)

    def _sign_out_there(self, s: RemoteSession) -> threading.Thread:
        """A remote user's session ended here (idle, or the login stopping) signed out at their own login too. The review
        of 2026-11-21, item 26: only a sign-out on the page did that, so a session that idled out here, or was left
        when the login stopped, stayed signed in at their login with its token alive there. Best effort, on a thread of
        its own: no request here waits on another login; one that does not answer ends it there by itself once idle."""

        def run():
            try:
                self._remote_call(s.remote, "POST", "/api/sign-out", {}, s.remote_token)
            except Exception:  # noqa: BLE001 - Refused (it does not answer), or anything else: best effort
                self.log(f"login: {s.remote} did not answer the sign-out of {s.user.name}; its session ends there by itself")

        thread = threading.Thread(target=run, name="liminal-login-remote-sign-out", daemon=True)
        with self._lock:
            self._signing_out = [t for t in self._signing_out if t.is_alive()] + [thread]
        thread.start()
        return thread

    def _end_others(self, s: Session, why: str) -> int:
        """Every other session of `s`'s user ended and closed, `s` kept (the review of 2026-11-21, item 26: a password
        changed left every other browser or client signed in with the old one, a session taken with it among them)."""
        name = s.user.name.lower()
        with self._lock:
            others = [t for t, o in self._sessions.items()
                      if t != s.token and isinstance(o, Session) and o.user.name.lower() == name]
            gone = [self._sessions.pop(t) for t in others]
        self._closed(gone, why)
        return len(gone)

    def _require(self, handler) -> Session:
        """The request's session of one of this login's own users (a user of another login is answered by their own:
        what they may ask is passed there before this)."""
        s = self.session(handler)
        if s is None:
            raise Refused(HTTPStatus.UNAUTHORIZED, "not signed in")
        if isinstance(s, RemoteSession):
            raise Refused(HTTPStatus.FORBIDDEN, f"a user of another login: ask your own ({s.remote})")
        return s

    def _open(self, user: User) -> Session:
        vault = KeyPairStore(store_file(self.stores_dir, user.name), user.vault_key)
        s = Session(_masked(secrets.token_urlsafe(32)), user, vault, time.monotonic())
        with self._lock:
            gone = self._sweep(s.last)
            self._sessions[s.token] = s
        self._closed(gone)
        return s

    def _end(self, token: str | None) -> Session | None:
        with self._lock:
            s = self._sessions.pop(token, None) if token else None
        if s is not None:
            s.close()
        return s

    def end_sessions(self) -> None:
        with self._lock:
            sessions, self._sessions = list(self._sessions.values()), {}
        for s in sessions:
            s.close()
            if isinstance(s, RemoteSession):  # and at their own login (the review of 2026-11-21, item 26)
                self._sign_out_there(s)

    def sessions(self) -> list[str]:
        """Who is signed in now (the names), for the command line."""
        with self._lock:
            return sorted({s.user.name for s in self._sessions.values()})

    def start(self, port: int | None = None, open_browser: bool = False) -> str:
        """The frame's start (its own server on its own port), its handler extended with Xiu's paths (/xiu/, xiu.py).
        The frame makes the handler and starts serving in one call, so the extension is put on the server just after:
        a request for /xiu/ in that first instant is answered as the frame answers it (not found); every other path is
        the frame's either way."""
        url = super().start(port, open_browser)
        server = self._httpd  # the frame's server, made by this start (a start after a stop makes a new one)
        if server is not None:
            server.RequestHandlerClass = with_xiu(server.RequestHandlerClass, self)
        return url

    def stop(self) -> None:
        super().stop()
        self.end_sessions()
        for name in list(self._plugins):  # its plugins let go (the frame leaves them to an app with a stop of its own)
            self.detach(name)
        # the remote users' sign-outs a moment to go out before the process ends: a short wait, never a long one
        deadline = time.monotonic() + SIGN_OUT_WAIT_SECONDS
        with self._lock:
            waiting, self._signing_out = self._signing_out, []
        for t in waiting:
            t.join(max(deadline - time.monotonic(), 0))

    def close(self) -> None:
        self.stop()
        if self.users is not self.own_users:
            self.users.close()
        self.own_users.close()

    # -- its plugins (0.18.0; liminal-libs 1.92.0: LoginPlugin) -------------------------------------------------------
    def login_plugins(self) -> dict:
        """The login's plugins attached here, by name, in their order: those it was given, else the registry's login
        plugins, each attached the first time they are asked for (a plugin another app holds is left to it)."""
        with self._plugins_lock:
            if not self._plugins_attached and not self.stopping:
                self._plugins_attached = True
                for p in self._candidates():
                    if getattr(p, "app", None) is None:
                        try:
                            self.attach(p)
                        except Exception as e:  # noqa: BLE001 - one that cannot be attached is said, the others go on
                            self.log(f"login: {p.name} could not be attached ({type(e).__name__}: {e})")
        return {n: p for n, p in self._plugins.items() if isinstance(p, LoginPlugin)}

    def _candidates(self) -> list:
        if self._given_plugins is not None:
            return [p for p in self._given_plugins if isinstance(p, LoginPlugin)]
        from liminal_libs.sources import registry  # when asked: it loads the plugins

        return list(registry.logins().values())

    def kept_of(self, name: str) -> dict:
        """What a plugin keeps through this login (its own folder's settings, PLUGIN_KEPT + its name): {} for nothing."""
        raw = self.own_users.setting(PLUGIN_KEPT + name)
        try:
            kept = json.loads(raw) if raw else {}
        except ValueError:
            kept = {}
        return kept if isinstance(kept, dict) else {}

    def keep_for(self, name: str, changes: dict) -> dict:
        """A plugin's `keep` kept: each name set to its value, or forgotten for None; the whole of what it keeps."""
        kept = self.kept_of(name)
        for k, v in changes.items():
            if v is None:
                kept.pop(str(k), None)
            else:
                kept[str(k)] = v
        self.own_users.set_setting(PLUGIN_KEPT + name, json.dumps(kept, sort_keys=True))
        return kept

    def _users_place(self) -> UsersPlace:
        """Where this login's users are, as it starts: its own folder, unless one of its plugins says otherwise by what it
        keeps (`place`). A plugin that cannot say (not installed here, or its place cannot be reached): its own folder,
        said in the log and on its page. The plugins are looked for only when one of them keeps something here."""
        own = UsersPlace(own=True, users_file=str(self.dir / "users.db"), stores=str(self.dir / "users"), folder=str(self.dir))
        kept_names = [k[len(PLUGIN_KEPT):] for k in self.own_users.setting_keys(PLUGIN_KEPT)]
        if not kept_names:
            return own
        try:
            candidates = {p.name: p for p in self._candidates()}
        except Exception as e:  # noqa: BLE001 - the plugins could not be loaded: its own folder, said
            candidates = {}
            self.log(f"login: its plugins could not be loaded ({type(e).__name__}: {e})")
        for name in kept_names:
            kept = self.kept_of(name)
            p = candidates.get(name)
            if p is None:
                if kept.get("pointer") or kept.get("store"):  # 0.18.0's pointer, 0.19.0's preferred location
                    note = (f"{name}, which points this login elsewhere, is not installed here: its own folder's users "
                            "are used")
                    self.log(f"login: {note}")
                    return replace(own, note=note)
                continue
            if not p.gives("place"):
                continue
            try:
                place = p.place(kept)
            except Exception as e:  # noqa: BLE001 - LoginRefusal in its words, or anything else: its own folder
                why = e.words if isinstance(e, LoginRefusal) else f"{type(e).__name__}: {e}"
                note = f"pointed at {_kept_words(kept)}, which could not be used at this start ({why}): its own folder's users are used"
                self.log(f"login: {note}")
                return replace(own, pointer=kept.get("pointer") or None, note=note)
            if isinstance(place, UsersPlace) and not place.own and place.users_file:
                if place.note:  # its fallback folder (0.19.0), and why: said before where it reads them
                    self.log(f"login: {place.note}")
                self.log(f"login: its users are read from {_pointer_words(place.pointer)} ({place.users_file})")
                return place
        return own

    def _open_place(self) -> UserStore:
        """The users file of the place a plugin gave, opened (0.19.0): one that cannot be opened (its folder cannot be
        made, the file is not a database) leaves the login on its own folder, said, as a place that cannot be used."""
        try:
            return UserStore(Path(self.place.users_file))
        except Exception as e:  # noqa: BLE001 - OSError, sqlite3's: its own folder, said
            # the note is the status's too: the place's words and the error's in the log alone (no file named there)
            note = f"its users file could not be opened at this start ({type(e).__name__}): its own folder's users are used"
            self.log(f"login: {_pointer_words(self.place.pointer)} ({self.place.users_file}) could not be opened at this "
                     f"start ({type(e).__name__}: {e}): its own folder's users are used")
            own = self.dir
            self.place = UsersPlace(own=True, users_file=str(own / "users.db"), stores=str(own / "users"), folder=str(own),
                                    pointer=dict(self.place.pointer) if self.place.pointer else None, note=note)
            return self.own_users

    def current_place(self) -> UsersPlace:
        """Where its users are now, with their number and names (no more of them)."""
        names = tuple(u["name"] for u in self.users.names())
        return replace(self.place, users=len(names), names=names)

    def viewer(self, s) -> Viewer:
        """The person of a session as a login plugin is shown them: never a value, a password or a key."""
        if isinstance(s, RemoteSession):
            return Viewer(s.user.name, admin=False, remote=s.remote, keystore=None, place=self.current_place())
        path = Path(s.vault.path)
        size = sum(f.stat().st_size for f in (path, path.with_name(path.name + "-wal")) if f.is_file())
        store = Keystore(s.user.name, str(path), "file", "this machine's own disk: opened by this login while you are "
                         "signed in, its values sealed under your vault key", size, tuple(s.vault.names()))
        return Viewer(s.user.name, admin=self.is_admin(s), remote="", keystore=store, place=self.current_place())

    def _plugin_route(self, handler, method: str, path: str, body: dict):
        """The login's plugins' routes (PLUGINS_PATH): any signed-in user sees their list and their tabs' pages; a change
        on a tab that only the admin may change is refused to anyone else before the plugin is asked."""
        s = self.session(handler)
        if s is None:
            raise Refused(HTTPStatus.UNAUTHORIZED, "not signed in")
        found = self.login_plugins()
        rest = path[len(PLUGINS_PATH):].strip("/")
        if not rest and method == "GET":
            return 200, {"plugins": [{"name": p.name, "title": p.title, "about": p.about, "icon": getattr(p, "ICON", "") or "plug",
                                      "version": p.version, "tabs": [t.as_dict() for t in p.TABS]} for p in found.values()],
                         "admin": self.is_admin(s)}
        name, _, tab_id = rest.partition("/")
        p = found.get(name)
        if p is None:
            raise Refused(HTTPStatus.NOT_FOUND, f"no plugin {name!r} is attached to this login")
        tab = p.tab(tab_id)
        if tab is None:
            raise Refused(HTTPStatus.NOT_FOUND, f"{p.title or name} has no tab {tab_id!r}")
        viewer = replace(self.viewer(s), kept=self.kept_of(name))
        if method == "GET":
            with asking.asking(asking.PAGE):
                try:
                    return 200, self.ask(name, "page", tab.id, viewer)
                except LoginRefusal as e:
                    return e.status, e.answer()
        if method != "POST":
            raise Refused(HTTPStatus.METHOD_NOT_ALLOWED, "a tab is read (GET) or changed (POST)")
        if tab.admin and not viewer.admin:
            self.log(f"login: {s.user.name} was refused a change on {name}'s {tab.id} tab (not the admin)")
            raise Refused(HTTPStatus.FORBIDDEN, ADMIN_ONLY)
        with asking.asking(asking.PAGE):
            try:
                answer = self.ask(name, "change", tab.id, viewer, dict(body))
            except LoginRefusal as e:
                return e.status, e.answer()
        answer = dict(answer or {})
        keep = answer.pop("keep", None)
        if isinstance(keep, dict) and keep:
            self.keep_for(name, keep)
            self.log(f"login: {s.user.name} changed {name}'s {tab.id} tab: {', '.join(sorted(keep))} kept "
                     "(taken at the login's next start)")
            answer["kept"] = sorted(keep)
        return 200, answer

    def _cookie(self, token: str | None) -> list[tuple[str, str]]:
        value = f"{self.cookie_name}={token}; Path=/; HttpOnly; SameSite=Strict" if token \
            else f"{self.cookie_name}=; Path=/; HttpOnly; SameSite=Strict; Max-Age=0"
        return [("Set-Cookie", value)]

    def _signed_in(self, user: User, status: int = 200):
        s = self._open(user)
        self.log(f"login: {user.name} signed in")
        return status, {"token": s.token, "user": user.as_dict(), "admin": self.is_admin(s)}, self._cookie(s.token)

    # -- the users of other logins (0.15.0): name@their.domain signs in at their own login, which does the work -----
    def remote_url(self, host: str) -> str:
        """Where the login of `host` answers: named in [remotes] (this login's file or LIMINAL_LOGIN_REMOTES), else
        https://host. An address is taken only from what is named there: a host typed in a name is a domain, never an
        address with a scheme of its own (the review of LOG-C1's fix, 2026-11-25: name@http://127.0.0.1:8795, typed
        through a front, had this login ask itself over http as a program at its own machine, whose sign-ins it then
        counted and held back). ValueError for one."""
        host = str(host or "").strip().lower().strip(".")
        if "://" in host:
            raise ValueError("a login is named by its domain (name@their.domain), not by an address")
        return remote_address(self.remotes.get(host) or host)

    def remote_of(self, who) -> tuple[str, str] | None:
        """(name, domain) when `who` is a user of another login, name@their.domain: not this login's own domain, and
        no user here signs in with that address as their email; None for one of this login's own."""
        who = str(who or "").strip()
        name, at, host = who.rpartition("@")
        host = host.strip().lower().strip(".")
        if not at or not name or not host:
            return None
        if self.scope.kind == "domain" and host == self.scope.domain:
            return None
        if self.users.has_email(who) or self.users.exists(who):  # a user here by that address, or named so (before 0.17.3)
            return None
        return name, host

    def own_name(self, who) -> str:
        """name@this.domain as the name alone (one of this login's own users), unless a user here has that address as
        their email."""
        who = str(who or "").strip()
        name, at, host = who.rpartition("@")
        if at and name and self.scope.kind == "domain" and host.strip().lower().strip(".") == self.scope.domain \
                and not self.users.has_email(who):
            return name
        return who

    def _remote_call(self, base: str, method: str, path: str, body: dict | None = None, token: str | None = None,
                     query: dict | None = None) -> tuple[int, dict]:
        """One ask of a remote login, over https (http only to this machine): its status and its JSON; never through a
        proxy; the session it gave in the session header. 503 in words when it does not answer."""
        url = base + path + (("?" + urlencode(query)) if query else "")
        headers = {"Accept": "application/json", "User-Agent": f"liminal-login/{__version__}"}
        if token:
            headers[SESSION_HEADER] = token
        data = None
        if method != "GET":
            headers[WRITE_HEADER] = "1"
            headers["Content-Type"] = "application/json"
            data = json.dumps(body or {}).encode("utf-8")
        request = urllib.request.Request(url, data=data, method=method, headers=headers)
        try:
            with self._remote_opener.open(request, timeout=REMOTE_SECONDS) as r:
                status, raw = r.status, r.read(REMOTE_MAX)
        except urllib.error.HTTPError as e:
            status, raw = e.code, e.read(REMOTE_MAX)
        except (urllib.error.URLError, OSError, TimeoutError, ValueError) as e:
            raise Refused(HTTPStatus.SERVICE_UNAVAILABLE, f"the login at {base} does not answer: {getattr(e, 'reason', e)}") from None
        try:
            out = json.loads(raw) if raw else {}
        except ValueError:
            out = {"error": f"the login at {base} answered something that is not JSON"}
        return status, (out if isinstance(out, dict) else {"error": f"the login at {base} answered something unexpected"})

    def _remote_sign_in(self, name: str, host: str, body: dict, path: str = "/api/sign-in"):
        """A user of another login signed in there (their password, or their login's secret user), the session it gave
        kept here behind one of this login's own; their answer passed back when it says no."""
        try:
            base = self.remote_url(host)
        except ValueError as e:  # a name like a@[ (the review of 2026-11-21, item 26: a 500, the error of the server's)
            raise Refused(HTTPStatus.BAD_REQUEST, f"{name}@{host} names no login that can be asked: {e}") from None
        payload = {"name": name, **({"password": body.get("password")} if path == "/api/sign-in" else {})}
        status, data = self._remote_call(base, "POST", path, payload)
        if status != 200 or not data.get("token"):
            self.log(f"login: a sign-in at {base} was refused ({status})")
            raise Refused(status if 400 <= status < 600 else HTTPStatus.BAD_GATEWAY,
                          str(data.get("error") or f"the login at {base} said no"))
        who = f"{(data.get('user') or {}).get('name') or name}@{host}"
        s = RemoteSession(_masked(secrets.token_urlsafe(32)), RemoteUser(who), base, _masked(str(data["token"])),
                          time.monotonic(),
                          bool(data.get("passwordless")))
        with self._lock:
            gone = self._sweep(s.last)
            self._sessions[s.token] = s
        self._closed(gone)
        self.log(f"login: {who} signed in at {base}")
        # their own login's admin, perhaps: never this one's (0.17.0)
        return 200, {"token": s.token, "user": {"name": who, "remote": base}, "passwordless": s.passwordless,
                     "admin": False}, self._cookie(s.token)

    def _remote_ask(self, s: RemoteSession, method: str, path: str, query: dict, body: dict | None):
        """What a remote user asks, asked of their own login with its session; when it has ended there, it ends here."""
        status, data = self._remote_call(s.remote, method, path, body, s.remote_token, query)
        if status == HTTPStatus.UNAUTHORIZED:
            self._end(s.token)
            return 401, {"error": f"your session at {s.remote} has ended: sign in again"}, self._cookie(None)
        if path == "/api/me" and status == 200:
            # whatever they are at their own login, they are not this one's admin (0.17.0)
            data = {**data, "name": s.user.name, "remote": s.remote, "admin": False,
                    "passwordless": s.passwordless or bool(data.get("passwordless"))}
        return status, data

    def _secret_password_kept(self, s) -> bool:
        """Whether a session's user is a secret user, whose password is a key its login keeps and is never changed (0.16.1):
        in without a password (this login's secret user, or a remote login's), or this login's secret user however it came
        in (with the key itself)."""
        if s.passwordless:
            return True
        if isinstance(s, RemoteSession):
            return False
        return s.user.name.lower() in {n.lower() for n in self.users.passwordless_kept()}

    def is_admin(self, s) -> bool:
        """Whether a session is the login's admin: its secret user, signed in here (0.17.0; the user, 2026-11-15: "let
        the secret user be the admin"). A user of another login is never this login's admin."""
        if s is None or isinstance(s, RemoteSession):
            return False
        kept = self.users.secret_kept()
        return kept is not None and kept[0].lower() == s.user.name.lower()

    def _secret_sign_in(self, handler, body: dict):
        """A user in without a password: a local login only, and a program at its own machine only, never a request a
        front handed on (LOG-C1: 403 before anything, the page then asks for the password). The name typed is the secret
        user's as the database keeps it (`secret` before it is made), or `default`, or another name the database keeps a
        password for (0.17.0); the user is made the first time, its password a random one kept in the database; refused
        when a user of that name has a password of their own. Any other name: 400 (the page goes on to its password).
        name@their.domain: their login's own, asked there, from this machine alone too."""
        if not web.from_this_machine(handler):
            raise Refused(HTTPStatus.FORBIDDEN, NOT_HERE)
        remote = self.remote_of(body.get("name"))
        if remote is not None:
            return self._remote_sign_in(*remote, body, "/api/sign-in/secret")
        if self.scope.kind == "domain":
            raise Refused(HTTPStatus.FORBIDDEN, "the secret user is only for a local login: sign in with your password")
        typed = str(body.get("name") or "").strip().lower()
        secret = typed == self.users.secret_name().lower()
        if not typed or not (secret or typed == DEFAULT_NAME or typed in {n.lower() for n in self.users.passwordless_kept()}):
            raise Refused(HTTPStatus.BAD_REQUEST, NOT_PASSWORDLESS)
        which = "secret" if secret else typed
        with self._secret_lock:  # made once, however many ask for it at the same moment
            made = (self.users.secret_kept() is None) if secret else typed not in {n.lower() for n in self.users.passwordless_kept()}
            try:
                name, password = self.users.make_secret(LEGACY_SECRET_PASSWORDS) if secret else self.users.make_passwordless(typed)
            except ValueError:
                time.sleep(self.failure_delay)
                raise Refused(HTTPStatus.UNAUTHORIZED, "wrong name or password") from None
        if made:
            self.log(f"login: the {which} user was made (no password: its own is kept in the login's database)")
        user = self.users.verify(name, password)
        if user is None:  # its row changed outside the login: its kept password no longer opens it
            time.sleep(self.failure_delay)
            raise Refused(HTTPStatus.UNAUTHORIZED, "wrong name or password")
        s = self._open(user)
        s.passwordless = True
        self.log(f"login: {user.name} signed in (the {which} user, no password)")
        return 200, {"token": s.token, "user": user.as_dict(), "passwordless": True, "admin": self.is_admin(s)}, self._cookie(s.token)

    def _origin(self, handler) -> tuple[str, str]:
        """Where a sign-in comes from, for its throttle: ("here", the address) for a program on this machine itself,
        ("away", the address the front says) for what a front handed on (liminal_libs.web)."""
        return ("here" if web.from_this_machine(handler) else "away"), web.peer(handler)

    def _password_sign_in(self, handler, body: dict):
        """A sign-in with a password: one of this login's own users, or name@their.domain at their own login, which
        does the work after. Throttled (throttle.py): past its limits, from where it came or for the name typed, it is
        answered 429 at once, before any key is derived or another login is asked. The try is counted before either and
        taken back unless the name or the password was wrong (the password right, another login not answering, an
        error), so the limits hold however many arrive together; and the keys of this login's own users are derived a
        few at once, the others waiting their turn (the review of LOG-C1's fix, 2026-11-25)."""
        typed = str(body.get("name") or "")
        where, peer = self._origin(handler)
        remote = self.remote_of(typed)
        # one user, one count: another login's by the name and the domain their login is asked with, whatever dots and
        # spaces were typed around them (ada@remote.test. is ada@remote.test); this login's own by the name typed
        # (name@this.domain: the name)
        counted = f"{remote[0].strip()}@{remote[1]}" if remote is not None else self.own_name(typed)
        wait, at = self.throttle.tried(where, peer, counted)
        if at is None:
            return self._wait_answer(wait, "failed sign-ins")
        wrong = False
        try:
            if remote is not None:  # name@their.domain: their own login signs them in, and does the work after
                try:
                    return self._remote_sign_in(*remote, body)
                except Refused as e:
                    wrong = e.status == HTTPStatus.UNAUTHORIZED
                    raise
            with self.throttle.deriving(where):
                user = self.users.verify(counted, body.get("password"))
            wrong = user is None
        finally:
            if wrong:
                self._failed(where, peer, counted)
            else:  # right, or neither right nor wrong: not a failed sign-in
                self.throttle.forget(where, peer, counted, at)
        if user is None:
            if self.failure_delay:
                time.sleep(self.failure_delay)
            self.log("login: a sign-in failed (wrong name or password)")
            raise Refused(HTTPStatus.UNAUTHORIZED, "wrong name or password")
        return self._signed_in(user)

    def _change_password(self, handler, s: Session, body: dict):
        """The session's user's password changed (s.user moved onto the new one), or the 429 a change held back is
        answered with. Its current password is checked as a sign-in's is (item 14's review, A6: a session left signed in
        was an oracle for the account's password, each wrong guess a 400 at once, never counted, its key derived beside
        any number of others): counted for the user's name and from where it came, in the failed sign-ins' counts,
        before its key is derived, and past either limit answered 429 at once; taken back unless the current password
        was wrong (a new one refused, an error); its keys derived behind the same gate as a sign-in's; a wrong one
        waits the failure delay, then 400 as before."""
        where, peer = self._origin(handler)
        name = s.user.name
        wait, at = self.throttle.tried(where, peer, name)
        if at is None:
            return self._wait_answer(wait, WRONG_PASSWORDS)
        wrong = False
        try:
            with self.throttle.deriving(where):
                changed = self.users.change_password(name, body.get("old"), body.get("new"))
        except WrongPassword as e:
            wrong = True
            refusal = str(e)
        except ValueError as e:  # the new one refused (too short): not a guess
            raise Refused(HTTPStatus.BAD_REQUEST, str(e)) from None
        finally:
            if wrong:
                self._failed(where, peer, name, WRONG_PASSWORDS)
            else:  # changed, or not a guess: nothing stays counted
                self.throttle.forget(where, peer, name, at)
        if wrong:
            if self.failure_delay:
                time.sleep(self.failure_delay)
            self.log("login: a password change was refused (the current password was wrong)")
            raise Refused(HTTPStatus.BAD_REQUEST, refusal)
        s.user = changed
        return None

    def _failed(self, where: str, peer: str, name: str, what: str = "failed sign-ins") -> None:
        """A wrong name or password, or a sign-up's wrong code (`what`), counted when it was tried (never the name, the
        password or the code in the log): said once it holds the next back."""
        if self.throttle.wait(where, peer, name) > 0:
            self.log(f"login: too many {what} {'at this machine' if where == 'here' else 'from ' + peer}: "
                     f"the next wait, {self.throttle.window:g} s at the most")

    @staticmethod
    def _wait_answer(wait: float, what: str):
        """What a try held back is answered: 429, the seconds in its words and in Retry-After."""
        seconds = max(1, math.ceil(wait))
        return 429, {"error": f"too many {what}: try again in {seconds} s"}, [("Retry-After", str(seconds))]

    # -- the routes ------------------------------------------------------------------------------
    def api(self, handler, method: str, path: str, query: dict, body: dict | None):
        """The routes (_api). A store closed under a request is said as a session ended (0.17.2). Behind a front the
        browser reached over https, every cookie set is Secure (LOG-C1), so it travels over https alone; at this machine,
        over http, as it always was. On a library older than the one it needs (LIBS_FLOOR) nothing is answered but
        that."""
        if not hasattr(web, "from_this_machine"):
            raise Refused(HTTPStatus.SERVICE_UNAVAILABLE, LIBS_TOO_OLD)
        try:
            answer = self._api(handler, method, path, query, body)
        except VaultClosed:  # signed out (or the session ended) while this request was using the store (0.17.2)
            raise Refused(HTTPStatus.UNAUTHORIZED, "signed out while this was being asked: sign in again") from None
        if len(answer) > 2 and answer[2] and web.forwarded_https(handler):
            pairs = list(answer[2].items()) if isinstance(answer[2], dict) else list(answer[2])
            secure = [(k, v if k.lower() != "set-cookie" or "secure" in {p.strip().lower() for p in v.split(";")}
                       else f"{v}; Secure") for k, v in pairs]
            answer = (answer[0], answer[1], secure, *answer[3:])
        return answer

    def _api(self, handler, method: str, path: str, query: dict, body: dict | None):
        body = body or {}
        if path == "/api/me/password" and method == "PUT":
            # a secret user's password is never changed (0.16.1; 0.15.1 let a new one replace the key the login keeps):
            # refused here before anything, a remote login's secret user too (never asked there)
            s = self.session(handler)
            if s is not None and self._secret_password_kept(s):
                raise Refused(HTTPStatus.FORBIDDEN, SECRET_PASSWORD_KEPT)
        if path == CODEBASE or path.startswith(CODEBASE + "/"):
            # the code base (0.17.6; Monday list item 15): the library's route every App answers (its repositories, their
            # remotes, how far behind), here only for who may see this machine's code: one of this login's own users
            # signed in to a local login (never a user of another login, and never on a domain's login, whose users are
            # anyone who signs up by email). Its page lists it only then (login.js mayCodebase).
            self._require(handler)
            if self.scope.kind == "domain":
                raise Refused(HTTPStatus.FORBIDDEN, "a domain's login shows no code base: its users are anyone who signs up")
        if path == APIS_PATH and method == "GET" and not query.get("plugin"):
            # its own two views (0.20.1; Monday list item 17): what its code calls, its routes and what it associates
            # with, for the same users as its code base
            self._require(handler)
            if self.scope.kind == "domain":
                raise Refused(HTTPStatus.FORBIDDEN, NO_OWN_APIS)
        elif path == APIS_PATH and method == "GET" and self.session(handler) is None:
            # a plugin's two (?plugin=NAME, the frame's, since 0.18.0) ask a session, as its plugins' list and pages do
            # (the user, 2026-11-26: "A signed-in session"); any signed-in user, a user of another login too
            raise Refused(HTTPStatus.UNAUTHORIZED, "not signed in")
        if path in REMOTE_ROUTES or (path.startswith("/api/pairs/") and path != "/api/pairs/known"):
            s = self.session(handler)
            if isinstance(s, RemoteSession):  # a user of another login: asked there (0.15.0)
                return self._remote_ask(s, method, path, query, body if method != "GET" else None)
        if path == "/api/status" and method == "GET":
            s = self.session(handler)
            return 200, {"users": self.users.count(), "signedIn": s is not None, "name": s.user.name if s else None,
                         "remote": s.remote if isinstance(s, RemoteSession) else None, "admin": self.is_admin(s),
                         "for": self.namespace, "forTitle": self.title_for,
                         "superclass": self.superclass.describe() if self.superclass is not None else None,
                         "scope": self.scope.describe(), "place": self._place_said(),
                         "signup": self.signup_status(), "app": self.describe()}
        if path == "/api/users" and method == "GET":
            self._require(handler)
            return 200, {"users": self.users.names()}
        if path == "/api/users" and method == "POST":
            # a domain's login: a user signed in adds one, everyone else signs up with a code, and the first user is made
            # at its machine (`liminal-login user add NAME`), never here without a session, not even while it has none
            # (LOG-C1); a local login: anyone at this machine signs up on the page (0.14.0, the user: "signup and sign-in
            # should be options too"), and nobody a front hands on does without a session
            signed_in = isinstance(self.session(handler), Session)  # one of its own users: not another login's
            if not self.users.count() and self.signup_open():
                raise Refused(HTTPStatus.CONFLICT, "the first account is made with a code sent to your email (sign up)")
            if not signed_in and self.scope.kind == "domain":
                if self.users.count():
                    raise Refused(HTTPStatus.UNAUTHORIZED, "sign in to add a user")
                raise Refused(HTTPStatus.FORBIDDEN, FIRST_AT_THE_MACHINE)
            if not signed_in and not web.from_this_machine(handler):
                raise Refused(HTTPStatus.FORBIDDEN, NO_SESSION_HERE)
            try:
                user = self.users.create(body.get("name"), body.get("password"), body.get("email") or None)
            except ValueError as e:
                raise Refused(HTTPStatus.BAD_REQUEST, str(e)) from None
            self.log(f"login: user {user.name} created")
            return 201, user.as_dict()
        if path == PLUGINS_PATH or path.startswith(PLUGINS_PATH + "/"):  # its plugins (0.18.0)
            return self._plugin_route(handler, method, path, body)
        if path == "/api/sign-in/secret" and method == "POST":
            return self._secret_sign_in(handler, body)
        if path == "/api/signup" and method == "POST":
            return self._signup(handler, body)
        if path == "/api/signup/resend" and method == "POST":
            return self._resend(handler, body)
        if path == "/api/signup/verify" and method == "POST":
            return self._verify(handler, body)
        if path == "/api/signup/complete" and method == "POST":
            return self._complete(body)
        if path == "/api/sign-in" and method == "POST":
            return self._password_sign_in(handler, body)
        if path == "/api/sign-out" and method == "POST":
            for token in self._tokens(handler):  # every session this browser carries
                s = self._end(token)
                if s is not None:
                    self.log(f"login: {s.user.name} signed out")
                if isinstance(s, RemoteSession):  # and theirs at their own login
                    try:
                        self._remote_call(s.remote, "POST", "/api/sign-out", {}, s.remote_token)
                    except Refused:
                        self.log(f"login: {s.remote} did not answer the sign-out; its session ends there by itself")
            return 200, {"signedOut": True}, self._cookie(None)
        if path == "/api/me" and method == "GET":
            return 200, self._me(self._require(handler))
        if path == "/api/me/password" and method == "PUT":
            s = self._require(handler)  # never the secret user: refused at the head of api() (0.16.1)
            held = self._change_password(handler, s, body)
            if held is not None:
                return held
            self.log(f"login: {s.user.name} changed their password")
            ended = self._end_others(s, "the password changed")  # signed in elsewhere with the old one: out
            return 200, {"changed": True, "unlockFingerprint": s.user.unlock_fingerprint, "otherSessionsEnded": ended}
        if path == "/api/pairs" and method == "GET":
            return 200, {"pairs": self._require(handler).vault.names()}
        if path == "/api/pairs/known" and method == "GET":
            s = self.session(handler)
            if isinstance(s, RemoteSession):  # the pairs a plugin here asks for, set or not in their own login's store
                status, data = self._remote_call(s.remote, "GET", "/api/pairs", None, s.remote_token)
                have = {p.get("name") for p in data.get("pairs", []) if isinstance(p, dict)} if status == 200 else set()
                return 200, {"known": [{**r, "set": r["name"] in have} for r in self.superclass_pairs()]}
            return 200, {"known": self.known_pairs(s)}
        if path.startswith("/api/pairs/"):
            s = self._require(handler)
            name = unquote(path[len("/api/pairs/"):])
            try:
                if method == "GET":
                    try:
                        value = s.vault.get(name)
                    except KeyError:
                        raise Refused(HTTPStatus.NOT_FOUND, "no such pair") from None
                    return 200, {**s.vault.info(name), "value": value}
                if method == "PUT":
                    info = s.vault.put(name, body.get("value"), body.get("kind") or "key", body.get("label") or "")
                    self.log(f"login: {s.user.name} kept the pair {info['name']} ({info['kind']})")
                    return 200, info
                if method == "DELETE":
                    if not s.vault.remove(name):
                        raise Refused(HTTPStatus.NOT_FOUND, "no such pair")
                    self.log(f"login: {s.user.name} removed the pair {name}")
                    return 200, {"removed": True, "name": name}
            except ValueError as e:
                raise Refused(HTTPStatus.BAD_REQUEST, str(e)) from None
        return super().api(handler, method, path, query, body)

    # -- a sign-up: the email, its code, then the name and the password ----------------------------
    def _send_code(self, email: str, code: str) -> dict:
        """The code mailed, and the mail server's word that it took the message (the user, 2026-11-06:
        "only if it did, does it wait for the response, if no valid response than don't have me wait to
        enter a code"): a refusal drops the sign-up, so nothing waits for a code that never went out."""
        try:
            sent = self.mailer.send(email, CODE_SUBJECT.format(title=self.title_for),
                                    CODE_TEXT.format(title=self.title_for, code=code, minutes=CODE_MINUTES))
        except MailError as e:
            self.users.forget_signup(email)
            self.log(f"login: the code for {mask(email)} could not be sent, the sign-up dropped: {e}")
            raise Refused(HTTPStatus.SERVICE_UNAVAILABLE, f"the code could not be sent, so nothing waits for one: {e}") from None
        receipt = sent.as_dict()
        self.last_sent = receipt
        return receipt

    def _code_held(self, handler, body: dict):
        """A code asked for, a sign-up begun or its code sent again, while the wrong codes for its address or from where
        it is asked are at their limit: the 429 a code typed would get, and nothing is sent; None when it is not held.
        So a new code gives no tries back (they are the throttle's, by the address and by where they came from), and
        none goes out that could not be typed."""
        where, peer = self._origin(handler)
        wait = self.throttle.wait(where, peer, str(body.get("email") or ""))
        return self._wait_answer(wait, WRONG_CODES) if wait > 0 else None

    def _signup(self, handler, body: dict):
        """An email: its code goes out; the sign-up waits for it. Only a domain's login whose switch does not close it
        and that has an email server takes sign-ups, for addresses at the domain unless its file says `members = any`;
        none while the wrong codes for the address, or from where it is asked, are held back (_code_held)."""
        why = self.signup_closed_why()
        if why:
            raise Refused(HTTPStatus.SERVICE_UNAVAILABLE, why)
        held = self._code_held(handler, body)
        if held is not None:
            return held
        email = (body.get("email") or "").strip().lower()
        if self.scope.members == "domain" and not email.endswith("@" + self.scope.domain):
            raise Refused(HTTPStatus.BAD_REQUEST, f"this login is for {self.scope.domain}: an address at it")
        try:
            code = self.users.start_signup(body.get("email"))
        except ValueError as e:
            raise Refused(HTTPStatus.BAD_REQUEST, str(e)) from None
        waiting = self.users.signup(body.get("email"))
        sent = self._send_code(waiting["email"], code)
        self.log(f"login: a sign-up began for {mask(waiting['email'])}; its code went out "
                 f"({sent['host']} answered {sent['code']} {sent['reply']})")
        return 202, {"email": mask(waiting["email"]), "expiresAt": waiting["expiresAt"], "minutes": CODE_MINUTES, "sent": sent}

    def _resend(self, handler, body: dict):
        """A new code for the sign-up under way: not while the switch closes sign-up, nor while the wrong codes for its
        address or from where it is asked are held back; the old code no longer counts."""
        self._signup_switched_off()
        held = self._code_held(handler, body)
        if held is not None:
            return held
        try:
            code = self.users.resend_signup(body.get("email"))
        except ValueError as e:
            raise Refused(HTTPStatus.BAD_REQUEST, str(e)) from None
        waiting = self.users.signup(body.get("email"))
        sent = self._send_code(waiting["email"], code)
        return 202, {"email": mask(waiting["email"]), "expiresAt": waiting["expiresAt"], "minutes": CODE_MINUTES, "sent": sent}

    def _verify(self, handler, body: dict):
        """The code typed: right, the proof for the last step; wrong, a try spent, and counted where a wrong password
        is (throttle.py; 0.20.0, the last check of LOG-C1's fix: a six-digit code could be guessed at speed, five
        tries with each new code): by where it came from and by the address the code was mailed to, with a sign-in's
        numbers and in its counts. Past either limit it is answered 429 with Retry-After before the code is looked
        at. Counted before it is compared and taken back unless it was wrong (it was right; no sign-up is under way;
        the code has expired, or its tries are spent), so the limits hold for codes sent together."""
        self._signup_switched_off()
        typed = str(body.get("email") or "")
        where, peer = self._origin(handler)
        wait, at = self.throttle.tried(where, peer, typed)
        if at is None:
            return self._wait_answer(wait, WRONG_CODES)
        wrong = False
        try:
            token = self.users.verify_signup(body.get("email"), body.get("code"))
        except ValueError as e:
            wrong = isinstance(e, WrongCode)
            self.log(f"login: a code was refused for {mask(typed)}: {e}")
            raise Refused(HTTPStatus.BAD_REQUEST, str(e)) from None
        finally:
            if wrong:
                self._failed(where, peer, typed, WRONG_CODES)
            else:  # right, or not a guess: nothing stays counted
                self.throttle.forget(where, peer, typed, at)
        self.log(f"login: {mask(typed)} verified its address")
        return 200, {"token": token, "email": mask(typed), "minutes": 30}

    def _complete(self, body: dict):
        """The name and the password chosen: the account is made (its email verified) and signed in. Not while the
        switch closes sign-up."""
        self._signup_switched_off()
        try:
            user = self.users.complete_signup(body.get("email"), body.get("token"), body.get("name"), body.get("password"))
        except ValueError as e:
            raise Refused(HTTPStatus.BAD_REQUEST, str(e)) from None
        self.log(f"login: the account {user.name} was made ({mask(user.email or '')} verified)")
        return self._signed_in(user, 201)

    def known_pairs(self, s: Session | None = None) -> list[dict]:
        """The pairs the superclass's plugins ask for (the user, 2026-11-06: "By the variables": `massive-api-key` for
        MASSIVE_API_KEY), each marked whether the signed-in user has it. Asked of the superclass, since the login knows
        no plugin itself (0.13.0, the user: "the log-in app should not point to platform, integrator or charts"); none
        for the login on its own, or when its superclass gives neither itself nor an address, or does not answer."""
        have = {p["name"] for p in s.vault.names()} if s is not None else set()
        return [{**r, "set": r["name"] in have} for r in self.superclass_pairs()]

    def superclass_pairs(self) -> list[dict]:
        """The superclass's word on the pairs its plugins ask for (asked of the app itself when it holds this login, else
        GET <its address>/api/login/pairs), kept a minute."""
        sup = self.superclass
        if sup is None or not (sup.app is not None or sup.url):
            return []
        now = time.monotonic()
        with self._lock:
            kept = self._pairs_asked
        if kept is not None and now - kept[0] < PAIRS_SECONDS:
            return kept[1]
        rows = self._ask_pairs(sup)
        with self._lock:
            self._pairs_asked = (now, rows)
        return rows

    def _ask_pairs(self, sup: Superclass) -> list[dict]:
        """One question to the superclass: the app itself when it holds this login (0.16.0), else at its address, never
        through a proxy; its rows kept as data (a name a pair can have, the fields the page shows), anything else
        dropped. A superclass that does not answer: none, said in the log."""
        if sup.app is not None:
            try:
                data = {"pairs": list(sup.app.login_pairs())}
            except Exception as e:  # noqa: BLE001 - the app's fault: no pairs, said
                self.log(f"login: {sup.title} did not say which pairs its plugins ask for ({type(e).__name__}: {e})")
                return []
        else:
            opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
            request = urllib.request.Request(sup.url + PAIRS_PATH, headers={"Accept": "application/json"})
            try:
                with opener.open(request, timeout=3) as r:
                    data = json.loads(r.read(1_000_000))
            except (urllib.error.URLError, OSError, ValueError, TimeoutError) as e:
                self.log(f"login: {sup.title} did not say which pairs its plugins ask for ({sup.url}{PAIRS_PATH}: {e})")
                return []
        rows = []
        for r in (data.get("pairs") if isinstance(data, dict) else None) or []:
            if isinstance(r, dict) and isinstance(r.get("name"), str) and PAIR_NAME.match(r["name"]):
                rows.append({"name": r["name"], **{k: str(r.get(k) or "") for k in ("variable", "plugin", "title", "label", "kind", "system")},
                             "secret": bool(r.get("secret"))})
        return rows

    def _place_said(self) -> dict:
        """Where its users are, for the status: its own folder or the central database it points to (by name), and what
        is to be said of it; no file is named to someone not signed in."""
        p = self.place
        pointer = {k: p.pointer[k] for k in POINTER_SAID if k in p.pointer} if p.pointer else None
        return {"own": p.own, "pointer": pointer or None, "fallback": bool(p.pointer and p.pointer.get("fallback")),
                "note": p.note}

    def _me(self, s: Session) -> dict:
        """The signed-in user for the page: who, since when, their store and the fingerprints of the
        keys that mask it (the unlock key from the password, the vault key it wraps); never a key."""
        u = s.user
        return {"name": u.name, "createdAt": u.created_at, "seenAt": u.seen_at, "email": u.email,
                "verified": u.verified_at is not None, "for": self.namespace, "forTitle": self.title_for,
                "store": {"file": str(s.vault.path), "pairs": s.vault.count(), "vaultFingerprint": s.vault.fingerprint,
                          "unlockFingerprint": u.unlock_fingerprint, "kdf": u.kdf, "salt": u.salt.hex(),
                          "usersFile": str(self.users.path)},
                "session": {"minutes": self.session_seconds / 60}, "passwordless": s.passwordless,
                "admin": self.is_admin(s)}
