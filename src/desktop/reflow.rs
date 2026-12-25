use super::surface::{Entry, Event, Matches, Resolved, Target};
use gtk::{gio, glib, prelude::*};
use readero::{
    document::*,
    passage::{Capture, Quotation},
    resource::{self, Publication},
};
use serde::{Deserialize, Serialize};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::{cell::Cell, rc::Rc};
use webkit6::{self as webkit, prelude::*};

pub const WORLD: &str = "readero-private-v1";
#[cfg(feature = "smoke")]
thread_local! {
    static FAIL_NEXT_START: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static START_DELAY_MS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

#[cfg(feature = "smoke")]
pub fn fail_next_start() {
    FAIL_NEXT_START.set(true);
}

#[cfg(feature = "smoke")]
pub fn delay_next_start(milliseconds: u64) {
    START_DELAY_MS.set(milliseconds);
}
/// Applies to the reader and to every chapter it frames, on top of the policy
/// each chapter carries. Publisher styles, pictures and fonts arrive as blobs.
const POLICY: &str = "default-src 'none'; script-src readero:; style-src 'unsafe-inline' blob: readero:; img-src blob: data: readero:; font-src blob: data: readero:; connect-src readero:; frame-src 'self' blob:; object-src 'none'; base-uri 'none'; form-action 'none'";

/// What the page is asked; `Surface.command` in `surface.js` answers.
#[derive(Serialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum Command<'a> {
    Next,
    Previous,
    Settings {
        settings: &'a Settings,
    },
    Goto {
        locator: &'a Locator,
    },
    Href {
        href: &'a str,
    },
    Passage {
        locator: &'a Locator,
        passage: &'a Quotation,
    },
    Search {
        query: &'a str,
    },
    /// Reports the reading position again.
    Snapshot,
    Escape,
    Dispose,
}

/// What the page says. `Ready` ends opening; `Error` means that opening
/// failed, and is never sent afterwards.
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum Message {
    Selection {
        /// The number `readeroCaptureSelection` wants to hear back.
        serial: u64,
        available: bool,
    },
    Ready {
        title: String,
        toc: Vec<TocItem>,
        locator: Option<Locator>,
        total: usize,
    },
    Location {
        locator: Locator,
        section: usize,
        total: usize,
    },
    Search {
        query: String,
        items: Vec<SearchItem>,
        complete: bool,
    },
    Jump {
        locator: Option<Locator>,
    },
    External {
        href: String,
    },
    Related {
        href: String,
    },
    Error {
        message: String,
    },
    Notice {
        message: String,
    },
    Escape {
        handled: bool,
    },
}

#[derive(Deserialize)]
struct TocItem {
    label: String,
    href: String,
    #[serde(default)]
    depth: u32,
}

#[derive(Deserialize)]
struct SearchItem {
    label: String,
    locator: Locator,
}

/// `search.js` stops at this many matches.
const MAX_MATCHES: usize = 500;

impl Message {
    /// What this means to the shell, or nothing.
    fn event(self) -> Option<Event> {
        Some(match self {
            Self::Selection { available, .. } => Event::Selection { available },
            Self::Ready {
                title,
                toc,
                locator,
                total,
            } => Event::Ready {
                title,
                contents: toc
                    .into_iter()
                    .map(|item| Entry {
                        label: item.label,
                        depth: item.depth,
                        target: Target::Href(item.href),
                    })
                    .collect(),
                position: locator.map(|locator| {
                    let section = match &locator.anchor {
                        Anchor::Reflow { section, .. } => section + 1,
                        Anchor::Pdf { .. } => 1,
                    };
                    let label = position_label(&locator, section, total);
                    (locator, label)
                }),
            },
            Self::Location {
                locator,
                section,
                total,
            } => Event::Location {
                label: position_label(&locator, section, total),
                locator,
            },
            Self::Search {
                query,
                items,
                complete,
            } => Event::Matches(Matches {
                query,
                total: (items.len() < MAX_MATCHES).then_some(items.len()),
                items: items
                    .into_iter()
                    .map(|item| Entry {
                        label: item.label,
                        depth: 0,
                        target: Target::Place(item.locator),
                    })
                    .collect(),
                complete,
            }),
            Self::Jump { locator } => Event::Jump { from: locator },
            Self::External { href } => Event::External { href },
            Self::Related { href } => Event::Related { href },
            Self::Error { message } => Event::Failed { message },
            Self::Notice { message } => Event::Notice { message },
            Self::Escape { handled: true } => return None,
            Self::Escape { handled: false } => Event::Escape,
        })
    }
}

