//! Jade Wallet library: the Jade CBOR client (USB serial or TCP) and the BDK wallet.
//!
//! The `jade-wallet` binary in `main.rs` is built on these two modules.
//! They are public here so the crate has a library target, as crates.io
//! does not accept binary-only crates.

pub mod jade;
pub mod wallet;
