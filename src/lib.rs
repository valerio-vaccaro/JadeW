//! Jade Wallet library: the Jade CBOR client (USB serial or TCP), the BDK
//! wallet, timelocks, and saved wallets with descriptor backups.
//!
//! The `jade-wallet` binary in `main.rs` is built on these modules.
//! They are public here so the crate has a library target, as crates.io
//! does not accept binary-only crates.

pub mod jade;
pub mod mempush;
pub mod saved;
pub mod server;
pub mod timelock;
pub mod wallet;