fn position_label(locator: &Locator, section: usize, total: usize) -> String {
    if total == 1
        && let Anchor::Reflow { fraction, .. } = locator.anchor
    {
        format!("{:.0}% read", fraction.clamp(0.0, 1.0) * 100.0)
    } else {
        format!("Section {section} of {total}")
    }
}

/// How the page answers a request to find a passage.
#[derive(Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
enum ResolveReply {
    Resolved(Box<Found>),
    Unresolved,
}

#[derive(Deserialize)]
struct Found {
    #[serde(flatten)]
    capture: Capture,
    recovered: bool,
}

#[derive(Serialize)]
struct Config<'a> {
    revision: &'a str,
    host: &'a str,
    settings: &'a Settings,
    locator: &'a Option<Locator>,
    format: Format,
    title: &'a str,
    changed: bool,
}

pub struct Reflow {
    pub view: webkit::WebView,
    alive: Arc<AtomicBool>,
    selection: Rc<Selection>,
}

/// The selection the page reported last.
#[derive(Default)]
struct Selection {
    serial: Cell<u64>,
    available: Cell<bool>,
}
impl Reflow {
    pub fn new(
        publication: Publication,
        record: &DocumentRecord,
        changed: bool,
        on_event: impl Fn(Event) + 'static,
    ) -> Self {
        let host = format!("document-{}", uuid::Uuid::new_v4());
        let config = serde_json::to_string(&Config {
            revision: &record.revision,
            host: &host,
            settings: &record.settings,
            locator: &record.locator,
            format: record.format,
            title: &record.title,
            changed,
        })
        .expect("serializable reading configuration");
        let publication = Arc::new(Mutex::new(publication));
        let alive = Arc::new(AtomicBool::new(true));
        let context = webkit::WebContext::new();
        context.set_cache_model(webkit::CacheModel::DocumentViewer);
        if let Some(security) = context.security_manager() {
            // This is a capability-scoped resource service, not a file URL.
            // WebKit's file-like classification prevents blob chapter loading.
            security.register_uri_scheme_as_secure("readero");
            security.register_uri_scheme_as_cors_enabled("readero");
        }
        let live = Arc::clone(&alive);
        context.register_uri_scheme("readero", move |request| {
            let Some(uri) = request.uri() else {
                return;
            };
            let Ok(url) = url::Url::parse(&uri) else {
                return;
            };
            let path = url.path().trim_start_matches('/').to_owned();
            #[cfg(feature = "smoke")]
            eprintln!("READERO_RESOURCE {} {}", url.host_str().unwrap_or(""), path);
            if url.host_str() == Some("app") {
                if let Some(data) = asset(&path) {
                    finish(request, data.as_bytes().to_vec(), resource::mime(&path));
                } else {
                    missing(request);
                }
                return;
            }
            if url.host_str() != Some(host.as_str()) || !live.load(Ordering::Relaxed) {
                missing(request);
                return;
            }
            let request = request.clone();
            let publication = Arc::clone(&publication);
            let live = Arc::clone(&live);
            glib::MainContext::default().spawn_local(async move {
                let mime = resource::mime(&path);
                let result = gio::spawn_blocking(move || {
                    if !live.load(Ordering::Relaxed) {
                        return Err(Error::Invalid("Document closed.".into()));
                    }
                    publication
                        .lock()
                        .map_err(|_| Error::Invalid("Document resources stopped.".into()))?
                        .read(&path)
                })
                .await;
                match result {
                    Ok(Ok(bytes)) => finish(&request, bytes, mime),
                    _ => missing(&request),
                }
            });
        });
        let manager = webkit::UserContentManager::new();
        let selection = Rc::new(Selection::default());
        let reported = Rc::clone(&selection);
        let on_event: Rc<dyn Fn(Event)> = Rc::new(on_event);
        let on_menu = Rc::clone(&on_event);
        manager.connect_script_message_received(Some("readero"), move |_, value| {
            let text = value.to_str();
            if text.len() > 2 * 1024 * 1024 {
                return;
            }
            let Ok(message) = serde_json::from_str::<Message>(&text) else {
                return;
            };
            if let Message::Selection { serial, available } = message {
                reported.serial.set(serial);
                reported.available.set(available);
            }
            if let Some(event) = message.event() {
                on_event(event);
            }
        });
        manager.register_script_message_handler("readero", Some(WORLD));
        let boot = format!(
            "import('readero://app/reader.js').then(m => m.start({config}, value => window.webkit.messageHandlers.readero.postMessage(value))).catch(e => window.webkit.messageHandlers.readero.postMessage(JSON.stringify({{type:'error',message:e.message}})));"
        );
        #[cfg(feature = "smoke")]
        let boot = if FAIL_NEXT_START.replace(false) {
            "window.webkit.messageHandlers.readero.postMessage(JSON.stringify({type:'error',message:'Injected renderer startup failure'}));".into()
        } else {
            boot
        };
        #[cfg(feature = "smoke")]
        let boot = match START_DELAY_MS.replace(0) {
            0 => boot,
            delay => format!("setTimeout(() => {{ {boot} }}, {delay});"),
        };
        manager.add_script(&webkit::UserScript::for_world(
            &boot,
            webkit::UserContentInjectedFrames::TopFrame,
            webkit::UserScriptInjectionTime::End,
            WORLD,
            &["readero://app/*"],
            &[],
        ));
        let settings = webkit::Settings::new();
        #[cfg(feature = "smoke")]
        settings.set_enable_write_console_messages_to_stdout(true);
        settings.set_enable_javascript_markup(false);
        settings.set_enable_html5_database(false);
        settings.set_enable_html5_local_storage(false);
        settings.set_allow_file_access_from_file_urls(false);
        settings.set_allow_universal_access_from_file_urls(false);
        settings.set_javascript_can_open_windows_automatically(false);
        settings.set_enable_caret_browsing(true);
        settings.set_enable_developer_extras(cfg!(debug_assertions));
        let session = webkit::NetworkSession::new_ephemeral();
        let view = webkit::WebView::builder()
            .web_context(&context)
            .network_session(&session)
            .user_content_manager(&manager)
            .settings(&settings)
            .default_content_security_policy(POLICY)
            .hexpand(true)
            .vexpand(true)
            .build();
        view.connect_decide_policy(|_, decision, kind| {
            if matches!(
                kind,
                webkit::PolicyDecisionType::NavigationAction
                    | webkit::PolicyDecisionType::NewWindowAction
            ) && let Some(nav) = decision.downcast_ref::<webkit::NavigationPolicyDecision>()
            {
                let uri = nav
                    .navigation_action()
                    .and_then(|mut action| action.request())
                    .and_then(|request| request.uri());
                #[cfg(feature = "smoke")]
                eprintln!("READERO_NAV {:?}", uri);
                if !uri.as_deref().is_some_and(|uri| {
                    uri == "readero://app/reader.html"
                        || uri == "about:blank"
                        || uri.starts_with("blob:readero://app/")
                }) {
                    decision.ignore();
                    return true;
                }
            }
            false
        });
        view.connect_permission_request(|_, request| {
            request.deny();
            true
        });
        let selected = Rc::clone(&selection);
        view.connect_context_menu(move |_, menu, _| {
            // WebKit offers what a browser does. Reloading would end the reader.
            for item in menu.items() {
                if !matches!(
                    item.stock_action(),
                    webkit::ContextMenuAction::Copy
                        | webkit::ContextMenuAction::CopyImageToClipboard
                        | webkit::ContextMenuAction::InspectElement
                ) {
                    menu.remove(&item);
                }
            }
            let save = gio::SimpleAction::new("save-selection", None);
            save.set_enabled(selected.available.get());
            let on_event = Rc::clone(&on_menu);
            save.connect_activate(move |_, _| on_event(Event::Capture));
            menu.append(&webkit::ContextMenuItem::from_gaction(
                &save,
                "Save selected passage",
                None,
            ));
            false
        });
        view.load_uri("readero://app/reader.html");
        Self {
            view,
            alive,
            selection,
        }
    }

