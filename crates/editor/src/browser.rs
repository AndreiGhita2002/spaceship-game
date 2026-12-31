//! The editor in a web page: files that are picked and downloaded, and a copy of unsaved work.

use std::{
    cell::{Cell, RefCell},
    path::{Path, PathBuf},
    rc::Rc,
};

use eframe::{
    egui::{Context, DroppedFileHandle},
    wasm_bindgen::{JsCast, JsValue, prelude::Closure},
    web_sys,
};

use crate::{
    app::Editor,
    document::{Document, new_plan},
    files::{Answer, Copy, Files},
    ship_view::Gpu,
};

/// In the storage of the browser, which is shared with the game: they are on the same site.
const KEPT: &str = "floorplan editor: unsaved";
const KEPT_NAME: &str = "floorplan editor: unsaved name";

pub fn start() {
    wasm_bindgen_futures::spawn_local(async {
        if let Err(error) = run().await {
            say(&format!("The editor can't start here: {}", text_of(&error)));
        }
    });
}

async fn run() -> Result<(), JsValue> {
    let document = document()?;
    let canvas = document.get_element_by_id("editor").ok_or("there is no canvas")?;
    let canvas: web_sys::HtmlCanvasElement = canvas.dyn_into()?;
    let files = Page::new()?;
    let mut editor = Editor::new(Document::new(new_plan()), Box::new(files));
    let app: eframe::AppCreator = Box::new(|page| {
        if let Some(state) = &page.wgpu_render_state {
            editor.ship_view.connect(Gpu::of(state));
        }
        Ok(Box::new(editor))
    });
    eframe::WebRunner::new().start(canvas, eframe::WebOptions::default(), app).await?;
    // The notice says that it is loading.
    if let Some(notice) = document.get_element_by_id("notice") {
        notice.remove();
    }
    Ok(())
}

fn document() -> Result<web_sys::Document, JsValue> {
    Ok(window()?.document().ok_or("there is no page")?)
}

fn window() -> Result<web_sys::Window, JsValue> {
    Ok(web_sys::window().ok_or("there is no window")?)
}

fn say(text: &str) {
    if let Some(notice) = document().ok().and_then(|page| page.get_element_by_id("notice")) {
        notice.set_text_content(Some(text));
    }
}

fn text_of(error: &JsValue) -> String {
    let message = error.dyn_ref::<js_sys::Error>().map(|e| String::from(e.message()));
    message.or(error.as_string()).unwrap_or_else(|| format!("{error:?}"))
}

/// It can be missing: some browsers and settings don't allow it.
fn storage() -> Result<web_sys::Storage, String> {
    let storage = window().and_then(|window| window.local_storage());
    storage.map_err(|e| text_of(&e))?.ok_or("it is switched off".into())
}

type Shared = Rc<RefCell<Option<Result<Answer, String>>>>;

struct Page {
    /// Every question has its own, so that late answers to others are ignored.
    answer: Shared,
    unsaved: Rc<Cell<bool>>,
}

impl Page {
    fn new() -> Result<Self, JsValue> {
        let unsaved = Rc::new(Cell::new(false));
        let asks = unsaved.clone();
        let before = Closure::<dyn Fn(web_sys::BeforeUnloadEvent)>::new(
            move |event: web_sys::BeforeUnloadEvent| {
                if asks.get() {
                    // Then the browser asks, with its own words. Older ones need the second line.
                    event.prevent_default();
                    event.set_return_value("There are changes that are not saved.");
                }
            },
        );
        let listener = before.as_ref().unchecked_ref();
        window()?.add_event_listener_with_callback("beforeunload", listener)?;
        // As long as the page.
        before.forget();
        Ok(Self { answer: Rc::default(), unsaved })
    }

