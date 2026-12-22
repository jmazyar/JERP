//! JERP — one Rust codebase for desktop, mobile and web.

mod account;
mod actions;
mod admin_api;
mod api;
mod app;
mod branding;
mod charts;
mod components;
mod data_import;
mod einvoice;
mod entity;
mod fmt;
mod focus;
mod icons;
mod local_files;
mod modals;
mod pages;
mod prefs;
mod sso;
mod state;

fn main() {
    console_error_panic_hook::set_once();
    leptos::mount::mount_to_body(app::App);
}
