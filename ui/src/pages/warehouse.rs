//! Warehouse mode: a full-screen page for handheld scanners and phones.
//! Large buttons, one scan field (keyboard-wedge scanners type the code and
//! press Enter) and, where the browser has a barcode detector, the camera.
//! What a code is comes from the engine (`Database::scan`); every step is a
//! `Command::Warehouse` (see `jerp_core::scanning`), checked like any other
//! command. Works online only: each scan is confirmed by the company data.

use std::cell::RefCell;
use std::cmp::Ordering;

use jerp_core::{
    code128, serials, Command, CountStatus, Database, Delivery, EntityKind, Id, Module, OrderStatus, Outcome, Package, PackedItem, PickLine,
    PickList, PickedLine, PoStatus, Product, ProductKind, PurchaseOrder, PutAwayReason, Receipt, ReturnDisposition, ReturnOrder,
    ReturnStatus, ScanContext, ScanHit, ScanWant, ShipStatus, StockCount, Tracking, Transfer, TransferLine, TransferStatus, Warehouse,
    WarehouseAction, QUARANTINE_BIN,
};
use js_sys::{Array, Function, Promise, Reflect};
use leptos::prelude::*;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;

use crate::api;
use crate::fmt;
use crate::icons::Icon;
use crate::state::{use_app, AppState, Page};

/// The warehouse this device works in (remembered by the browser).
const WH_KEY: &str = "jerp.wh.warehouse";
/// Beep and vibrate on each scan ("off" when turned off).
const SOUND_KEY: &str = "jerp.wh.sound";

// ───────────────────────────── the page ─────────────────────────────

#[derive(Clone, Copy, PartialEq, Eq)]
enum Flow {
    Receive,
    PutAway,
    Pick,
    Pack,
    Ship,
    Transfer,
    Count,
    Returns,
}

const FLOWS: [Flow; 8] = [Flow::Receive, Flow::PutAway, Flow::Pick, Flow::Pack, Flow::Ship, Flow::Transfer, Flow::Count, Flow::Returns];

impl Flow {
    fn title(self) -> &'static str {
        match self {
            Flow::Receive => "Receive",
            Flow::PutAway => "Put away",
            Flow::Pick => "Pick",
            Flow::Pack => "Pack",
            Flow::Ship => "Ship",
            Flow::Transfer => "Transfer",
            Flow::Count => "Count",
            Flow::Returns => "Returns",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Flow::Receive => "download",
            Flow::PutAway => "layers",
            Flow::Pick => "list",
            Flow::Pack => "box",
            Flow::Ship => "truck",
            Flow::Transfer => "arrows",
            Flow::Count => "check-square",
            Flow::Returns => "rotate",
        }
    }

    fn hint(self) -> &'static str {
        match self {
            Flow::Receive => "Goods of a purchase order",
            Flow::PutAway => "Move goods into bins",
            Flow::Pick => "Pick list for sales orders",
            Flow::Pack => "Packages and labels",
            Flow::Ship => "Carrier and tracking",
            Flow::Transfer => "To another warehouse",
            Flow::Count => "Cycle count a bin",
            Flow::Returns => "Inspect customer returns",
        }
    }

    fn module(self) -> Module {
        if self == Flow::Receive {
            Module::Purchasing
        } else {
            Module::Inventory
        }
    }
}

/// What every step of warehouse mode shares: the warehouse, the big message
/// of the last scan, sound and the camera.
#[derive(Clone, Copy)]
struct Floor {
    st: AppState,
    wh: RwSignal<Option<Id>>,
    note: RwSignal<Option<(bool, String)>>,
    sound: RwSignal<bool>,
    camera: RwSignal<bool>,
}

impl Floor {
    /// Show the outcome of a scan large, beep (and vibrate), and get ready
    /// for the next scan.
    fn say(self, ok: bool, text: impl Into<String>) {
        self.note.set(Some((ok, text.into())));
        if self.sound.try_get_untracked().unwrap_or(false) {
            feedback(ok);
        }
        focus_scan();
    }

    fn warehouse(self) -> Option<Id> {
        self.wh.try_get_untracked().flatten()
    }

    fn read<T>(self, f: impl FnOnce(&Database) -> T) -> T {
        self.st.db.with_untracked(f)
    }

    fn scan(self, code: &str, want: ScanWant, product_id: Option<Id>) -> ScanHit {
        let ctx = ScanContext { want, warehouse_id: self.warehouse(), product_id };
        self.read(|d| d.scan(code, &ctx))
    }

    fn run(self, cmd: Command, then: impl FnOnce(Outcome) + 'static) {
        self.st.run_or(
            cmd,
            move |o| {
                self.say(true, o.message.clone());
                then(o)
            },
            move |e| self.say(false, e),
        );
    }

    fn act(self, action: WarehouseAction, then: impl FnOnce(Outcome) + 'static) {
        self.run(Command::Warehouse { action }, then)
    }
}

#[component]
pub fn WarehouseMode() -> impl IntoView {
    let st = use_app();
    let (first, saved) = st.db.with_untracked(|d| {
        let saved = api::store_get(WH_KEY).and_then(|s| s.parse::<Id>().ok()).filter(|id| d.get::<Warehouse>(*id).is_some());
        (d.warehouses.first().map(|w| w.id), saved)
    });
    let f = Floor {
        st,
        wh: RwSignal::new(saved.or(first)),
        note: RwSignal::new(None),
        sound: RwSignal::new(api::store_get(SOUND_KEY).as_deref() != Some("off")),
        camera: RwSignal::new(false),
    };
    let flow = RwSignal::new(None::<Flow>);
    let warehouses = Memo::new(move |_| st.db.with(|d| d.warehouses.iter().map(|w| (w.id, w.name.clone())).collect::<Vec<_>>()));
    let open = move |x: Option<Flow>| {
        f.camera.set(false);
        f.note.set(None);
        flow.set(x);
        focus_scan();
    };
    let back = move || {
        if flow.get_untracked().is_some() {
            open(None)
        } else {
            f.camera.set(false);
            st.go(Page::Stock)
        }
    };
    let toggle_sound = move || {
        let on = !f.sound.get_untracked();
        f.sound.set(on);
        api::store_set(SOUND_KEY, if on { "on" } else { "off" });
        if on {
            feedback(true);
        }
    };
    view! {
        <div class="wh-mode">
            <header class="wh-top">
                <button class="wh-icon-btn" aria-label="Back" on:click=move |_| back()><Icon name="arrow-left"/></button>
                <strong class="wh-title">{move || flow.get().map(Flow::title).unwrap_or("Warehouse mode")}</strong>
                <select class="wh-select" aria-label="Warehouse" on:change=move |ev| {
                    let id = event_target_value(&ev).parse::<Id>().ok();
                    f.wh.set(id);
                    if let Some(id) = id {
                        api::store_set(WH_KEY, &id.to_string());
                    }
                }>
                    {move || warehouses.get().into_iter().map(|(id, name)| view! {
                        <option value=id.to_string() prop:selected=move || f.wh.get() == Some(id)>{name}</option>
                    }).collect_view()}
                </select>
                <button class="wh-icon-btn" aria-label="Sound" title="Beep and vibrate" class:off=move || !f.sound.get() on:click=move |_| toggle_sound()>
                    <Icon name="bell"/>
                </button>
            </header>
            {move || f.note.get().map(|(ok, text)| view! {
                <div class={if ok { "wh-note ok" } else { "wh-note err" }} role="status" on:click=move |_| f.note.set(None)>
                    <Icon name={if ok { "check-circle" } else { "alert" }}/>
                    <span>{text}</span>
                </div>
            })}
            <div id="wh-camera" class=move || if f.camera.get() { "wh-camera on" } else { "wh-camera" }></div>
            {move || match flow.get() {
                None => view! {
                    <div class="wh-tiles">
                        {FLOWS.iter().copied().filter(|x| st.can(x.module())).map(|x| view! {
                            <button class="wh-tile" on:click=move |_| open(Some(x))>
                                <Icon name={x.icon()}/>
                                <span>{x.title()}</span>
                                <small>{x.hint()}</small>
                            </button>
                        }).collect_view()}
                    </div>
                    <p class="wh-foot muted">"Scan with a handheld scanner (it types the code and presses Enter) or the camera. Warehouse mode works online only."</p>
                }.into_any(),
                Some(Flow::Receive) => view! { <ReceiveFlow f=f/> }.into_any(),
                Some(Flow::PutAway) => view! { <PutAwayFlow f=f/> }.into_any(),
                Some(Flow::Pick) => view! { <PickFlow f=f/> }.into_any(),
                Some(Flow::Pack) => view! { <PackFlow f=f/> }.into_any(),
                Some(Flow::Ship) => view! { <ShipFlow f=f/> }.into_any(),
                Some(Flow::Transfer) => view! { <TransferFlow f=f/> }.into_any(),
                Some(Flow::Count) => view! { <CountFlow f=f/> }.into_any(),
                Some(Flow::Returns) => view! { <ReturnsFlow f=f/> }.into_any(),
            }}
        </div>
    }
}

// ───────────────────────────── shared pieces ─────────────────────────────

/// The scan field: a scanner types the code and presses Enter. With a
/// barcode detector in the browser, a camera button too.
fn scan_box(f: Floor, hint: &'static str, on_scan: impl Fn(String) + Copy + Send + Sync + 'static) -> impl IntoView {
    let camera = camera_supported();
    view! {
        <div class="wh-scan">
            <input id="wh-scan" type="text" class="wh-input" autocomplete="off" placeholder=hint aria-label=hint autofocus
                on:keydown=move |ev| {
                    if ev.key() == "Enter" {
                        ev.prevent_default();
                        let input: web_sys::HtmlInputElement = event_target(&ev);
                        let code = input.value().trim().to_string();
                        input.set_value("");
                        if !code.is_empty() {
                            on_scan(code);
                        }
                    }
                }/>
            {camera.then(|| view! {
                <button class="wh-icon-btn" type="button" aria-label="Scan with the camera" title="Scan with the camera"
                    class:on=move || f.camera.get() on:click=move |_| toggle_camera(f, on_scan)>
                    <Icon name="video"/>
                </button>
            })}
        </div>
    }
}

fn text_field(label: &'static str, value: RwSignal<String>) -> impl IntoView {
    view! {
        <label class="wh-field">
            <span>{label}</span>
            <input class="wh-input" type="text" autocomplete="off" prop:value=move || value.get() on:input=move |ev| value.set(event_target_value(&ev))/>
        </label>
    }
}

fn number_field(label: &'static str, value: RwSignal<String>) -> impl IntoView {
    view! {
        <label class="wh-field">
            <span>{label}</span>
            <input class="wh-input" type="number" step="any" min="0" prop:value=move || value.get() on:input=move |ev| value.set(event_target_value(&ev))/>
        </label>
    }
}

fn date_field(label: &'static str, value: RwSignal<String>) -> impl IntoView {
    view! {
        <label class="wh-field">
            <span>{label}</span>
            <input class="wh-input" type="date" prop:value=move || value.get() on:input=move |ev| value.set(event_target_value(&ev))/>
        </label>
    }
}

