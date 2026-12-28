---
layout: page
title: Changelog
---

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and versions follow [Semantic Versioning](https://semver.org/).

## [0.2.0] - Unreleased

### Added

- [Android app](https://valerio-vaccaro.github.io/JadeW/android.html) with the
  functions of the desktop app, for a Jade on the USB port of a phone or an
  emulated Jade over TCP. An APK is part of each release, and the files for
  F-Droid are in the repository.

### Changed

- The Linux app no longer needs OpenSSL, which it linked but never used.

## [0.1.2] - 2026-12-26

### Added

- Sync and broadcast through an Electrum server, next to the Esplora API.
- **Change server** in the left panel switches an open wallet to another
  Electrum or Esplora server, and updates the saved wallet.
- Transactions in the mempool are listed first and marked **in mempool**. The
  balance card shows how many there are and their amount. A transaction that
  you broadcast appears at once, without a sync.
- **Broadcast with mempush.com** gives a signed transaction to
  [mempush.com](https://mempush.com), on the page of the wallet's network.
- **Choose coins** in the Send tab selects the coins of a payment by hand.
- **Also spend coins that are still locked** signs a payment before its
  timelock has passed. The network accepts it only after that.

### Changed

- New wallets use an Electrum server by default. Wallets that are already saved
  keep their Esplora server until you change it.
- The serial port list shows only USB devices that may be a Jade. **Show all
  serial ports** lists the others too.

### Fixed

- A sync now finds payments, also unconfirmed ones, to the addresses shown on
  the Receive tab before they are revealed. It checks the next 20 addresses.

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

[0.2.0]: https://github.com/valerio-vaccaro/JadeW/releases/tag/0.2.0
[0.1.2]: https://github.com/valerio-vaccaro/JadeW/releases/tag/0.1.2
[0.1.1]: https://github.com/valerio-vaccaro/JadeW/releases/tag/0.1.1
[0.1.0]: https://github.com/valerio-vaccaro/JadeW/releases/tag/0.1.0
[0.0.1]: https://github.com/valerio-vaccaro/JadeW/releases/tag/0.0.1
