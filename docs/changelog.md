---
layout: page
title: Changelog
---

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and versions follow [Semantic Versioning](https://semver.org/).

## [0.1.1] - 2026-12-23

### Added

- The wallet details, the saved wallets list and the log message after saving
  show the master fingerprint and the timelock, or that there is none.
- **Add new wallet** button in the saved wallets card. It opens a step by
  step form with the network, address type and timelock. The subaccount and
  Esplora server are under **Advanced**.
- Without an open wallet, the Overview tab explains how the wallet works.

### Changed

- The Jade status, connection settings and connect button are in a new right
  panel. The left panel is only for choosing a wallet.
- The Overview tab has all details of the open wallet. The quick actions,
  which repeated the tabs, are gone.
- The account xpub and **Copy xpub** are in the new wallet details card on
  the Overview tab, so they also work for a saved wallet without a Jade.
- To connect a Jade, first open a saved wallet or the new wallet form.
- The window opens at 1360 × 800 and its minimum size is 1190 × 620.

### Fixed

- A sync no longer fails on the first timeout of the Esplora server. It tries
  again up to two times, with fewer parallel requests.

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

[0.1.1]: https://github.com/valerio-vaccaro/JadeW/releases/tag/0.1.1
[0.1.0]: https://github.com/valerio-vaccaro/JadeW/releases/tag/0.1.0
[0.0.1]: https://github.com/valerio-vaccaro/JadeW/releases/tag/0.0.1
