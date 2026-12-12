//! The signed-in browser user's layout in Login's preference store. A page with
//! no Login session uses its local selection until it is closed.

use xiu_term::layout::Layout;

const PAIR_NAME: &str = "xiu-keyboard-layout";
const SESSION_ONLY: &str = "Layout applies to this session. Sign in to Login to keep your layout.";
const UNAVAILABLE: &str =
    "Layout applies to this session. The Login preference store is unavailable.";

/// The Login API returns the pair's metadata on GET and PUT. Its own 404
/// identifies a missing pair; a web server's generic 404 does not.
fn existing_pair(
    status: u16,
    name: Option<&str>,
    kind: Option<&str>,
    error: Option<&str>,
) -> Result<bool, &'static str> {
    match status {
        401 | 403 => Err(SESSION_ONLY),
        404 if error == Some("no such pair") => Ok(false),
        200 if name == Some(PAIR_NAME) && kind == Some("preference") => Ok(true),
        200 if name == Some(PAIR_NAME) && kind.is_some() => {
            Err("Layout applies to this session. The Login pair has a different kind.")
        }
        _ => Err(UNAVAILABLE),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsEvent {
    Loaded(Layout),
    Notice(&'static str),
}

#[derive(Default)]
enum Store {
    #[default]
    Loading,
    Ready,
    Unavailable,
}

#[derive(Default)]
struct Preferences {
    store: Store,
    pending: Option<Layout>,
    writing: bool,
    event: Option<SettingsEvent>,
}

impl Preferences {
    fn loaded(&mut self, reply: Result<Option<Layout>, &'static str>) {
        match reply {
            Ok(layout) => {
                self.store = Store::Ready;
                if self.pending.is_none() {
                    self.event = layout.map(SettingsEvent::Loaded);
                }
            }
            Err(reason) => {
                self.store = Store::Unavailable;
                if self.pending.take().is_some() {
                    self.event = Some(SettingsEvent::Notice(reason));
                }
            }
        }
    }

    /// Return true when this new user action should retry a previous failed GET.
    fn select(&mut self, layout: Layout) -> bool {
        // Supersede any initial GET that has not yet been applied to the page.
        self.event = None;
        self.pending = Some(layout);
        if matches!(self.store, Store::Unavailable) {
            self.store = Store::Loading;
            return true;
        }
        false
    }

    fn next_write(&mut self) -> Option<Layout> {
        if self.writing || !matches!(self.store, Store::Ready) {
            return None;
        }
        let next = self.pending.take()?;
        self.writing = true;
        Some(next)
    }

    fn finished(&mut self, result: Result<(), &'static str>) {
        self.writing = false;
        if self.pending.is_none()
            && let Err(reason) = result
        {
            self.event = Some(SettingsEvent::Notice(reason));
        }
    }
}

#[cfg(target_arch = "wasm32")]
pub use browser::WebKeyboardSettings;

#[cfg(target_arch = "wasm32")]
mod browser {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::Arc;

    use js_sys::{JSON, Reflect};
    use wasm_bindgen::{JsCast, JsValue};
    use wasm_bindgen_futures::{JsFuture, spawn_local};
    use web_sys::{
        Headers, RequestCredentials, RequestInit, RequestMode, RequestRedirect, Response,
    };
    use winit::window::Window;

    use super::{Layout, Preferences, SESSION_ONLY, SettingsEvent, UNAVAILABLE, existing_pair};

    // Relative to /xiu/ (or /login/xiu/ in an app that hosts Login).
    const PAIR: &str = "../api/pairs/xiu-keyboard-layout";
    const FAILED: &str = "Layout applies to this session. Login could not save the preference.";

    #[derive(Default, Clone)]
    pub struct WebKeyboardSettings(Rc<RefCell<Preferences>>);

    impl WebKeyboardSettings {
        pub fn open(&self, window: &Arc<Window>) {
            let settings = self.clone();
            let window = Arc::clone(window);
            spawn_local(async move {
                let loaded = read().await;
                settings.0.borrow_mut().loaded(loaded);
                settings.write_pending(&window);
                window.request_redraw();
            });
        }

        pub fn save(&self, layout: Layout, window: &Arc<Window>) {
            if self.0.borrow_mut().select(layout) {
                self.open(window);
            } else {
                self.write_pending(window);
            }
            window.request_redraw();
        }

        pub fn take_event(&self) -> Option<SettingsEvent> {
            self.0.borrow_mut().event.take()
        }

        fn write_pending(&self, window: &Arc<Window>) {
            let Some(mut layout) = self.0.borrow_mut().next_write() else {
                return;
            };
            let prefs = self.0.clone();
            let window = Arc::clone(window);
            spawn_local(async move {
                loop {
                    let result = write(layout).await;
                    let mut state = prefs.borrow_mut();
                    state.finished(result);
                    let Some(next) = state.next_write() else {
                        break;
                    };
                    layout = next;
                }
                window.request_redraw();
            });
        }
    }

    async fn request(body: Option<&str>) -> Result<Response, JsValue> {
        let options = RequestInit::new();
        options.set_mode(RequestMode::SameOrigin);
        options.set_credentials(RequestCredentials::SameOrigin);
        options.set_redirect(RequestRedirect::Error);
        if let Some(body) = body {
            options.set_method("PUT");
            let headers = Headers::new()?;
            headers.set("Content-Type", "application/json")?;
            options.set_headers_headers(&headers);
            options.set_body(&JsValue::from_str(body));
        }
        let window = web_sys::window().ok_or(JsValue::NULL)?;
        JsFuture::from(window.fetch_with_str_and_init(PAIR, &options))
            .await?
            .dyn_into()
    }

    fn field(obj: &JsValue, key: &str) -> Option<String> {
        Reflect::get(obj, &JsValue::from_str(key)).ok()?.as_string()
    }

    async fn pair_data(response: Response) -> Result<Option<JsValue>, &'static str> {
        let status = response.status();
        let data = if matches!(status, 200 | 404) {
            JsFuture::from(response.json().map_err(|_| UNAVAILABLE)?)
                .await
                .map_err(|_| UNAVAILABLE)?
        } else {
            JsValue::NULL
        };
        let exists = existing_pair(
            status,
            field(&data, "name").as_deref(),
            field(&data, "kind").as_deref(),
            field(&data, "error").as_deref(),
        )?;
        Ok(exists.then_some(data))
    }

    async fn read() -> Result<Option<Layout>, &'static str> {
        let response = request(None).await.map_err(|_| UNAVAILABLE)?;
        let Some(data) = pair_data(response).await? else {
            return Ok(None);
        };
        // Login's encode_setting keeps the value as nested, compact JSON.
        Ok(field(&data, "value")
            .and_then(|json| JSON::parse(&json).ok()?.as_string())
            .and_then(|name| Layout::parse(&name)))
    }

    async fn write(layout: Layout) -> Result<(), &'static str> {
        // Layout::name is a fixed ASCII slug. The encoded setting is itself a JSON string.
        let body = format!(
            r#"{{"value":"\"{}\"","kind":"preference","label":"Xiu keyboard layout"}}"#,
            layout.name()
        );
        let response = request(Some(&body)).await.map_err(|_| FAILED)?;
        match pair_data(response).await {
            Ok(Some(_)) => Ok(()),
            Err(SESSION_ONLY) => Err(SESSION_ONLY),
            _ => Err(FAILED),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_local_choice_supersedes_a_late_read_on_either_side_of_redraw() {
        let mut prefs = Preferences::default();
        prefs.select(Layout::French);
        assert_eq!(prefs.next_write(), None);
        prefs.loaded(Ok(Some(Layout::Dvorak)));
        assert_eq!(prefs.event, None);
        assert_eq!(prefs.next_write(), Some(Layout::French));
        let mut prefs = Preferences::default();
        prefs.loaded(Ok(Some(Layout::German)));
        assert_eq!(prefs.event, Some(SettingsEvent::Loaded(Layout::German)));
        prefs.select(Layout::System);
        assert_eq!(prefs.event, None);
        assert_eq!(prefs.next_write(), Some(Layout::System));
    }

    #[test]
    fn only_one_save_is_in_flight_and_the_last_choice_wins() {
        let mut prefs = Preferences::default();
        prefs.loaded(Ok(None));
        prefs.select(Layout::French);
        assert_eq!(prefs.next_write(), Some(Layout::French));
        prefs.select(Layout::Dvorak);
        prefs.select(Layout::Uk);
        assert_eq!(prefs.next_write(), None);
        prefs.finished(Err("offline"));
        assert_eq!(prefs.next_write(), Some(Layout::Uk));
        assert_eq!(prefs.event, None);
        prefs.finished(Err("offline"));
        assert_eq!(prefs.event, Some(SettingsEvent::Notice("offline")));
        prefs.select(Layout::Us);
        assert_eq!(prefs.next_write(), Some(Layout::Us));
    }

    #[test]
    fn signing_in_after_a_failed_get_retries_only_on_an_explicit_selection() {
        let mut prefs = Preferences::default();
        prefs.select(Layout::Us);
        prefs.loaded(Err("session only"));
        assert_eq!(prefs.next_write(), None);
        assert_eq!(
            prefs.event.take(),
            Some(SettingsEvent::Notice("session only"))
        );
        assert!(prefs.select(Layout::Uk));
        assert!(!prefs.select(Layout::German));
        assert_eq!(prefs.next_write(), None);
        assert_eq!(prefs.event, None);
        prefs.loaded(Ok(None));
        assert_eq!(prefs.next_write(), Some(Layout::German));
    }

    #[test]
    fn only_login_pair_metadata_or_its_own_missing_pair_response_is_accepted() {
        assert_eq!(
            existing_pair(404, None, None, Some("no such pair")),
            Ok(false)
        );
        assert_eq!(existing_pair(404, None, None, None), Err(UNAVAILABLE));
        assert_eq!(
            existing_pair(404, None, None, Some("not found")),
            Err(UNAVAILABLE)
        );
        assert_eq!(
            existing_pair(200, Some(PAIR_NAME), Some("preference"), None),
            Ok(true)
        );
        assert!(existing_pair(200, Some(PAIR_NAME), Some("key"), None).is_err());
        assert!(existing_pair(200, Some("other"), Some("preference"), None).is_err());
        assert!(existing_pair(200, None, None, None).is_err());
        assert_eq!(existing_pair(401, None, None, None), Err(SESSION_ONLY));
    }
}