    fn wait_for(
        &mut self,
        ctx: &Context,
        file: impl Future<Output = Option<(PathBuf, Result<Vec<u8>, String>)>> + 'static,
    ) {
        self.answer = Rc::default();
        let (answer, ctx) = (self.answer.clone(), ctx.clone());
        wasm_bindgen_futures::spawn_local(async move {
            let read = match file.await {
                None => Ok(Answer::Nothing),
                Some((name, bytes)) => bytes
                    .and_then(|bytes| {
                        String::from_utf8(bytes).map_err(|_| "it isn't a text file".into())
                    })
                    .map_err(|e| format!("Could not open {}: {e}", name.display()))
                    .map(|text| Answer::Open(name, text)),
            };
            *answer.borrow_mut() = Some(read);
            ctx.request_repaint();
        });
    }
}

impl Files for Page {
    fn choose(&mut self, ctx: &Context, _: Option<&Path>) {
        let dialog = rfd::AsyncFileDialog::new().add_filter("Floorplan", &["json"]);
        let dialog = dialog.set_title("Open a floorplan").pick_file();
        self.wait_for(ctx, async {
            let file = dialog.await?;
            Some((file.file_name().into(), Ok(file.read().await)))
        });
    }

    /// Browsers decide that themselves.
    fn choose_place(&mut self, ctx: &Context, suggested: &Path) {
        ctx.request_repaint();
        self.answer = Rc::new(RefCell::new(Some(Ok(Answer::SaveTo(suggested.into())))));
    }

    fn read_dropped(&mut self, ctx: &Context, file: DroppedFileHandle) {
        self.wait_for(ctx, async move {
            let bytes = file.bytes_async().await;
            Some((file.path().into(), bytes))
        });
    }

    fn answer(&mut self) -> Option<Result<Answer, String>> {
        self.answer.borrow_mut().take()
    }

    fn forget(&mut self) {
        self.answer = Rc::default();
    }

    /// Pages can't look into folders. Downloads never replace anything.
    fn read(&self, _: &Path) -> Result<Option<Vec<u8>>, String> {
        Ok(None)
    }

    fn write(&mut self, path: &Path, text: &str) -> Result<(), String> {
        download(&path.to_string_lossy(), text).map_err(|e| text_of(&e))
    }

    fn downloads(&self) -> bool {
        true
    }

    fn set_unsaved(&mut self, unsaved: bool) {
        self.unsaved.set(unsaved);
    }

    fn keep(&mut self, copy: Option<&Copy>) -> Result<(), String> {
        let storage = storage()?;
        let set = |key, value: Option<&str>| {
            let done = match value {
                Some(value) => storage.set_item(key, value),
                None => storage.remove_item(key),
            };
            done.map_err(|e| text_of(&e))
        };
        set(KEPT, copy.map(|copy| &*copy.text))?;
        set(KEPT_NAME, copy.and_then(|copy| copy.name.as_deref()))
    }

    fn kept(&self) -> Result<Option<Copy>, String> {
        let storage = storage()?;
        let get = |key| storage.get_item(key).map_err(|e| text_of(&e));
        let name = get(KEPT_NAME)?;
        Ok(get(KEPT)?.map(|text| Copy { name, text }))
    }
}

/// Clicks on a link to it that nobody sees.
fn download(name: &str, text: &str) -> Result<(), JsValue> {
    let parts = js_sys::Array::of1(&text.into());
    let options = web_sys::BlobPropertyBag::new();
    options.set_type("application/json");
    let blob = web_sys::Blob::new_with_str_sequence_and_options(&parts, &options)?;
    let url = web_sys::Url::create_object_url_with_blob(&blob)?;
    let link: web_sys::HtmlAnchorElement = document()?.create_element("a")?.dyn_into()?;
    link.set_href(&url);
    link.set_download(name);
    link.click();
    // Not at once, as some browsers only start reading it later.
    let done = Closure::once_into_js(move || _ = web_sys::Url::revoke_object_url(&url));
    window()?
        .set_timeout_with_callback_and_timeout_and_arguments_0(done.unchecked_ref(), 60_000)?;
    Ok(())
}