/// A typed quantity: "2,5" or "2.5"; none when not a number or negative.
fn parse_qty(s: &str) -> Option<f64> {
    s.trim().replace(',', ".").parse::<f64>().ok().filter(|x| x.is_finite() && *x >= 0.0)
}

fn round4(x: f64) -> f64 {
    (x * 10_000.0).round() / 10_000.0
}

/// A quantity as typed in a field.
fn qty_text(x: f64) -> String {
    round4(x).to_string()
}

fn product_name(d: &Database, id: Id) -> String {
    d.get::<Product>(id).map(|p| p.name.clone()).unwrap_or_else(|| format!("Product #{id}"))
}

fn product_unit(d: &Database, id: Id) -> String {
    d.get::<Product>(id).map(|p| p.unit.clone()).unwrap_or_default()
}

/// A code the engine reads as this product (one stock unit a scan).
fn product_code(d: &Database, id: Id) -> String {
    d.get::<Product>(id).map(|p| if p.sku.trim().is_empty() { p.barcode.clone() } else { p.sku.clone() }).unwrap_or_default()
}

fn tracking_of(d: &Database, id: Id) -> Tracking {
    d.get::<Product>(id).map(|p| p.tracking).unwrap_or_default()
}

fn place(bin: &str) -> String {
    if bin.is_empty() {
        "no bin".to_string()
    } else {
        format!("bin {bin}")
    }
}

/// Put the cursor back into the scan field (after the screen updated).
fn focus_scan() {
    api::after(50, || {
        if let Some(el) = document().get_element_by_id("wh-scan").and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok()) {
            let _ = el.focus();
        }
    });
}

// ───────────────────────── browser features (optional) ─────────────────────────

thread_local! {
    static AUDIO: RefCell<Option<JsValue>> = const { RefCell::new(None) };
}

fn js_text(e: &JsValue) -> String {
    Reflect::get(e, &JsValue::from_str("message"))
        .ok()
        .and_then(|m| m.as_string())
        .or_else(|| e.as_string())
        .unwrap_or_else(|| "not available".to_string())
}

/// Call the method `name` of a JavaScript object.
fn call(obj: &JsValue, name: &str, args: &[JsValue]) -> Result<JsValue, JsValue> {
    let f: Function = Reflect::get(obj, &JsValue::from_str(name))?.dyn_into()?;
    Reflect::apply(&f, obj, &args.iter().collect::<Array>())
}

fn js_object(pairs: &[(&str, JsValue)]) -> Result<JsValue, JsValue> {
    let o = js_sys::Object::new();
    for (k, v) in pairs {
        Reflect::set(&o, &JsValue::from_str(k), v)?;
    }
    Ok(o.into())
}

/// A short beep and vibration: high for a good scan, low and longer for a
/// refused one. Silently nothing where the browser has neither.
fn feedback(ok: bool) {
    let w: JsValue = window().into();
    if let Ok(nav) = Reflect::get(&w, &JsValue::from_str("navigator")) {
        let pattern: JsValue = if ok {
            JsValue::from_f64(60.0)
        } else {
            [120.0, 80.0, 120.0].iter().map(|&x| JsValue::from_f64(x)).collect::<Array>().into()
        };
        let _ = call(&nav, "vibrate", &[pattern]);
    }
    let _ = beep(&w, if ok { 880.0 } else { 220.0 }, if ok { 0.08 } else { 0.3 });
}

fn beep(w: &JsValue, hz: f64, seconds: f64) -> Result<(), JsValue> {
    let ctx = match AUDIO.with(|a| a.borrow().clone()) {
        Some(c) => c,
        None => {
            let mut ctor = Reflect::get(w, &JsValue::from_str("AudioContext"))?;
            if !ctor.is_function() {
                ctor = Reflect::get(w, &JsValue::from_str("webkitAudioContext"))?;
            }
            let c = Reflect::construct(&ctor.dyn_into::<Function>()?, &Array::new())?;
            AUDIO.with(|a| *a.borrow_mut() = Some(c.clone()));
            c
        }
    };
    let _ = call(&ctx, "resume", &[]);
    let osc = call(&ctx, "createOscillator", &[])?;
    let gain = call(&ctx, "createGain", &[])?;
    Reflect::set(&Reflect::get(&osc, &JsValue::from_str("frequency"))?, &JsValue::from_str("value"), &JsValue::from_f64(hz))?;
    Reflect::set(&Reflect::get(&gain, &JsValue::from_str("gain"))?, &JsValue::from_str("value"), &JsValue::from_f64(0.12))?;
    let now = Reflect::get(&ctx, &JsValue::from_str("currentTime"))?.as_f64().unwrap_or(0.0);
    call(&osc, "connect", std::slice::from_ref(&gain))?;
    call(&gain, "connect", &[Reflect::get(&ctx, &JsValue::from_str("destination"))?])?;
    call(&osc, "start", &[JsValue::from_f64(now)])?;
    call(&osc, "stop", &[JsValue::from_f64(now + seconds)])?;
    Ok(())
}

/// Does this browser read barcodes with the camera (BarcodeDetector and a
/// camera; on a secure address only)?
fn camera_supported() -> bool {
    let w: JsValue = window().into();
    let has = |o: &JsValue, k: &str| Reflect::get(o, &JsValue::from_str(k)).map(|v| !v.is_undefined() && !v.is_null()).unwrap_or(false);
    let media = Reflect::get(&w, &JsValue::from_str("navigator"))
        .and_then(|n| Reflect::get(&n, &JsValue::from_str("mediaDevices")))
        .unwrap_or(JsValue::UNDEFINED);
    has(&w, "BarcodeDetector") && has(&media, "getUserMedia")
}

/// Start or stop scanning with the camera; each code read goes to `on_scan`.
fn toggle_camera(f: Floor, on_scan: impl Fn(String) + 'static) {
    if f.camera.get_untracked() {
        f.camera.set(false);
        return;
    }
    f.camera.set(true);
    leptos::task::spawn_local(async move {
        if let Err(e) = camera(f.camera, &on_scan).await {
            f.camera.set(false);
            f.say(false, format!("The camera cannot be used: {}", js_text(&e)));
        }
    });
}

async fn camera(on: RwSignal<bool>, go: &impl Fn(String)) -> Result<(), JsValue> {
    let w: JsValue = window().into();
    let media = Reflect::get(&Reflect::get(&w, &JsValue::from_str("navigator"))?, &JsValue::from_str("mediaDevices"))?;
    let video = js_object(&[("facingMode", JsValue::from_str("environment"))])?;
    let wanted = js_object(&[("video", video), ("audio", JsValue::FALSE)])?;
    let stream = JsFuture::from(call(&media, "getUserMedia", &[wanted])?.dyn_into::<Promise>()?).await?;
    let result = watch(on, &w, &stream, go).await;
    if let Ok(tracks) = call(&stream, "getTracks", &[]) {
        for t in Array::from(&tracks).iter() {
            let _ = call(&t, "stop", &[]);
        }
    }
    if let Some(host) = document().get_element_by_id("wh-camera") {
        host.set_inner_html("");
    }
    result
}

/// Show the camera picture and read a code from it four times a second,
/// until the camera is turned off or the page closed.
async fn watch(on: RwSignal<bool>, w: &JsValue, stream: &JsValue, go: &impl Fn(String)) -> Result<(), JsValue> {
    let host = document().get_element_by_id("wh-camera").ok_or_else(|| JsValue::from_str("no camera area"))?;
    let video = document().create_element("video")?;
    video.set_attribute("playsinline", "")?;
    video.set_attribute("muted", "")?;
    let video: JsValue = video.into();
    Reflect::set(&video, &JsValue::from_str("muted"), &JsValue::TRUE)?;
    Reflect::set(&video, &JsValue::from_str("srcObject"), stream)?;
    host.append_child(video.unchecked_ref::<web_sys::Node>())?;
    let _ = call(&video, "play", &[]);
    let ctor: Function = Reflect::get(w, &JsValue::from_str("BarcodeDetector"))?.dyn_into()?;
    let detector = Reflect::construct(&ctor, &Array::new())?;
    let mut last = (String::new(), 0.0f64);
    loop {
        api::sleep(250).await;
        if !on.try_get_untracked().unwrap_or(false) {
            return Ok(());
        }
        let Ok(promise) = call(&detector, "detect", std::slice::from_ref(&video)).and_then(|p| p.dyn_into::<Promise>()) else {
            continue;
        };
        let Ok(found) = JsFuture::from(promise).await else {
            continue;
        };
        let Some(code) = Array::from(&found).iter().find_map(|b| Reflect::get(&b, &JsValue::from_str("rawValue")).ok().and_then(|v| v.as_string())) else {
            continue;
        };
        // The same code stays in front of the camera: read it once.
        let now = js_sys::Date::now();
        if code == last.0 && now - last.1 < 2500.0 {
            continue;
        }
        if !on.try_get_untracked().unwrap_or(false) {
            return Ok(());
        }
        last = (code.clone(), now);
        go(code);
    }
}

// ───────────────────────────── receive ─────────────────────────────

#[derive(Clone, PartialEq)]
struct Scanned {
    code: String,
    product_id: Id,
    name: String,
    unit: String,
    tracking: Tracking,
}

#[derive(Clone, PartialEq)]
struct ExpectedRow {
    name: String,
    unit: String,
    ordered: f64,
    before: f64,
    here: f64,
}

/// The goods a goods receipt waits for: ordered, received before, scanned now.
fn expected_rows(d: &Database, id: Id) -> Vec<ExpectedRow> {
    let Some(r) = d.get::<Receipt>(id) else { return Vec::new() };
    let Some(po) = r.purchase_order_id.and_then(|p| d.get::<PurchaseOrder>(p)) else { return Vec::new() };
    let progress = d.po_progress(po);
    po.lines
        .iter()
        .enumerate()
        .filter_map(|(i, l)| {
            let p = d.get::<Product>(l.product_id?)?;
            if p.kind == ProductKind::Service {
                return None;
            }
            let here: f64 = r.lines.iter().filter(|x| x.order_line == Some(i as u32)).map(|x| x.quantity).sum();
            let pr = progress.get(i).copied().unwrap_or_default();
            let unit = if l.unit.is_empty() { p.unit.clone() } else { l.unit.clone() };
            Some(ExpectedRow { name: p.name.clone(), unit, ordered: pr.ordered, before: pr.done, here: round4(here) })
        })
        .collect()
}

