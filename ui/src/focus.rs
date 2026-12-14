//! Keyboard focus handling for dialogs (record drawer, modals).
//!
//! `trap(node)` — call it while building a dialog — does three things:
//! remembers the element that had focus, moves focus into the dialog once
//! it is mounted, and keeps Tab / Shift+Tab cycling inside it (attach the
//! returned handler with `on:keydown`). When the dialog is disposed, focus
//! returns to the remembered element.
//!
//! The remembered element lives in a plain thread-local keyed by a number,
//! not in a signal: cleanup runs while the component is being disposed, so
//! it must not touch reactive state.

use std::cell::{Cell, RefCell};

use leptos::html::ElementType;
use leptos::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::{Element, HtmlElement};

thread_local! {
    static SAVED: RefCell<Vec<(u64, Element)>> = const { RefCell::new(Vec::new()) };
    static NEXT: Cell<u64> = const { Cell::new(1) };
}

const TABBABLE: &str = "a[href], button:not([disabled]), input:not([disabled]):not([type=hidden]), \
    select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex=\"-1\"])";
const FIELDS: &str = "input:not([disabled]):not([readonly]):not([type=hidden]), select:not([disabled]), textarea:not([disabled]):not([readonly])";

fn document() -> web_sys::Document {
    web_sys::window().and_then(|w| w.document()).expect("document")
}

fn focus_el(el: &Element) {
    if let Some(h) = el.dyn_ref::<HtmlElement>() {
        let opts = web_sys::FocusOptions::new();
        opts.set_prevent_scroll(true);
        let _ = h.focus_with_options(&opts);
    }
}

/// Visible, enabled elements in `root` reachable with Tab, in DOM order.
fn tabbables(root: &Element) -> Vec<Element> {
    let mut out = Vec::new();
    if let Ok(list) = root.query_selector_all(TABBABLE) {
        for i in 0..list.length() {
            if let Some(el) = list.item(i).and_then(|n| n.dyn_into::<Element>().ok()) {
                if el.get_client_rects().length() > 0 {
                    out.push(el);
                }
            }
        }
    }
    out
}

/// Focus trap for the dialog element behind `node` (give the element
/// `tabindex="-1"` so it can hold focus itself). Returns the keydown handler.
pub fn trap<E>(node: NodeRef<E>) -> impl Fn(web_sys::KeyboardEvent) + Copy + 'static
where
    E: ElementType,
    E::Output: JsCast + Clone + 'static,
{
    // Remember who had focus before the dialog opened.
    let key = NEXT.with(|n| {
        let k = n.get();
        n.set(k + 1);
        k
    });
    if let Some(prev) = document().active_element() {
        SAVED.with(|s| s.borrow_mut().push((key, prev)));
    }
    on_cleanup(move || {
        let prev = SAVED.with(|s| {
            let mut s = s.borrow_mut();
            s.iter().position(|(k, _)| *k == key).map(|i| s.remove(i).1)
        });
        if let Some(prev) = prev {
            if prev.is_connected() {
                focus_el(&prev);
            }
        }
    });

    // Once mounted: focus the first form field, else the dialog itself.
    Effect::new(move |done: Option<bool>| {
        if done == Some(true) {
            return true;
        }
        let Some(root) = node.get().and_then(|n| n.dyn_into::<Element>().ok()) else {
            return false;
        };
        let active = document().active_element();
        if active.as_ref().is_some_and(|a| root.contains(Some(a))) {
            return true;
        }
        let first = root.query_selector(FIELDS).ok().flatten().filter(|el| el.get_client_rects().length() > 0);
        focus_el(first.as_ref().unwrap_or(&root));
        true
    });

    move |e: web_sys::KeyboardEvent| {
        if e.key() != "Tab" {
            return;
        }
        let Some(root) = node.get_untracked().and_then(|n| n.dyn_into::<Element>().ok()) else {
            return;
        };
        let items = tabbables(&root);
        let (Some(first), Some(last)) = (items.first(), items.last()) else {
            e.prevent_default();
            focus_el(&root);
            return;
        };
        let active = document().active_element();
        let inside = active.as_ref().is_some_and(|a| root.contains(Some(a)));
        let at = |el: &Element| active.as_ref() == Some(el);
        if e.shift_key() {
            if !inside || at(first) || at(&root) {
                e.prevent_default();
                focus_el(last);
            }
        } else if !inside || at(last) {
            e.prevent_default();
            focus_el(first);
        }
    }
}