    pub fn apply(&self, settings: &Settings) {
        self.command(&Command::Settings { settings });
    }

    pub fn turn(&self, next: bool) {
        self.command(if next {
            &Command::Next
        } else {
            &Command::Previous
        });
    }

    pub fn goto(&self, target: &Target) {
        match target {
            Target::Place(locator) => self.command(&Command::Goto { locator }),
            Target::Href(href) => self.command(&Command::Href { href }),
            // This reader lists places and addresses only.
            Target::Entry(_) | Target::Match(_) => {}
        }
    }

    pub fn search(&self, query: &str) {
        self.command(&Command::Search { query });
    }

    pub fn escape(&self) {
        self.command(&Command::Escape);
    }

    pub fn report(&self) {
        self.command(&Command::Snapshot);
    }

    pub fn toggle_caret(&self) -> bool {
        let Some(settings) = webkit::prelude::WebViewExt::settings(&self.view) else {
            return false;
        };
        let enabled = !settings.enables_caret_browsing();
        settings.set_enable_caret_browsing(enabled);
        enabled
    }

    fn command(&self, command: &Command) {
        let command = serde_json::to_string(&command).expect("serializable command");
        let script = format!("globalThis.readeroCommand?.({command});");
        self.view
            .evaluate_javascript(&script, Some(WORLD), None, gio::Cancellable::NONE, |_| {});
    }