#[component]
fn ReceiveFlow(f: Floor) -> impl IntoView {
    let st = f.st;
    let receipt = RwSignal::new(None::<Id>);
    let item = RwSignal::new(None::<Scanned>);
    let qty = RwSignal::new(String::from("1"));
    let lot = RwSignal::new(String::new());
    let expiry = RwSignal::new(String::new());
    let bin = RwSignal::new(String::new());
    let head = Memo::new(move |_| {
        let id = receipt.get()?;
        st.db.with(|d| {
            let r = d.get::<Receipt>(id)?;
            let po = r.purchase_order_id.and_then(|p| d.get::<PurchaseOrder>(p)).map(|p| p.number.clone()).unwrap_or_default();
            let vendor = r.vendor_id.map(|v| d.title_of(EntityKind::Vendor, v)).unwrap_or_default();
            Some((r.number.clone(), po, vendor))
        })
    });
    let rows = Memo::new(move |_| receipt.get().map(|id| st.db.with(|d| expected_rows(d, id))).unwrap_or_default());
    let orders = Memo::new(move |_| {
        let wh = f.wh.get();
        st.db.with(|d| {
            d.purchase_orders
                .iter()
                .rev()
                .filter(|p| p.status == PoStatus::Ordered && (p.warehouse_id.is_none() || p.warehouse_id == wh))
                .take(30)
                .map(|p| (p.id, p.number.clone(), p.vendor_id.map(|v| d.title_of(EntityKind::Vendor, v)).unwrap_or_default(), p.expected_date.clone()))
                .collect::<Vec<_>>()
        })
    });
    let start = move |po: Id| {
        f.act(WarehouseAction::StartReceipt { purchase_order_id: po }, move |o| {
            if o.id.is_some() {
                receipt.set(o.id);
                item.set(None);
            }
        })
    };
    let on_scan = move |code: String| {
        let open = receipt.get_untracked().is_some();
        let want = if open { ScanWant::Any } else { ScanWant::Document };
        match f.scan(&code, want, item.get_untracked().map(|i| i.product_id)) {
            ScanHit::Document { kind: EntityKind::PurchaseOrder, id } => start(id),
            ScanHit::Document { kind: EntityKind::Receipt, id } => match f.read(|d| d.get::<Receipt>(id).map(|r| (r.status, r.number.clone()))) {
                Some((ShipStatus::Draft, n)) => {
                    receipt.set(Some(id));
                    item.set(None);
                    f.say(true, format!("{n}: scan the goods"));
                }
                Some((_, n)) => f.say(false, format!("{n} has been received already")),
                None => f.say(false, "Goods receipt not found"),
            },
            ScanHit::Document { .. } => f.say(false, format!("{code} is not a purchase order or goods receipt")),
            _ if !open => f.say(false, format!("Scan a purchase order first ({code} is not one)")),
            ScanHit::Product { id, .. } => {
                let again = item.with_untracked(|i| i.as_ref().is_some_and(|i| i.product_id == id && i.code == code));
                if again {
                    qty.set(qty_text(parse_qty(&qty.get_untracked()).unwrap_or(0.0) + 1.0));
                    f.say(true, format!("{} more", qty.get_untracked()));
                    return;
                }
                let wh = f.read(|d| receipt.get_untracked().and_then(|r| d.get::<Receipt>(r)).and_then(|r| r.warehouse_id)).or_else(|| f.warehouse());
                let (s, suggested) = f.read(|d| {
                    let s = Scanned { code: code.clone(), product_id: id, name: product_name(d, id), unit: product_unit(d, id), tracking: tracking_of(d, id) };
                    (s, wh.map(|w| d.suggest_bin(id, w).bin).unwrap_or_default())
                });
                let ask = match s.tracking {
                    Tracking::None => "",
                    Tracking::Lot => ", scan or type the lot",
                    Tracking::Serial => ", scan each serial number",
                };
                f.say(true, format!("{}: enter the quantity{ask}, then Confirm", s.name));
                qty.set(if s.tracking == Tracking::Serial { String::new() } else { "1".into() });
                lot.set(String::new());
                expiry.set(String::new());
                bin.set(suggested);
                item.set(Some(s));
            }
            hit => {
                let Some(it) = item.get_untracked() else {
                    return f.say(false, format!("{code} is not a product"));
                };
                match hit {
                    ScanHit::Bin { bin: b, .. } => {
                        f.say(true, format!("Into {}", place(&b)));
                        bin.set(b);
                    }
                    _ if it.tracking == Tracking::Serial => {
                        lot.update(|l| {
                            if !l.trim().is_empty() {
                                l.push_str(", ");
                            }
                            l.push_str(&code);
                        });
                        let n = serials(&lot.get_untracked()).len();
                        qty.set(n.to_string());
                        f.say(true, format!("Serial number {code} ({n} scanned)"));
                    }
                    _ if it.tracking == Tracking::Lot && lot.with_untracked(|l| l.trim().is_empty()) => {
                        f.say(true, format!("Lot {code}"));
                        lot.set(code);
                    }
                    _ => {
                        f.say(true, format!("Into bin {code}"));
                        bin.set(code);
                    }
                }
            }
        }
    };
    let confirm = move || {
        let (Some(rid), Some(it)) = (receipt.get_untracked(), item.get_untracked()) else { return };
        let Some(q) = parse_qty(&qty.get_untracked()).filter(|q| *q > 0.0) else {
            return f.say(false, "Enter the quantity received");
        };
        let action = WarehouseAction::ReceiveScan {
            receipt_id: rid,
            code: it.code,
            quantity: q,
            lot: lot.get_untracked(),
            expiry_date: expiry.get_untracked(),
            bin: bin.get_untracked(),
        };
        f.act(action, move |_| item.set(None));
    };
    let validate = move || {
        let Some(id) = receipt.get_untracked() else { return };
        f.run(Command::ValidateReceipt { id }, move |_| {
            receipt.set(None);
            item.set(None);
        });
    };
    view! {
        <section class="wh-flow">
            {scan_box(f, "Scan a purchase order, then the goods", on_scan)}
            {move || match head.get() {
                None => view! {
                    <div class="wh-list">
                        <p class="muted">"Or choose an order to receive:"</p>
                        {move || orders.get().into_iter().map(|(id, number, vendor, due)| view! {
                            <button class="wh-row" on:click=move |_| start(id)>
                                <strong>{number}</strong><span>{vendor}</span><small>{fmt::date(&due)}</small>
                            </button>
                        }).collect_view()}
                    </div>
                }.into_any(),
                Some((number, po, vendor)) => view! {
                    <div class="wh-doc"><strong>{number}</strong><span>{po}" · "{vendor}</span></div>
                    {move || item.get().map(|it| view! {
                        <div class="wh-card">
                            <div class="wh-big">{it.name.clone()}</div>
                            {(!it.unit.is_empty()).then(|| view! { <p class="muted">"Unit: "{it.unit.clone()}</p> })}
                            <div class="wh-fields">
                                {number_field("Quantity", qty)}
                                {(it.tracking != Tracking::None).then(|| text_field(if it.tracking == Tracking::Serial { "Serial numbers" } else { "Lot" }, lot))}
                                {(it.tracking == Tracking::Lot).then(|| date_field("Expiry date", expiry))}
                                {text_field("Bin", bin)}
                            </div>
                            <div class="wh-actions">
                                <button class="wh-go" on:click=move |_| confirm()><Icon name="check"/>"Confirm"</button>
                                <button class="wh-btn" on:click=move |_| item.set(None)>"Cancel"</button>
                            </div>
                        </div>
                    })}
                    <table class="wh-table">
                        <thead><tr><th>"Product"</th><th class="num">"Ordered"</th><th class="num">"Before"</th><th class="num">"Now"</th></tr></thead>
                        <tbody>
                            {move || rows.get().into_iter().map(|r| {
                                let done = r.before + r.here + 1e-9 >= r.ordered;
                                view! {
                                    <tr class={if done { "wh-done" } else { "" }}>
                                        <td>{r.name}</td>
                                        <td class="num">{fmt::num(r.ordered)}" "{r.unit}</td>
                                        <td class="num">{fmt::num(r.before)}</td>
                                        <td class="num"><strong>{fmt::num(r.here)}</strong></td>
                                    </tr>
                                }
                            }).collect_view()}
                        </tbody>
                    </table>
                    <div class="wh-actions">
                        <button class="wh-go" on:click=move |_| validate()><Icon name="check-circle"/>"Done: book the receipt"</button>
                        <button class="wh-btn" on:click=move |_| { receipt.set(None); item.set(None); }>"Other order"</button>
                    </div>
                }.into_any(),
            }}
        </section>
    }
}

// ───────────────────────────── put away ─────────────────────────────

#[component]
fn PutAwayFlow(f: Floor) -> impl IntoView {
    let st = f.st;
    let item = RwSignal::new(None::<(Id, String, String)>);
    let lot = RwSignal::new(String::new());
    let from = RwSignal::new(String::new());
    let to = RwSignal::new(String::new());
    let qty = RwSignal::new(String::new());
    let places = Memo::new(move |_| {
        let (Some((pid, ..)), Some(wh)) = (item.get(), f.wh.get()) else { return Vec::new() };
        st.db.with(|d| places_of(d, pid, wh))
    });
    let suggestion = Memo::new(move |_| {
        let (Some((pid, ..)), Some(wh)) = (item.get(), f.wh.get()) else { return None };
        let s = st.db.with(|d| d.suggest_bin(pid, wh));
        let why = match s.reason {
            PutAwayReason::SameProduct => "holds this product already",
            PutAwayReason::SameCategory => "holds products of the same category",
            PutAwayReason::EmptyBin => "is empty",
            PutAwayReason::NoBin => return None,
        };
        Some((s.bin, why))
    });
    let choose = move |pid: Id, wanted: String| {
        let Some(wh) = f.warehouse() else { return f.say(false, "Choose the warehouse first") };
        let (name, unit, all) = f.read(|d| (product_name(d, pid), product_unit(d, pid), d.lots(Some(pid), Some(wh))));
        let rows: Vec<_> = all
            .into_iter()
            .filter(|r| r.bin != QUARANTINE_BIN && r.quantity > 0.0 && (wanted.is_empty() || r.lot.eq_ignore_ascii_case(&wanted)))
            .collect();
        // Most likely just received: goods without a bin, else where most of it is.
        let best = rows.iter().max_by(|a, b| (a.bin.is_empty(), a.quantity).partial_cmp(&(b.bin.is_empty(), b.quantity)).unwrap_or(Ordering::Equal));
        from.set(best.map(|r| r.bin.clone()).unwrap_or_default());
        qty.set(best.map(|r| qty_text(r.quantity)).unwrap_or_default());
        lot.set(best.map(|r| r.lot.clone()).unwrap_or(wanted));
        to.set(String::new());
        if best.is_some() {
            f.say(true, format!("{name}: scan the bin to put it in"));
        } else {
            f.say(false, format!("No {name} in stock here"));
        }
        item.set(Some((pid, name, unit)));
    };
    let on_scan = move |code: String| match f.scan(&code, ScanWant::Any, item.get_untracked().map(|i| i.0)) {
        ScanHit::Product { id, .. } => choose(id, String::new()),
        ScanHit::Lot { product_id, lot: l, .. } => choose(product_id, l),
        ScanHit::Bin { bin, .. } if item.with_untracked(Option::is_some) => {
            f.say(true, format!("To bin {bin}: check the quantity and Move"));
            to.set(bin);
        }
        ScanHit::Unknown if item.with_untracked(Option::is_some) => {
            f.say(true, format!("To bin {code} (a new bin): check the quantity and Move"));
            to.set(code);
        }
        _ => f.say(false, format!("{code}: scan a product or lot first")),
    };
    let put = move || {
        let (Some((pid, ..)), Some(wh)) = (item.get_untracked(), f.warehouse()) else { return };
        let Some(q) = parse_qty(&qty.get_untracked()).filter(|q| *q > 0.0) else {
            return f.say(false, "Enter the quantity to move");
        };
        let action = WarehouseAction::PutAway {
            warehouse_id: wh,
            product_id: pid,
            lot: lot.get_untracked(),
            from_bin: from.get_untracked(),
            to_bin: to.get_untracked(),
            quantity: q,
        };
        f.act(action, move |_| item.set(None));
    };
    view! {
        <section class="wh-flow">
            {scan_box(f, "Scan a product or lot, then the bin", on_scan)}
            {move || item.get().map(|(_, name, unit)| view! {
                <div class="wh-card">
                    <div class="wh-big">{name}</div>
                    <p class="muted">"Take from:"</p>
                    <div class="wh-list">
                        {move || places.get().into_iter().map(|(l, b, q)| {
                            let (l2, b2) = (l.clone(), b.clone());
                            let at = place(&b);
                            let lot_text = if l.is_empty() { String::new() } else { format!("Lot {l}") };
                            let amount = format!("{} {unit}", fmt::num(q));
                            view! {
                                <button class=move || if from.get() == b2 && lot.get() == l2 { "wh-row on" } else { "wh-row" }
                                    on:click=move |_| { from.set(b.clone()); lot.set(l.clone()); qty.set(qty_text(q)); }>
                                    <strong>{at}</strong>
                                    <span>{lot_text}</span>
                                    <small>{amount}</small>
                                </button>
                            }
                        }).collect_view()}
                    </div>
                    {move || suggestion.get().map(|(bin, why)| {
                        let b = bin.clone();
                        view! {
                            <div class="wh-hint">
                                <span>"Suggested: "<strong>{bin}</strong>" ("{why}")"</span>
                                <button class="wh-btn" on:click=move |_| to.set(b.clone())>"Use it"</button>
                            </div>
                        }
                    })}
                    <div class="wh-fields">
                        {text_field("To bin", to)}
                        {number_field("Quantity", qty)}
                    </div>
                    <div class="wh-actions">
                        <button class="wh-go" on:click=move |_| put()><Icon name="layers"/>"Move"</button>
                        <button class="wh-btn" on:click=move |_| item.set(None)>"Cancel"</button>
                    </div>
                </div>
            })}
        </section>
    }
}

