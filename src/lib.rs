//! Jade Wallet library: the Jade CBOR client (USB serial, Bluetooth LE, or
//! TCP), the BDK wallet, timelocks, saved wallets with descriptor backups, and
//! the worker thread that runs them for a user interface.
//!
//! The `jade-wallet` binary in `main.rs` and the Android app in `android/` are
//! built on these modules.
//! They are public here so the crate has a library target, as crates.io
//! does not accept binary-only crates.

#[cfg(feature = "ble")]
pub mod ble;
pub mod demo;
pub mod jade;
pub mod mempush;
pub mod saved;
pub mod server;
pub mod timelock;
pub mod wallet;
pub mod worker;
