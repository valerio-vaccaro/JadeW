---
layout: page
title: Changelog
---

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and versions follow [Semantic Versioning](https://semver.org/).

## [0.1.0] - 2026-12-22

### Added

- Saved wallets: save a wallet under a name and open it later without the
  Jade, as watch-only. Connect the Jade to verify addresses and sign.
- Optional timelock for a new wallet: absolute (block height or epoch time)
  or relative (blocks or time after each coin confirms). Timelocked wallets
  are `wsh(and_v(v:pk(key),after(n)))` or `older(n)` on `m/48'/coin'/account'/2'`,
  and are registered on the Jade. They need Jade firmware 1.0.30 or later.
- Coins tab: every UTXO, whether it can be spent now, and the estimated
  release time of locked ones.
- Descriptor backup to a file or the clipboard, and restore from either.
- App version in the header and the window title.
- Ready-made binaries for Linux, Windows and macOS, built by GitHub Actions.

### Changed

- The left panel has separate cards for the connection, timelock, account and
  Esplora server. The connect button stays visible below them.
- Send uses only coins that can be spent now, and checks amounts against the
  spendable balance instead of the total.
- "Verify on Jade" compares the Jade's address with the app's address.
- Library: `AppWallet::load_or_create` takes a `WalletSpec`.

### Fixed

- A transaction that the Jade did not fully sign is now reported as an error
  instead of being shown as ready to broadcast.
- The wallet folder is found on Windows, where `HOME` is usually not set.

## [0.0.1] - Unreleased

First release.

- Watch-only wallet for mainnet, testnet v3, testnet v4 and signet, with
  Legacy, Nested SegWit, Native SegWit and Taproot accounts.
- Connection to a Blockstream Jade over USB serial.
- Connection to an emulated Jade over TCP, from the left panel or with
  `--tcp[=host:port]`.
- Esplora sync, address verification on the Jade, PSBT signing with several
  outputs, and broadcast.
- Demo mode with sample data (`--demo`).

[0.1.0]: https://github.com/valerio-vaccaro/JadeW/releases/tag/0.1.0
[0.0.1]: https://github.com/valerio-vaccaro/JadeW/releases/tag/0.0.1