// ───────────────────────────── pick ─────────────────────────────

#[component]
fn PickFlow(f: Floor) -> impl IntoView {
    let st = f.st;
    let chosen = RwSignal::new(Vec::<Id>::new());
    let list = RwSignal::new(None::<PickList>);
    let step = RwSignal::new(0usize);
    let at_bin = RwSignal::new(false);
    let got = RwSignal::new(0.0f64);
    let picked = RwSignal::new(Vec::<PickedLine>::new());
    let orders = Memo::new(move |_| {
        let wh = f.wh.get();
        st.db.with(|d| {
            let first = d.warehouses.first().map(|w| w.id);
            d.sales_orders
                .iter()
                .filter(|o| o.status == OrderStatus::Confirmed && !o.back_order_closed && o.warehouse_id.or(first) == wh)
                .filter(|o| {
                    d.so_progress(o).iter().zip(&o.lines).any(|(p, l)| {
                        p.open() > 0.0 && l.product_id.and_then(|id| d.get::<Product>(id)).is_some_and(|x| x.kind != ProductKind::Service)
                    })
                })
                .take(50)
                .map(|o| (o.id, o.number.clone(), o.customer_id.map(|c| d.title_of(EntityKind::Customer, c)).unwrap_or_default(), o.delivery_date.clone()))
                .collect::<Vec<_>>()
        })
    });
    let current = move || -> Option<PickLine> { list.with_untracked(|l| l.as_ref().and_then(|l| l.lines.get(step.get_untracked()).cloned())) };
    // Go to line `i` of the pick list.
    let goto = move |i: usize| {
        step.set(i);
        got.set(0.0);
        at_bin.set(list.with_untracked(|l| l.as_ref().and_then(|l| l.lines.get(i)).is_none_or(|x| x.bin.is_empty())));
    };
    // `q` of the current line picked: shared out over its orders in turn.
    let take = move |q: f64| {
        let Some(line) = current() else { return };
        if q > 0.0 {
            let mut left = q;
            let n = line.orders.len();
            picked.update(|v| {
                for (i, o) in line.orders.iter().enumerate() {
                    let share = if i + 1 == n { left } else { left.min(o.quantity) };
                    left -= share;
                    if share > 0.0 {
                        v.push(PickedLine {
                            sales_order_id: o.sales_order_id,
                            order_line: o.order_line,
                            product_id: line.product_id,
                            lot: line.lot.clone(),
                            bin: line.bin.clone(),
                            quantity: round4(share),
                        });
                    }
                }
            });
        }
        goto(step.get_untracked() + 1);
    };
    let make = move || {
        let ids = chosen.get_untracked();
        let Some(wh) = f.warehouse() else { return f.say(false, "Choose the warehouse first") };
        if ids.is_empty() {
            return f.say(false, "Choose or scan the sales orders to pick");
        }
        match f.read(|d| d.pick_list(&ids, wh)) {
            Ok(pl) => {
                let (n, short) = (pl.lines.len(), pl.shortages.len());
                picked.set(Vec::new());
                list.set(Some(pl));
                goto(0);
                let missing = if short == 0 { String::new() } else { format!(", {short} short") };
                f.say(n > 0, format!("{n} lines to pick{missing}"));
            }
            Err(e) => f.say(false, e),
        }
    };
    let on_scan = move |code: String| {
        if list.with_untracked(Option::is_none) {
            match f.scan(&code, ScanWant::Document, None) {
                ScanHit::Document { kind: EntityKind::SalesOrder, id } => {
                    chosen.update(|v| {
                        if !v.contains(&id) {
                            v.push(id);
                        }
                    });
                    f.say(true, format!("{} added", f.read(|d| d.title_of(EntityKind::SalesOrder, id))));
                }
                _ => f.say(false, format!("{code} is not a sales order")),
            }
            return;
        }
        let Some(line) = current() else { return f.say(false, "Everything is picked: Finish") };
        if !at_bin.get_untracked() {
            let bin = match f.scan(&code, ScanWant::Bin, None) {
                ScanHit::Bin { bin, .. } => bin,
                _ => code.clone(),
            };
            if bin.eq_ignore_ascii_case(&line.bin) {
                at_bin.set(true);
                f.say(true, format!("Bin {}: scan {}", line.bin, f.read(|d| product_name(d, line.product_id))));
            } else {
                f.say(false, format!("Wrong bin: go to {}", line.bin));
            }
            return;
        }
        let tracking = f.read(|d| tracking_of(d, line.product_id));
        let add = match f.scan(&code, ScanWant::Any, Some(line.product_id)) {
            ScanHit::Lot { product_id, lot, .. } if product_id == line.product_id && lot.eq_ignore_ascii_case(&line.lot) => 1.0,
            ScanHit::Product { id, per_scan } if id == line.product_id && tracking == Tracking::None => per_scan,
            ScanHit::Product { id, .. } if id == line.product_id => return f.say(false, format!("Scan the label of lot {}", line.lot)),
            _ => return f.say(false, format!("Wrong item: pick {}", f.read(|d| product_name(d, line.product_id)))),
        };
        let now = round4(got.get_untracked() + add);
        if now + 1e-9 >= line.quantity {
            take(now);
            f.say(true, format!("{} picked", qty_text(now)));
        } else {
            got.set(now);
            f.say(true, format!("{} of {}", qty_text(now), qty_text(line.quantity)));
        }
    };
    let finish = move || {
        let Some(wh) = list.with_untracked(|l| l.as_ref().map(|l| l.warehouse_id)) else { return };
        let picks = picked.get_untracked();
        f.act(WarehouseAction::Pick { warehouse_id: wh, picks }, move |_| {
            list.set(None);
            picked.set(Vec::new());
            chosen.set(Vec::new());
        });
    };
    view! {
        <section class="wh-flow">
            {scan_box(f, "Scan sales orders, then bins and goods", on_scan)}
            {move || match list.get() {
                None => view! {
                    <div class="wh-list">
                        {move || orders.get().into_iter().map(|(id, number, customer, due)| view! {
                            <button class=move || if chosen.with(|c| c.contains(&id)) { "wh-row on" } else { "wh-row" }
                                on:click=move |_| chosen.update(|c| if let Some(i) = c.iter().position(|x| *x == id) { c.remove(i); } else { c.push(id); })>
                                <strong>{number}</strong><span>{customer}</span><small>{fmt::date(&due)}</small>
                            </button>
                        }).collect_view()}
                    </div>
                    <div class="wh-actions">
                        <button class="wh-go" on:click=move |_| make()><Icon name="list"/>{move || format!("Pick list ({})", chosen.with(Vec::len))}</button>
                    </div>
                }.into_any(),
                Some(pl) => {
                    let total = pl.lines.len();
                    let shortages = f.read(|d| {
                        pl.shortages
                            .iter()
                            .map(|s| format!("{} {}: {} {} missing", d.title_of(EntityKind::SalesOrder, s.sales_order_id), product_name(d, s.product_id), fmt::num(s.missing), product_unit(d, s.product_id)))
                            .collect::<Vec<_>>()
                    });
                    view! {
                        {move || {
                            let i = step.get();
                            match list.with(|l| l.as_ref().and_then(|l| l.lines.get(i).cloned())) {
                                None => view! { <div class="wh-card"><div class="wh-big">"All lines done"</div><p>"Finish to prepare the deliveries."</p></div> }.into_any(),
                                Some(line) => {
                                    let (name, code, unit, fors) = f.read(|d| {
                                        let fors = line.orders.iter().map(|o| format!("{} ({})", d.title_of(EntityKind::SalesOrder, o.sales_order_id), fmt::num(o.quantity))).collect::<Vec<_>>().join(", ");
                                        (product_name(d, line.product_id), product_code(d, line.product_id), product_unit(d, line.product_id), fors)
                                    });
                                    let qty = line.quantity;
                                    view! {
                                        <div class="wh-card">
                                            <p class="muted">{format!("Line {} of {total}", i + 1)}</p>
                                            <div class=move || if at_bin.get() { "wh-big" } else { "wh-big wh-todo" }>{place(&line.bin)}</div>
                                            <div class=move || if at_bin.get() { "wh-big wh-todo" } else { "wh-big" }>{name}</div>
                                            <p>{code}{(!line.lot.is_empty()).then(|| format!(" · lot {}", line.lot))}{(!line.expiry_date.is_empty()).then(|| format!(" · expires {}", fmt::date(&line.expiry_date)))}</p>
                                            <div class="wh-count">{move || fmt::num(got.get())}" of "{fmt::num(qty)}" "{unit}</div>
                                            <p class="small muted">"For "{fors}</p>
                                            <div class="wh-actions">
                                                <button class="wh-go" on:click=move |_| take(qty)><Icon name="check"/>"All picked"</button>
                                                <button class="wh-btn" on:click=move |_| take(got.get_untracked())>"Short: picked what is counted"</button>
                                                <button class="wh-btn" on:click=move |_| take(0.0)>"Skip"</button>
                                            </div>
                                        </div>
                                    }.into_any()
                                }
                            }
                        }}
                        {(!shortages.is_empty()).then(|| view! {
                            <div class="wh-hint"><strong>"Not in stock: "</strong>{shortages.join(" · ")}</div>
                        })}
                        <div class="wh-actions">
                            <button class="wh-go" on:click=move |_| finish()><Icon name="truck"/>{move || format!("Finish ({} picked)", picked.with(Vec::len))}</button>
                            <button class="wh-btn" on:click=move |_| list.set(None)>"Start over"</button>
                        </div>
                    }.into_any()
                }
            }}
        </section>
    }
}

