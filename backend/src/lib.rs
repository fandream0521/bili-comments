//! Local application services and persistence. No desktop UI dependency.
pub mod accounts;
pub mod ai;
pub mod batch;
mod browser;
pub mod calendar;
pub mod capture;
pub mod domain;
pub mod knowledge;
pub mod login;
pub mod materials;
pub mod media;
pub mod reply;
pub mod search;
pub mod sentiment;
pub mod services;
pub mod store;
#[cfg(test)]
mod tests;
pub mod threads;
