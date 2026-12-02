"""0.20.4 (Monday list item 11, a gap the live checks of 2026-11-26 found): a tab left at the sign-in card stayed on it
after you signed in on another tab. The page drew the sign-in once, from the login's status as it opened, and
nothing asked again; held in an app's page (that app's sign-in, liminal-libs' signin.js), the app opened only when the
login in its own frame said you signed in there. Now, while the sign-in is drawn and the tab is shown, the page asks
the login's status as the tab is shown again, as it gets the focus and every 30 s; signed in, it is drawn again (and,
held in an app's page, tells that page, which opens the app); still signed out, nothing is drawn again. The script is
read as text, as the login's other tests read it (no browser here); it runs on stand-ins in headless Edge by hand."""
from __future__ import annotations

from liminal_login.app import LoginApp


def _part(js: str, start: str, end: str = "\n  }") -> str:
    at = js.index(start)
    return js[at:js.index(end, at)]


def test_a_tab_at_the_sign_in_asks_whether_you_signed_in_elsewhere_and_moves_on():
    js = (LoginApp.STATIC / "login.js").read_text(encoding="utf-8")
    watch = _part(js, "async function signedInElsewhere(")
    assert "if (!signedOut || signup || document.hidden || checking) return;" in watch  # drawn signed out, shown alone
    assert "st = await api('GET', 'api/status');" in watch
    assert "if (st && st.signedIn === true && signedOut && !signup) render();" in watch  # signed in: drawn again
    assert watch.count("render()") == 1  # still signed out: nothing drawn again, what was typed stays
    assert "document.addEventListener('visibilitychange', () => { if (!document.hidden) signedInElsewhere(); });" in js
    assert "window.addEventListener('focus', signedInElsewhere);" in js
    assert "const SIGNED_OUT_EVERY_S = 30;" in js and "setInterval(signedInElsewhere, SIGNED_OUT_EVERY_S * 1000);" in js


def test_the_sign_in_drawn_is_what_the_page_watches_for():
    js = (LoginApp.STATIC / "login.js").read_text(encoding="utf-8")
    render = _part(js, "async function render(")
    marked, signed_out = render.index("signedOut = !st.signedIn;"), render.index("return entryForm(st);")
    assert render.index("if (signup) return") < marked < signed_out  # a sign-up under way is left as it is
    assert "tell(true, me.name);" in render[signed_out:]  # signed in: an app's page holding this one is told