// ───────────────────────────── pack ─────────────────────────────

#[derive(Clone, PartialEq)]
struct PackRow {
    /// The line of the delivery.
    index: usize,
    name: String,
    quantity: f64,
    unit: String,
    lot: String,
}

fn pack_rows(d: &Delivery) -> Vec<PackRow> {
    d.lines
        .iter()
        .enumerate()
        .filter(|(_, l)| l.quantity > 0.0)
        .map(|(i, l)| PackRow { index: i, name: l.description.clone(), quantity: l.quantity, unit: l.unit.clone(), lot: l.lot.clone() })
        .collect()
}

/// A draft delivery from a scanned delivery or sales order number.
fn scanned_delivery(f: Floor, code: &str) -> Result<Id, String> {
    match f.scan(code, ScanWant::Document, None) {
        ScanHit::Document { kind: EntityKind::Delivery, id } => match f.read(|d| d.get::<Delivery>(id).map(|x| (x.status, x.number.clone()))) {
            Some((ShipStatus::Draft, _)) => Ok(id),
            Some((_, n)) => Err(format!("{n} has been shipped or cancelled")),
            None => Err("Delivery not found".into()),
        },
        ScanHit::Document { kind: EntityKind::SalesOrder, id } => f
            .read(|d| d.deliveries.iter().rev().find(|x| x.sales_order_id == Some(id) && x.status == ShipStatus::Draft).map(|x| x.id))
            .ok_or_else(|| format!("{code} has no delivery being prepared: pick it first")),
        _ => Err(format!("{code} is not a delivery or sales order")),
    }
}

#[derive(Clone, PartialEq)]
struct LabelData {
    number: String,
    order: String,
    company: String,
    customer: String,
    address: String,
    carrier: String,
    tracking: String,
    weights: Vec<f64>,
    /// Product, quantity with unit, lot, package number.
    lines: Vec<(String, String, String, usize)>,
}

