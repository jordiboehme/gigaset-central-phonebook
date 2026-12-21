//! A phonebook server for Gigaset DECT phones.

mod api;
mod contact;
mod crypto;
mod duplicates;
mod error;
mod files;
mod gigaset;
mod http;
mod pages;
mod phone;
mod settings;
mod store;
mod vcard;
mod xml;

pub use http::{Login, router};
pub use store::Store;
