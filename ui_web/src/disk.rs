// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Files of this computer the browser lets the page write back to: the File System Access API,
//! which Chrome and Edge have and Firefox and Safari do not. `web-sys` calls it unstable, so the
//! few calls needed are declared here.

use grind_core::tr;
use std::cell::Cell;

use js_sys::{Array, Object, Promise, Reflect, Uint8Array};
use wasm_bindgen::prelude::wasm_bindgen;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = window, js_name = showOpenFilePicker, catch)]
    async fn show_open(options: &JsValue) -> Result<JsValue, JsValue>;

    #[wasm_bindgen(js_namespace = window, js_name = showSaveFilePicker, catch)]
    async fn show_save(options: &JsValue) -> Result<JsValue, JsValue>;

    /// A `FileSystemFileHandle`.
    #[derive(Clone)]
    type Handle;

    #[wasm_bindgen(method, getter)]
    fn name(this: &Handle) -> String;

    #[wasm_bindgen(method, getter)]
    fn kind(this: &Handle) -> String;

    #[wasm_bindgen(method, js_name = getFile, catch)]
    async fn get_file(this: &Handle) -> Result<JsValue, JsValue>;

    #[wasm_bindgen(method, js_name = createWritable, catch)]
    async fn create_writable(this: &Handle) -> Result<JsValue, JsValue>;

    /// A `FileSystemWritableFileStream`: the file changes when it is closed, whole or not at all.
    type Writable;

    #[wasm_bindgen(method, catch)]
    async fn write(this: &Writable, bytes: &Uint8Array) -> Result<JsValue, JsValue>;

    #[wasm_bindgen(method, catch)]
    async fn close(this: &Writable) -> Result<JsValue, JsValue>;

    #[wasm_bindgen(method, catch)]
    async fn abort(this: &Writable) -> Result<JsValue, JsValue>;
}

/// A file opened or saved, and when it was last written as far as this page knows.
#[derive(Clone)]
pub struct OnDisk {
    handle: Handle,
    modified: Cell<f64>,
}

/// Why something did not happen.
pub enum Failed {
    /// The person closed the browser's dialog.
    Cancelled,
    /// Another program wrote the file since.
    Changed,
    Said(String),
}

impl From<JsValue> for Failed {
    fn from(error: JsValue) -> Self {
        let field = |name: &str| Reflect::get(&error, &name.into()).ok()?.as_string();
        match field("name").as_deref() {
            Some("AbortError") => Failed::Cancelled,
            Some("NotFoundError") => Failed::Said(tr!("it was moved or deleted").to_owned()),
            Some("NotAllowedError" | "SecurityError") => {
                Failed::Said(tr!("the browser was not allowed to write to it").to_owned())
            }
            _ => Failed::Said(
                field("message").unwrap_or_else(|| tr!("the browser refused").to_owned()),
            ),
        }
    }
}

/// Whether this browser can do any of it, in this page.
pub fn available() -> bool {
    web_sys::window().is_some_and(|window| {
        Reflect::get(&window, &"showSaveFilePicker".into()).is_ok_and(|found| found.is_function())
    })
}

/// One kind of file, as the dialogs list them.
pub struct Type {
    pub description: &'static str,
    pub mime: &'static str,
    /// With their dots.
    pub extensions: Vec<&'static str>,
}

fn types(list: &[Type]) -> Array {
    list.iter()
        .map(|kind| {
            let extensions: Array = kind.extensions.iter().map(|e| JsValue::from(*e)).collect();
            let accept = object(&[(kind.mime, extensions.into())]);
            object(&[
                ("description", kind.description.into()),
                ("accept", accept.into()),
            ])
        })
        .collect()
}

fn object(fields: &[(&str, JsValue)]) -> Object {
    let object = Object::new();
    for (key, value) in fields {
        let _ = Reflect::set(&object, &(*key).into(), value);
    }
    object
}

/// The browser's Open dialog.
pub async fn open(kind: Type) -> Result<(OnDisk, web_sys::File), Failed> {
    let options = object(&[("types", types(&[kind]).into())]);
    let picked = Array::from(&show_open(&options).await?).get(0);
    OnDisk::read(picked.unchecked_into()).await
}

/// The browser's Save dialog, which asks by itself before taking the name of a file there is.
pub async fn save_as(name: &str, kinds: &[Type]) -> Result<OnDisk, Failed> {
    let options = object(&[
        ("suggestedName", name.into()),
        ("types", types(kinds).into()),
    ]);
    Ok(OnDisk {
        handle: show_save(&options).await?.unchecked_into(),
        modified: Cell::new(f64::NAN),
    })
}

/// What was dropped, as something that can be written back to. **Asked for during the drop
/// itself**, which is the only time a browser answers.
pub fn dropped(data: &web_sys::DataTransfer) -> Option<Promise> {
    let items = Reflect::get(data, &"items".into()).ok()?;
    let item = Reflect::get_u32(&items, 0).ok()?;
    let ask = Reflect::get(&item, &"getAsFileSystemHandle".into()).ok()?;
    ask.dyn_ref::<js_sys::Function>()?
        .call0(&item)
        .ok()?
        .dyn_into()
        .ok()
}

/// [`dropped`]'s answer, for a file and not a folder.
pub async fn taken(dropped: Promise) -> Option<OnDisk> {
    let handle: Handle = JsFuture::from(dropped).await.ok()?.unchecked_into();
    if handle.is_null() || handle.kind() != "file" {
        return None;
    }
    OnDisk::read(handle).await.ok().map(|(file, _)| file)
}

impl OnDisk {
    async fn read(handle: Handle) -> Result<(Self, web_sys::File), Failed> {
        let file: web_sys::File = handle.get_file().await?.unchecked_into();
        let modified = Cell::new(file.last_modified());
        Ok((OnDisk { handle, modified }, file))
    }

    pub fn name(&self) -> String {
        self.handle.name()
    }

    /// Write the whole file, unless another program did since this page last read or wrote it —
    /// or then too, when `over`.
    pub async fn write(&self, bytes: &[u8], over: bool) -> Result<(), Failed> {
        let known = self.modified.get();
        if !over && !known.is_nan() && self.last_modified().await? != known {
            return Err(Failed::Changed);
        }
        let stream: Writable = self.handle.create_writable().await?.unchecked_into();
        if let Err(error) = stream.write(&Uint8Array::from(bytes)).await {
            let _ = stream.abort().await;
            return Err(error.into());
        }
        stream.close().await?;
        self.modified.set(self.last_modified().await?);
        Ok(())
    }

    async fn last_modified(&self) -> Result<f64, Failed> {
        let file: web_sys::File = self.handle.get_file().await?.unchecked_into();
        Ok(file.last_modified())
    }
}