fn label_data(d: &Database, id: Id) -> Option<LabelData> {
    let x = d.get::<Delivery>(id)?;
    if x.packages.is_empty() {
        return None;
    }
    let mut lines = Vec::new();
    for (n, p) in x.packages.iter().enumerate() {
        for c in &p.contents {
            if let Some(l) = x.lines.get(c.line as usize) {
                lines.push((l.description.clone(), format!("{} {}", fmt::num(c.quantity), l.unit), l.lot.clone(), n + 1));
            }
        }
    }
    let address = if x.ship_address.trim().is_empty() {
        x.customer_id.and_then(|c| d.get::<jerp_core::Customer>(c)).map(|c| c.address.clone()).unwrap_or_default()
    } else {
        x.ship_address.clone()
    };
    let s = &d.settings;
    Some(LabelData {
        number: x.number.clone(),
        order: x.sales_order_id.map(|o| d.title_of(EntityKind::SalesOrder, o)).unwrap_or_default(),
        company: [s.company_name.as_str(), s.address.as_str(), s.city.as_str()].iter().filter(|t| !t.trim().is_empty()).copied().collect::<Vec<_>>().join(", "),
        customer: x.customer_id.map(|c| d.title_of(EntityKind::Customer, c)).unwrap_or_default(),
        address,
        carrier: x.carrier.clone(),
        tracking: x.tracking_number.clone(),
        weights: x.packages.iter().map(|p| p.weight).collect(),
        lines,
    })
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// A Code 128 barcode as SVG (with its quiet zones), empty when `text`
/// cannot be encoded.
fn barcode_svg(text: &str) -> String {
    let Some((bars, width)) = code128::bars(text) else { return String::new() };
    let mut s = format!(r#"<svg class="wh-barcode" viewBox="0 0 {} 50" preserveAspectRatio="none" role="img" aria-label="{}">"#, width + 20, escape(text));
    for (x, w) in bars {
        s += &format!(r#"<rect x="{}" y="0" width="{w}" height="50"/>"#, x + 10);
    }
    s += "</svg>";
    s
}

/// A measure of a package: written without drawing the packages again.
fn size_field(label: &'static str, sizes: RwSignal<Vec<[String; 4]>>, i: usize, j: usize) -> impl IntoView {
    let initial = sizes.with_untracked(|s| s.get(i).map(|m| m[j].clone()).unwrap_or_default());
    view! {
        <label class="wh-field">
            <span>{label}</span>
            <input class="wh-input" type="number" step="any" min="0" prop:value=initial on:input=move |ev| {
                let v = event_target_value(&ev);
                sizes.update_untracked(|s| {
                    if s.len() <= i {
                        s.resize_with(i + 1, Default::default);
                    }
                    s[i][j] = v;
                });
            }/>
        </label>
    }
}

/// The quantities of row `k` of the packing grid (rows × packages), made
/// long enough for `n` packages.
fn grid_row(g: &mut Vec<Vec<f64>>, k: usize, n: usize) -> &mut [f64] {
    if g.len() <= k {
        g.resize_with(k + 1, Vec::new);
    }
    let row = &mut g[k];
    if row.len() < n {
        row.resize(n, 0.0);
    }
    row.as_mut_slice()
}

/// What of row `k` is in package `p`.
fn grid_cell(g: &[Vec<f64>], k: usize, p: usize) -> f64 {
    g.get(k).and_then(|v| v.get(p)).copied().unwrap_or(0.0)
}

#[component]
fn PackFlow(f: Floor) -> impl IntoView {
    let st = f.st;
    let delivery = RwSignal::new(None::<Id>);
    let count = RwSignal::new(1usize);
    // What of each row goes into each package (rows × packages, in the
    // line's unit). A row is in one package, or split over several.
    let packed = RwSignal::new(Vec::<Vec<f64>>::new());
    // The rows split over several packages: a quantity field per package.
    let split = RwSignal::new(Vec::<bool>::new());
    // Weight, length, width and height of each package, as typed (the
    // fields write it without drawing the packages again).
    let sizes = RwSignal::new(Vec::<[String; 4]>::new());
    let rows = Memo::new(move |_| delivery.get().and_then(|id| st.db.with(|d| d.get::<Delivery>(id).map(pack_rows))).unwrap_or_default());
    let head = Memo::new(move |_| {
        let id = delivery.get()?;
        st.db.with(|d| d.get::<Delivery>(id).map(|x| (x.number.clone(), x.customer_id.map(|c| d.title_of(EntityKind::Customer, c)).unwrap_or_default())))
    });
    let labels = Memo::new(move |_| delivery.get().and_then(|id| st.db.with(|d| label_data(d, id))));
    let set_count = move |n: usize| {
        let n = n.clamp(1, 99);
        sizes.update_untracked(|s| s.resize_with(n, Default::default));
        // What was in a package taken away goes into the last one left.
        packed.update(|g| {
            for row in g.iter_mut() {
                let gone: f64 = row.iter().skip(n).sum();
                row.resize(n, 0.0);
                row[n - 1] = round4(row[n - 1] + gone);
            }
        });
        count.set(n);
    };
    let load = move |id: Id| {
        let Some((rows, packages, number)) = f.read(|d| d.get::<Delivery>(id).map(|x| (pack_rows(x), x.packages.clone(), x.number.clone()))) else { return };
        let n = packages.len().max(1);
        let text = |x: f64| if x > 0.0 { qty_text(x) } else { String::new() };
        sizes.set((0..n).map(|i| packages.get(i).map(|p| [p.weight, p.length, p.width, p.height].map(text)).unwrap_or_default()).collect());
        let mut grid: Vec<Vec<f64>> = Vec::with_capacity(rows.len());
        let mut parts = Vec::with_capacity(rows.len());
        for r in &rows {
            let mut v: Vec<f64> = packages
                .iter()
                .map(|p| round4(p.contents.iter().filter(|c| c.line as usize == r.index).map(|c| c.quantity).sum::<f64>()))
                .collect();
            v.resize(n, 0.0);
            // Not packed yet: all of it into the first package.
            if v.iter().all(|q| *q <= 0.0) {
                v[0] = r.quantity;
            }
            let used = v.iter().filter(|q| **q > 0.0).count();
            parts.push(used > 1 || (v.iter().sum::<f64>() - r.quantity).abs() > 1e-9);
            grid.push(v);
        }
        packed.set(grid);
        split.set(parts);
        count.set(n);
        delivery.set(Some(id));
        f.say(true, format!("{number}: put the goods in packages"));
    };
    let on_scan = move |code: String| match scanned_delivery(f, &code) {
        Ok(id) => load(id),
        Err(e) => f.say(false, e),
    };
    // A row into one package, or split over several (the quantities stay
    // where they are; back to one package: into the one holding most).
    let toggle_split = move |k: usize, whole: f64| {
        let on = !split.with_untracked(|s| s.get(k).copied().unwrap_or(false));
        if !on {
            let n = count.get_untracked();
            packed.update(|g| {
                let row = grid_row(g, k, n);
                let most = (0..row.len()).max_by(|a, b| row[*a].total_cmp(&row[*b])).unwrap_or(0);
                row.fill(0.0);
                row[most] = whole;
            });
        }
        split.update(|s| {
            if s.len() <= k {
                s.resize(k + 1, false);
            }
            s[k] = on;
        });
    };
    let save = move || {
        let Some(id) = delivery.get_untracked() else { return };
        let n = count.get_untracked();
        let num = |s: &String| parse_qty(s).unwrap_or(0.0);
        let mut packages: Vec<Package> = sizes.with_untracked(|s| {
            (0..n)
                .map(|i| {
                    let m = s.get(i).cloned().unwrap_or_default();
                    Package { weight: num(&m[0]), length: num(&m[1]), width: num(&m[2]), height: num(&m[3]), contents: Vec::new() }
                })
                .collect()
        });
        let grid = packed.get_untracked();
        for (k, r) in rows.get_untracked().iter().enumerate() {
            let mut total = 0.0;
            for (p, package) in packages.iter_mut().enumerate() {
                let q = round4(grid_cell(&grid, k, p));
                if q > 0.0 {
                    total += q;
                    package.contents.push(PackedItem { line: r.index as u32, quantity: q });
                }
            }
            if total > r.quantity + 1e-9 {
                return f.say(false, format!("{}: {} packed, but {} {} are on the delivery", r.name, fmt::num(total), fmt::num(r.quantity), r.unit));
            }
        }
        f.act(WarehouseAction::Pack { delivery_id: id, packages }, |_| ());
    };
    view! {
        <section class="wh-flow">
            {scan_box(f, "Scan a delivery or sales order", on_scan)}
            {move || head.get().map(|(number, customer)| view! {
                <div class="wh-doc"><strong>{number}</strong><span>{customer}</span></div>
                <div class="wh-stepper">
                    <span>"Packages"</span>
                    <button class="wh-btn" aria-label="Fewer packages" on:click=move |_| set_count(count.get_untracked().saturating_sub(1))>"−"</button>
                    <strong>{move || count.get()}</strong>
                    <button class="wh-btn" aria-label="More packages" on:click=move |_| set_count(count.get_untracked() + 1)>"+"</button>
                </div>
                <table class="wh-table">
                    <thead><tr><th>"Product"</th><th class="num">"Quantity"</th><th>"Package"</th><th></th></tr></thead>
                    <tbody>
                        {move || rows.get().into_iter().enumerate().map(|(k, r)| {
                            let whole = r.quantity;
                            let unit = r.unit.clone();
                            let is_split = move || split.with(|s| s.get(k).copied().unwrap_or(false));
                            view! {
                                <tr>
                                    <td>{r.name}{(!r.lot.is_empty()).then(|| format!(" · {}", r.lot))}</td>
                                    <td class="num">{fmt::num(r.quantity)}" "{r.unit}</td>
                                    <td>
                                        <div class="wh-pkgs">
                                            {move || {
                                                let n = count.get();
                                                if is_split() {
                                                    // Quantities per package: the fields are not drawn again while typing.
                                                    (0..n).map(|p| {
                                                        let initial = packed.with_untracked(|g| grid_cell(g, k, p));
                                                        let value = if initial > 0.0 { qty_text(initial) } else { String::new() };
                                                        view! {
                                                            <label class="wh-pkg-qty">
                                                                <small>{format!("Package {}", p + 1)}</small>
                                                                <input class="wh-input" type="number" step="any" min="0"
                                                                    prop:value=value
                                                                    on:input=move |ev| {
                                                                        let q = parse_qty(&event_target_value(&ev)).unwrap_or(0.0);
                                                                        packed.update(|g| {
                                                                            grid_row(g, k, p + 1)[p] = q;
                                                                        });
                                                                    }/>
                                                            </label>
                                                        }
                                                    }).collect_view().into_any()
                                                } else {
                                                    (0..n).map(|p| {
                                                        let holds = move || packed.with(|g| grid_cell(g, k, p) > 0.0);
                                                        view! {
                                                        <button class=move || if holds() { "wh-pkg on" } else { "wh-pkg" }
                                                            on:click=move |_| packed.update(|g| {
                                                                let row = grid_row(g, k, n);
                                                                row.fill(0.0);
                                                                row[p] = whole;
                                                            })>
                                                            {p + 1}
                                                        </button>
                                                        }
                                                    }).collect_view().into_any()
                                                }
                                            }}
                                        </div>
                                        {move || is_split().then(|| {
                                            let total = packed.with(|g| g.get(k).map(|v| v.iter().sum::<f64>()).unwrap_or(0.0));
                                            let text = format!("{} of {} {} packed", fmt::num(round4(total)), fmt::num(whole), unit);
                                            let class = if (total - whole).abs() > 1e-9 { "wh-warn" } else { "muted" };
                                            view! { <small class=class>{text}</small> }
                                        })}
                                    </td>
                                    <td>
                                        <button class="wh-btn" on:click=move |_| toggle_split(k, whole)>
                                            {move || if is_split() { "One package" } else { "Split" }}
                                        </button>
                                    </td>
                                </tr>
                            }
                        }).collect_view()}
                    </tbody>
                </table>
                <div class="wh-list">
                    {move || {
                        delivery.track();
                        (0..count.get()).map(|i| view! {
                            <div class="wh-fields wh-package">
                                <strong>{format!("Package {}", i + 1)}</strong>
                                {size_field("Weight (kg)", sizes, i, 0)}
                                {size_field("Length (cm)", sizes, i, 1)}
                                {size_field("Width (cm)", sizes, i, 2)}
                                {size_field("Height (cm)", sizes, i, 3)}
                            </div>
                        }).collect_view()
                    }}
                </div>
                <div class="wh-actions">
                    <button class="wh-go" on:click=move |_| save()><Icon name="box"/>"Save packages"</button>
                    <button class="wh-btn" disabled=move || labels.with(Option::is_none) on:click=move |_| api::print()><Icon name="printer"/>"Print labels and slip"</button>
                </div>
            })}
            {move || labels.get().map(|l| {
                let n = l.weights.len();
                let code = barcode_svg(&l.number);
                view! {
                    <div class="wh-print">
                        {l.weights.iter().enumerate().map(|(i, w)| view! {
                            <div class="wh-label">
                                <div class="small">"From: "{l.company.clone()}</div>
                                <div class="wh-label-to">
                                    <div class="small">"Ship to"</div>
                                    <strong>{l.customer.clone()}</strong>
                                    <div class="wh-address">{l.address.clone()}</div>
                                </div>
                                <div class="wh-label-row">
                                    <strong>{format!("Package {} of {n}", i + 1)}</strong>
                                    <span>{if *w > 0.0 { format!("{} kg", fmt::num(*w)) } else { String::new() }}</span>
                                </div>
                                <div>{l.number.clone()}" · "{l.order.clone()}</div>
                                {(!l.tracking.is_empty()).then(|| view! { <div>{l.carrier.clone()}" "{l.tracking.clone()}</div> })}
                                <div class="wh-code" inner_html=code.clone()></div>
                            </div>
                        }).collect_view()}
                        <div class="wh-slip">
                            <h2>"Packing slip "{l.number.clone()}</h2>
                            <p>{l.customer.clone()}<br/>{l.address.clone()}</p>
                            <table>
                                <thead><tr><th>"Product"</th><th>"Quantity"</th><th>"Lot"</th><th>"Package"</th></tr></thead>
                                <tbody>
                                    {l.lines.iter().map(|(name, q, lot, p)| view! {
                                        <tr><td>{name.clone()}</td><td>{q.clone()}</td><td>{lot.clone()}</td><td>{format!("{p} of {n}")}</td></tr>
                                    }).collect_view()}
                                </tbody>
                            </table>
                        </div>
                    </div>
                }
            })}
        </section>
    }
}

// ───────────────────────────── ship ─────────────────────────────

#[component]
fn ShipFlow(f: Floor) -> impl IntoView {
    let st = f.st;
    let delivery = RwSignal::new(None::<Id>);
    let carrier = RwSignal::new(String::new());
    let tracking = RwSignal::new(String::new());
    let head = Memo::new(move |_| {
        let id = delivery.get()?;
        st.db.with(|d| {
            d.get::<Delivery>(id).map(|x| {
                let what = format!("{} lines · {} packages", x.lines.iter().filter(|l| l.quantity > 0.0).count(), x.packages.len());
                (x.number.clone(), x.customer_id.map(|c| d.title_of(EntityKind::Customer, c)).unwrap_or_default(), what)
            })
        })
    });
    let on_scan = move |code: String| {
        if delivery.with_untracked(Option::is_some) && !matches!(f.scan(&code, ScanWant::Document, None), ScanHit::Document { .. }) {
            f.say(true, format!("Tracking number {code}"));
            tracking.set(code);
            return;
        }
        match scanned_delivery(f, &code) {
            Ok(id) => {
                if let Some((c, t, n)) = f.read(|d| d.get::<Delivery>(id).map(|x| (x.carrier.clone(), x.tracking_number.clone(), x.number.clone()))) {
                    carrier.set(c);
                    tracking.set(t);
                    delivery.set(Some(id));
                    f.say(true, format!("{n}: enter the carrier, scan the tracking number"));
                }
            }
            Err(e) => f.say(false, e),
        }
    };
    let ship = move || {
        let Some(id) = delivery.get_untracked() else { return };
        let action = WarehouseAction::Ship { delivery_id: id, carrier: carrier.get_untracked(), tracking_number: tracking.get_untracked() };
        f.act(action, move |_| delivery.set(None));
    };
    view! {
        <section class="wh-flow">
            {scan_box(f, "Scan a delivery, then the tracking number", on_scan)}
            {move || head.get().map(|(number, customer, what)| view! {
                <div class="wh-doc"><strong>{number}</strong><span>{customer}</span><small>{what}</small></div>
                <div class="wh-fields">
                    {text_field("Carrier", carrier)}
                    {text_field("Tracking number", tracking)}
                </div>
                <div class="wh-actions">
                    <button class="wh-go" on:click=move |_| ship()><Icon name="truck"/>"Ship"</button>
                    <button class="wh-btn" on:click=move |_| delivery.set(None)>"Cancel"</button>
                </div>
            })}
        </section>
    }
}

// ───────────────────────────── transfer ─────────────────────────────

/// Where a product is in a warehouse (out of quarantine): lot, bin, quantity.
fn places_of(d: &Database, product: Id, warehouse: Id) -> Vec<(String, String, f64)> {
    d.lots(Some(product), Some(warehouse)).into_iter().filter(|r| r.bin != QUARANTINE_BIN && r.quantity > 0.0).map(|r| (r.lot, r.bin, r.quantity)).collect()
}

/// A line of a transfer being scanned.
#[derive(Clone, PartialEq)]
struct MoveItem {
    product_id: Id,
    name: String,
    lot: String,
    from_bin: String,
    quantity: f64,
}

#[component]
fn TransferFlow(f: Floor) -> impl IntoView {
    let st = f.st;
    let doc = RwSignal::new(None::<Id>);
    let to = RwSignal::new(None::<Id>);
    let to_bin = RwSignal::new(String::new());
    let items = RwSignal::new(Vec::<MoveItem>::new());
    // The product being scanned (product, name, tracking), with its lot or
    // serial numbers, the bin it is taken from and the quantity.
    let current = RwSignal::new(None::<(Id, String, Tracking)>);
    let lot = RwSignal::new(String::new());
    let from_bin = RwSignal::new(String::new());
    let qty = RwSignal::new(String::new());
    let targets = Memo::new(move |_| {
        let here = f.wh.get();
        st.db.with(|d| d.warehouses.iter().filter(|w| Some(w.id) != here).map(|w| (w.id, w.name.clone())).collect::<Vec<_>>())
    });
    let places = Memo::new(move |_| {
        let (Some((pid, ..)), Some(wh)) = (current.get(), f.wh.get()) else { return Vec::new() };
        st.db.with(|d| places_of(d, pid, wh))
    });
    let head = Memo::new(move |_| {
        let id = doc.get()?;
        st.db.with(|d| {
            d.get::<Transfer>(id).map(|t| {
                let wh = |w: Option<Id>| w.map(|w| d.title_of(EntityKind::Warehouse, w)).unwrap_or_default();
                let lines = t.lines.iter().filter_map(|l| Some(format!("{} {}", fmt::num(l.quantity), product_name(d, l.product_id?)))).collect::<Vec<_>>().join(", ");
                (t.number.clone(), format!("{} → {}", wh(t.from_warehouse_id), wh(t.to_warehouse_id)), lines, t.status, d.settings.transfers_in_transit)
            })
        })
    });
    // Add goods to the list (the same product, lot and bin add up); the
    // quantity now on the list.
    let add = move |it: MoveItem| -> f64 {
        let mut total = it.quantity;
        items.update(|v| match v.iter_mut().find(|x| x.product_id == it.product_id && x.lot == it.lot && x.from_bin == it.from_bin) {
            Some(x) => {
                x.quantity = round4(x.quantity + it.quantity);
                total = x.quantity;
            }
            None => v.push(it),
        });
        total
    };
    // A product, lot or serial number scanned: what to take, from where.
    let pick_up = move |pid: Id, scanned_lot: Option<String>, per_scan: f64| {
        let Some(wh) = f.warehouse() else { return f.say(false, "Choose the warehouse first") };
        let (name, tracking, rows) = f.read(|d| (product_name(d, pid), tracking_of(d, pid), places_of(d, pid, wh)));
        // Goods without lots and bins: on the list straight away.
        if tracking == Tracking::None && rows.iter().all(|r| r.1.is_empty()) {
            let total = add(MoveItem { product_id: pid, name: name.clone(), lot: String::new(), from_bin: String::new(), quantity: per_scan });
            current.set(None);
            return f.say(true, format!("{name}: {}", qty_text(total)));
        }
        let wanted = scanned_lot.unwrap_or_default();
        let best = rows
            .iter()
            .filter(|r| wanted.is_empty() || r.0.eq_ignore_ascii_case(&wanted))
            .max_by(|a, b| a.2.total_cmp(&b.2));
        from_bin.set(best.map(|r| r.1.clone()).unwrap_or_default());
        let ask = match tracking {
            Tracking::Serial => {
                lot.set(wanted.clone());
                qty.set(if wanted.is_empty() { String::new() } else { "1".into() });
                "scan each serial number"
            }
            Tracking::Lot => {
                lot.set(best.map(|r| r.0.clone()).unwrap_or(wanted));
                qty.set(qty_text(per_scan));
                "check the lot and bin"
            }
            Tracking::None => {
                lot.set(String::new());
                qty.set(qty_text(per_scan));
                "check the bin"
            }
        };
        if best.is_none() {
            f.say(false, format!("No {name} here out of quarantine"));
        } else {
            f.say(true, format!("{name}: {ask}, then Add"));
        }
        current.set(Some((pid, name, tracking)));
    };
    let on_scan = move |code: String| {
        let cur = current.get_untracked();
        match f.scan(&code, ScanWant::Any, cur.as_ref().map(|c| c.0)) {
            ScanHit::Document { kind: EntityKind::Transfer, id } => {
                current.set(None);
                doc.set(Some(id));
                f.say(true, f.read(|d| d.title_of(EntityKind::Transfer, id)));
            }
            // The same product again: one more.
            ScanHit::Product { id, per_scan } if cur.as_ref().is_some_and(|c| c.0 == id && c.2 == Tracking::None) => {
                qty.set(qty_text(parse_qty(&qty.get_untracked()).unwrap_or(0.0) + per_scan));
                f.say(true, format!("{} to move", qty.get_untracked()));
            }
            ScanHit::Product { id, per_scan } => pick_up(id, None, per_scan),
            // The next serial number of the product being scanned.
            ScanHit::Lot { product_id, lot: l, serial: true } if cur.as_ref().is_some_and(|c| c.0 == product_id) => {
                if serials(&lot.get_untracked()).iter().any(|s| s.eq_ignore_ascii_case(&l)) {
                    return f.say(false, format!("Serial number {l} was scanned already"));
                }
                lot.update(|x| {
                    if !x.trim().is_empty() {
                        x.push_str(", ");
                    }
                    x.push_str(&l);
                });
                let n = serials(&lot.get_untracked()).len();
                qty.set(n.to_string());
                f.say(true, format!("Serial number {l} ({n} scanned)"));
            }
            ScanHit::Lot { product_id, lot: l, .. } => pick_up(product_id, Some(l), 1.0),
            ScanHit::Bin { bin: b, .. } if cur.is_some() => {
                f.say(true, format!("From {}", place(&b)));
                from_bin.set(b);
            }
            _ => f.say(false, format!("{code} is not a product, lot or transfer")),
        }
    };
    let add_current = move || {
        let Some((pid, name, tracking)) = current.get_untracked() else { return };
        let Some(q) = parse_qty(&qty.get_untracked()).filter(|q| *q > 0.0) else {
            return f.say(false, "Enter the quantity to move");
        };
        let l = lot.get_untracked().trim().to_string();
        if tracking != Tracking::None && l.is_empty() {
            return f.say(false, format!("{name}: scan the lot or serial number"));
        }
        let total = add(MoveItem { product_id: pid, name: name.clone(), lot: l, from_bin: from_bin.get_untracked().trim().to_string(), quantity: q });
        current.set(None);
        f.say(true, format!("{name}: {} to move", qty_text(total)));
    };
    let send = move || {
        let (Some(from), Some(dest)) = (f.warehouse(), to.get_untracked()) else {
            return f.say(false, "Choose where the goods go");
        };
        if current.with_untracked(Option::is_some) {
            return f.say(false, "Add the product being scanned first, or cancel it");
        }
        let bin = to_bin.get_untracked().trim().to_string();
        let lines: Vec<TransferLine> = items
            .get_untracked()
            .into_iter()
            .map(|i| TransferLine { product_id: Some(i.product_id), quantity: i.quantity, lot: i.lot, from_bin: i.from_bin, to_bin: bin.clone() })
            .collect();
        f.act(WarehouseAction::Transfer { from_warehouse_id: from, to_warehouse_id: dest, lines }, move |_| items.set(Vec::new()));
    };
    let finish = move |ship: bool| {
        let Some(id) = doc.get_untracked() else { return };
        let cmd = if ship { Command::ShipTransfer { id } } else { Command::CompleteTransfer { id } };
        f.run(cmd, move |_| doc.set(None));
    };
    view! {
        <section class="wh-flow">
            {scan_box(f, "Scan the goods to move, or a transfer", on_scan)}
            {move || match head.get() {
                Some((number, route, lines, status, in_transit)) => view! {
                    <div class="wh-doc"><strong>{number}</strong><span>{route}</span><small>{status.as_str()}</small></div>
                    <p>{lines}</p>
                    <div class="wh-actions">
                        {match status {
                            TransferStatus::Draft if in_transit => Some(view! { <button class="wh-go" on:click=move |_| finish(true)><Icon name="truck"/>"Ship"</button> }.into_any()),
                            TransferStatus::Draft => Some(view! { <button class="wh-go" on:click=move |_| finish(false)><Icon name="check"/>"Move now"</button> }.into_any()),
                            TransferStatus::InTransit => Some(view! { <button class="wh-go" on:click=move |_| finish(false)><Icon name="download"/>"Receive"</button> }.into_any()),
                            TransferStatus::Done | TransferStatus::Cancelled => None,
                        }}
                        <button class="wh-btn" on:click=move |_| doc.set(None)>"Back"</button>
                    </div>
                }.into_any(),
                None => view! {
                    {move || current.get().map(|(_, name, tracking)| view! {
                        <div class="wh-card">
                            <div class="wh-big">{name}</div>
                            <p class="muted">"Take from:"</p>
                            <div class="wh-list">
                                {move || places.get().into_iter().map(|(l, b, q)| {
                                    let (l2, b2) = (l.clone(), b.clone());
                                    let at = place(&b);
                                    let lot_text = if l.is_empty() { String::new() } else { format!("Lot {l}") };
                                    let serial = tracking == Tracking::Serial;
                                    view! {
                                        <button class=move || if from_bin.get() == b2 && (serial || lot.get() == l2) { "wh-row on" } else { "wh-row" }
                                            on:click=move |_| {
                                                from_bin.set(b.clone());
                                                if !serial {
                                                    lot.set(l.clone());
                                                }
                                            }>
                                            <strong>{at}</strong>
                                            <span>{lot_text}</span>
                                            <small>{fmt::num(q)}</small>
                                        </button>
                                    }
                                }).collect_view()}
                            </div>
                            <div class="wh-fields">
                                {(tracking != Tracking::None).then(|| text_field(if tracking == Tracking::Serial { "Serial numbers" } else { "Lot" }, lot))}
                                {text_field("From bin", from_bin)}
                                {number_field("Quantity", qty)}
                            </div>
                            <div class="wh-actions">
                                <button class="wh-go" on:click=move |_| add_current()><Icon name="check"/>"Add"</button>
                                <button class="wh-btn" on:click=move |_| current.set(None)>"Cancel"</button>
                            </div>
                        </div>
                    })}
                    <div class="wh-fields">
                        <label class="wh-field">
                            <span>"To warehouse"</span>
                            <select class="wh-select" on:change=move |ev| to.set(event_target_value(&ev).parse::<Id>().ok())>
                                <option value="" prop:selected=move || to.get().is_none()>"Choose…"</option>
                                {move || targets.get().into_iter().map(|(id, name)| view! {
                                    <option value=id.to_string() prop:selected=move || to.get() == Some(id)>{name}</option>
                                }).collect_view()}
                            </select>
                        </label>
                        {text_field("To bin", to_bin)}
                    </div>
                    <table class="wh-table">
                        <tbody>
                            {move || items.get().into_iter().enumerate().map(|(k, i)| {
                                let lot_text = if i.lot.is_empty() { String::new() } else { format!("Lot {}", i.lot) };
                                view! {
                                    <tr>
                                        <td>{i.name}</td>
                                        <td>{lot_text}</td>
                                        <td>{place(&i.from_bin)}</td>
                                        <td class="num"><strong>{fmt::num(i.quantity)}</strong></td>
                                        <td class="num">
                                            <button class="wh-btn" aria-label="Remove" on:click=move |_| items.update(|v| {
                                                if k < v.len() {
                                                    v.remove(k);
                                                }
                                            })><Icon name="x"/></button>
                                        </td>
                                    </tr>
                                }
                            }).collect_view()}
                        </tbody>
                    </table>
                    <div class="wh-actions">
                        <button class="wh-go" on:click=move |_| send()><Icon name="arrows"/>"Move the goods"</button>
                    </div>
                }.into_any(),
            }}
        </section>
    }
}

// ───────────────────────────── count ─────────────────────────────

#[component]
fn CountFlow(f: Floor) -> impl IntoView {
    let st = f.st;
    let count = RwSignal::new(None::<Id>);
    // Code, product, name, lot.
    let item = RwSignal::new(None::<(String, Id, String, String)>);
    let qty = RwSignal::new(String::new());
    let bin = RwSignal::new(String::new());
    let zero = RwSignal::new(true);
    // A code that is no bin yet: counted as a new bin once confirmed.
    let new_bin = RwSignal::new(None::<String>);
    let head = Memo::new(move |_| {
        let id = count.get()?;
        st.db.with(|d| d.get::<StockCount>(id).filter(|c| c.status == CountStatus::Counting).map(|c| (c.number.clone(), c.bin.clone())))
    });
    let counted = Memo::new(move |_| {
        let Some(id) = count.get() else { return Vec::new() };
        st.db.with(|d| {
            d.get::<StockCount>(id)
                .map(|c| {
                    c.lines
                        .iter()
                        .filter_map(|l| {
                            let q = l.counted?;
                            let pid = l.product_id?;
                            Some((product_name(d, pid), l.lot.clone(), l.bin.clone(), q, product_unit(d, pid)))
                        })
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        })
    });
    let begin = move |b: String| {
        let Some(wh) = f.warehouse() else { return f.say(false, "Choose the warehouse first") };
        let b2 = b.clone();
        f.act(WarehouseAction::StartCount { warehouse_id: wh, bin: b }, move |o| {
            if o.id.is_some() {
                count.set(o.id);
                bin.set(b2);
                item.set(None);
            }
        });
    };
    // A new bin confirmed: start counting it, or count in it.
    let use_new_bin = move |b: String| {
        new_bin.set(None);
        if count.get_untracked().is_none() {
            begin(b);
        } else {
            f.say(true, format!("Counting new bin {b}"));
            bin.set(b);
        }
    };
    let ask_new_bin = move |code: String| {
        f.say(true, format!("New bin {code}? Confirm, or scan it again"));
        new_bin.set(Some(code));
    };
    let on_scan = move |code: String| {
        // Scanning the code of a new bin again confirms it.
        if let Some(b) = new_bin.get_untracked() {
            new_bin.set(None);
            if b.eq_ignore_ascii_case(&code) {
                return use_new_bin(b);
            }
        }
        let Some(id) = count.get_untracked() else {
            return match f.scan(&code, ScanWant::Any, None) {
                ScanHit::Bin { bin, .. } => begin(bin),
                ScanHit::Unknown => ask_new_bin(code),
                ScanHit::Document { kind: EntityKind::StockCount, id } => match f.read(|d| d.get::<StockCount>(id).map(|c| (c.status, c.bin.clone()))) {
                    Some((CountStatus::Counting, b)) => {
                        count.set(Some(id));
                        bin.set(b);
                        f.say(true, "Scan the goods");
                    }
                    _ => f.say(false, "This count is closed"),
                },
                _ => f.say(false, format!("{code} is not a known bin: scan the bin to count")),
            };
        };
        let pid = item.with_untracked(|i| i.as_ref().map(|i| i.1));
        match f.scan(&code, ScanWant::Any, pid) {
            ScanHit::Product { id: p, .. } => {
                if item.with_untracked(|i| i.as_ref().is_some_and(|i| i.0 == code && i.3.is_empty())) {
                    qty.set(qty_text(parse_qty(&qty.get_untracked()).unwrap_or(0.0) + 1.0));
                    return f.say(true, format!("{} counted", qty.get_untracked()));
                }
                let (name, tracked) = f.read(|d| (product_name(d, p), tracking_of(d, p)));
                let lot_hint = if tracked == Tracking::None { "" } else { " (scan its lot too)" };
                f.say(true, format!("{name}: enter how many there are{lot_hint}"));
                qty.set("1".into());
                item.set(Some((code, p, name, String::new())));
            }
            ScanHit::Lot { product_id, lot, serial } => {
                let (name, code) = f.read(|d| (product_name(d, product_id), product_code(d, product_id)));
                f.say(true, format!("{name}, {} {lot}", if serial { "serial number" } else { "lot" }));
                qty.set("1".into());
                item.set(Some((code, product_id, name, lot)));
            }
            ScanHit::Bin { bin: b, .. } => {
                let fixed = f.read(|d| d.get::<StockCount>(id).map(|c| c.bin.clone())).unwrap_or_default();
                if fixed.is_empty() {
                    f.say(true, format!("Counting bin {b}"));
                    bin.set(b);
                } else if fixed.eq_ignore_ascii_case(&b) {
                    f.say(true, format!("Counting bin {b}"));
                } else {
                    f.say(false, format!("This count is for bin {fixed} only"));
                }
            }
            _ if item.with_untracked(|i| i.as_ref().is_some_and(|i| i.3.is_empty())) && pid.is_some_and(|p| f.read(|d| tracking_of(d, p)) != Tracking::None) => {
                // A lot label not known yet for the scanned product.
                item.update(|i| {
                    if let Some(i) = i {
                        i.3 = code.clone();
                    }
                });
                f.say(true, format!("Lot {code}"));
            }
            ScanHit::Unknown if f.read(|d| d.get::<StockCount>(id).is_some_and(|c| c.bin.is_empty())) => ask_new_bin(code),
            _ => f.say(false, format!("{code} is not a product, lot or bin")),
        }
    };
    let save = move || {
        let (Some(id), Some((code, _, _, lot))) = (count.get_untracked(), item.get_untracked()) else { return };
        let Some(q) = parse_qty(&qty.get_untracked()) else { return f.say(false, "Enter how many there are") };
        f.act(WarehouseAction::CountItem { count_id: id, code, lot, bin: bin.get_untracked(), quantity: q }, move |_| item.set(None));
    };
    let finish = move || {
        let Some(id) = count.get_untracked() else { return };
        f.act(WarehouseAction::FinishCount { count_id: id, missing_are_zero: zero.get_untracked() }, move |_| count.set(None));
    };
    view! {
        <section class="wh-flow">
            {scan_box(f, "Scan the bin, then each product", on_scan)}
            {move || new_bin.get().map(|b| {
                let again = b.clone();
                view! {
                    <div class="wh-card">
                        <div class="wh-big">{format!("New bin {b}?")}</div>
                        <p class="muted">"No goods were ever booked into this bin. Count it as a new bin?"</p>
                        <div class="wh-actions">
                            <button class="wh-go" on:click=move |_| use_new_bin(again.clone())><Icon name="check"/>"Yes, a new bin"</button>
                            <button class="wh-btn" on:click=move |_| new_bin.set(None)>"No"</button>
                        </div>
                    </div>
                }
            })}
            {move || match head.get() {
                None => view! {
                    <div class="wh-actions">
                        <button class="wh-btn" on:click=move |_| begin(String::new())>"Count the whole warehouse"</button>
                    </div>
                }.into_any(),
                Some((number, fixed)) => view! {
                    <div class="wh-doc"><strong>{number}</strong><span>{if fixed.is_empty() { "Whole warehouse".to_string() } else { format!("Bin {fixed}") }}</span></div>
                    {move || item.get().map(|(_, _, name, lot)| view! {
                        <div class="wh-card">
                            <div class="wh-big">{name}</div>
                            {(!lot.is_empty()).then(|| view! { <p>"Lot "{lot.clone()}</p> })}
                            <div class="wh-fields">
                                {number_field("Counted", qty)}
                                {text_field("Bin", bin)}
                            </div>
                            <div class="wh-actions">
                                <button class="wh-go" on:click=move |_| save()><Icon name="check"/>"Save"</button>
                                <button class="wh-btn" on:click=move |_| item.set(None)>"Cancel"</button>
                            </div>
                        </div>
                    })}
                    <table class="wh-table">
                        <thead><tr><th>"Counted"</th><th>"Lot"</th><th>"Bin"</th><th class="num">"Quantity"</th></tr></thead>
                        <tbody>
                            {move || counted.get().into_iter().map(|(name, lot, b, q, unit)| view! {
                                <tr><td>{name}</td><td>{lot}</td><td>{b}</td><td class="num">{fmt::num(q)}" "{unit}</td></tr>
                            }).collect_view()}
                        </tbody>
                    </table>
                    <label class="wh-check">
                        <input type="checkbox" prop:checked=move || zero.get() on:change=move |ev| zero.set(event_target_checked(&ev))/>
                        <span>"What was not scanned is not there"</span>
                    </label>
                    <div class="wh-actions">
                        <button class="wh-go" on:click=move |_| finish()><Icon name="check-circle"/>"Finish and book the count"</button>
                        <button class="wh-btn" on:click=move |_| count.set(None)>"Pause"</button>
                    </div>
                }.into_any(),
            }}
        </section>
    }
}

// ───────────────────────────── returns ─────────────────────────────

#[component]
fn ReturnsFlow(f: Floor) -> impl IntoView {
    let st = f.st;
    let ret = RwSignal::new(None::<Id>);
    let bin = RwSignal::new(String::new());
    let head = Memo::new(move |_| {
        let id = ret.get()?;
        st.db.with(|d| {
            d.get::<ReturnOrder>(id).map(|r| {
                let lines = r
                    .lines
                    .iter()
                    .filter_map(|l| Some(format!("{} {} {}", fmt::num(l.quantity), l.unit, product_name(d, l.product_id?))))
                    .collect::<Vec<_>>()
                    .join(", ");
                // Still in quarantine from this return.
                let held: f64 = d.stock_moves.iter().filter(|m| m.bin == QUARANTINE_BIN && m.lot.is_empty() && m.reference == r.number).map(|m| m.quantity).sum();
                let customer = r.customer_id.map(|c| d.title_of(EntityKind::Customer, c)).unwrap_or_default();
                (r.number.clone(), customer, r.reason.clone(), lines, r.status, round4(held))
            })
        })
    });
    let on_scan = move |code: String| match f.scan(&code, ScanWant::Any, None) {
        ScanHit::Document { kind: EntityKind::ReturnOrder, id } => {
            ret.set(Some(id));
            bin.set(String::new());
            f.say(true, format!("{}: inspect the goods", f.read(|d| d.title_of(EntityKind::ReturnOrder, id))));
        }
        ScanHit::Bin { bin: b, .. } if ret.with_untracked(Option::is_some) => {
            f.say(true, format!("Into bin {b}"));
            bin.set(b);
        }
        ScanHit::Unknown if ret.with_untracked(Option::is_some) => {
            f.say(true, format!("Into bin {code}"));
            bin.set(code);
        }
        _ => f.say(false, format!("{code} is not a return")),
    };
    let inspect = move |disposition: ReturnDisposition| {
        let Some(id) = ret.get_untracked() else { return };
        f.act(WarehouseAction::InspectReturn { return_id: id, disposition, bin: bin.get_untracked() }, |_| ());
    };
    let release = move |restock: bool| {
        let Some(id) = ret.get_untracked() else { return };
        f.act(WarehouseAction::ReleaseReturn { return_id: id, restock, bin: bin.get_untracked() }, |_| ());
    };
    view! {
        <section class="wh-flow">
            {scan_box(f, "Scan a return, then a bin to restock into", on_scan)}
            {move || head.get().map(|(number, customer, reason, lines, status, held)| view! {
                <div class="wh-doc"><strong>{number}</strong><span>{customer}</span><small>{status.as_str()}</small></div>
                <p>{lines}</p>
                {(!reason.is_empty()).then(|| view! { <p class="muted">"Reason: "{reason.clone()}</p> })}
                <div class="wh-fields">{text_field("Bin", bin)}</div>
                {match status {
                    ReturnStatus::Draft => Some(view! {
                        <div class="wh-actions">
                            <button class="wh-go" on:click=move |_| inspect(ReturnDisposition::Restock)><Icon name="check"/>"Good: back into stock"</button>
                            <button class="wh-btn" on:click=move |_| inspect(ReturnDisposition::Quarantine)><Icon name="shield"/>"Quarantine"</button>
                            <button class="wh-btn" on:click=move |_| inspect(ReturnDisposition::Scrap)><Icon name="trash"/>"Scrap"</button>
                        </div>
                    }.into_any()),
                    _ if held > 0.0 => Some(view! {
                        <div class="wh-hint">{format!("{} in quarantine", fmt::num(held))}</div>
                        <div class="wh-actions">
                            <button class="wh-go" on:click=move |_| release(true)><Icon name="check"/>"Release into stock"</button>
                            <button class="wh-btn" on:click=move |_| release(false)><Icon name="trash"/>"Scrap"</button>
                        </div>
                    }.into_any()),
                    _ => None,
                }}
            })}
        </section>
    }
}