    pub fn capture_selection(&self) -> impl Future<Output = Result<Capture>> + 'static {
        self.request(
            "readeroCaptureSelection",
            serde_json::json!(self.selection.serial.get()),
        )
    }

    pub fn resolve_passage(
        &self,
        saved: &Quotation,
    ) -> impl Future<Output = Result<Option<Resolved>>> + 'static {
        let reply = self.request("readeroResolvePassage", serde_json::json!(saved));
        async move {
            Ok(match reply.await? {
                ResolveReply::Resolved(found) => Some(Resolved {
                    capture: found.capture,
                    recovered: found.recovered,
                    regions: None,
                }),
                ResolveReply::Unresolved => None,
            })
        }
    }

    /// The page lets go of its own marks when the reader moves on.
    pub fn clear_passage(&self) {
        self.selection.available.set(false);
    }

    pub fn show_passage(&self, passage: &Capture) {
        self.command(&Command::Passage {
            locator: &passage.locator,
            passage: &passage.quotation,
        });
    }

    fn request<T: serde::de::DeserializeOwned + 'static>(
        &self,
        function: &str,
        argument: serde_json::Value,
    ) -> impl Future<Output = Result<T>> + 'static {
        let script = format!("return JSON.stringify(await globalThis.{function}({argument}));");
        let pending =
            self.view
                .call_async_javascript_function_future(&script, None, Some(WORLD), None);
        async move {
            let value = glib::future_with_timeout(std::time::Duration::from_secs(5), pending).await
                .map_err(|_| Error::Invalid("The reading view did not finish capturing or resolving the passage. Try again.".into()))?
                .map_err(|error| Error::Invalid(error.to_string()))?;
            let text = value.to_str();
            if text.len() > 2 * 1024 * 1024 {
                return Err(Error::Invalid("Select a shorter passage.".into()));
            }
            Ok(serde_json::from_str(&text)?)
        }
    }

    pub fn checkpoint(&self) -> impl Future<Output = Result<Option<Locator>>> + 'static {
        let pending = self.view.call_async_javascript_function_future(
            "return JSON.stringify(await globalThis.readeroCheckpoint());",
            None,
            Some(WORLD),
            None,
        );
        async move {
            let result = glib::future_with_timeout(std::time::Duration::from_secs(3), pending)
                .await
                .map_err(|_| {
                    Error::Invalid("The reading view did not finish saving its position.".into())
                })?
                .map_err(|error| Error::Invalid(error.to_string()))?;
            let locator: Option<Locator> = serde_json::from_str(&result.to_str())?;
            if let Some(locator) = &locator {
                locator.validate()?;
            }
            Ok(locator)
        }
    }
    pub fn close(&self) {
        self.alive.store(false, Ordering::Relaxed);
        if let Some(manager) = self.view.user_content_manager() {
            manager.unregister_script_message_handler("readero", Some(WORLD));
        }
        self.command(&Command::Dispose);
        self.view.stop_loading();
    }
}
fn finish(request: &webkit::URISchemeRequest, bytes: Vec<u8>, mime: &str) {
    let length = bytes.len() as i64;
    let stream = gio::MemoryInputStream::from_bytes(&glib::Bytes::from_owned(bytes));
    let response = webkit::URISchemeResponse::new(&stream, length);
    response.set_content_type(mime);
    let headers = webkit::soup::MessageHeaders::new(webkit::soup::MessageHeadersType::Response);
    headers.append("Access-Control-Allow-Origin", "readero://app");
    headers.append("Cache-Control", "no-store");
    response.set_http_headers(headers);
    request.finish_with_response(&response);
}
fn missing(request: &webkit::URISchemeRequest) {
    let stream = gio::MemoryInputStream::from_bytes(&glib::Bytes::from_static(b""));
    let response = webkit::URISchemeResponse::new(&stream, 0);
    response.set_status(404, Some("Resource unavailable"));
    let headers = webkit::soup::MessageHeaders::new(webkit::soup::MessageHeadersType::Response);
    headers.append("Access-Control-Allow-Origin", "readero://app");
    response.set_http_headers(headers);
    request.finish_with_response(&response);
}
fn asset(path: &str) -> Option<&'static str> {
    match path {
        "reader.html" => Some(include_str!("../../assets/reader.html")),
        "reader.css" => Some(include_str!("../../assets/reader.css")),
        "reader.js" => Some(include_str!("../../assets/reader.js")),
        "publication.js" => Some(include_str!("../../assets/publication.js")),
        "styles.js" => Some(include_str!("../../assets/styles.js")),
        "surface.js" => Some(include_str!("../../assets/surface.js")),
        "paged.js" => Some(include_str!("../../assets/paged.js")),
        "timing.js" => Some(include_str!("../../assets/timing.js")),
        "search.js" => Some(include_str!("../../assets/search.js")),
        "anchors.js" => Some(include_str!("../../assets/anchors.js")),
        "passages.js" => Some(include_str!("../../assets/passages.js")),
        "interaction.js" => Some(include_str!("../../assets/interaction.js")),
        "continuous.js" => Some(include_str!("../../assets/continuous.js")),
        "foliate/epub.js" => Some(include_str!("../../assets/foliate/epub.js")),
        "foliate/epubcfi.js" => Some(include_str!("../../assets/foliate/epubcfi.js")),
        "foliate/paginator.js" => Some(include_str!("../../assets/foliate/paginator.js")),
        _ => None,
    }
}
