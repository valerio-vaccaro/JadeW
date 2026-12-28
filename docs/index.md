---
layout: page
title: Jade Wallet
---

> **Research & testing only:** Use this app only for research and testing. We are not responsible for any funds lost or locked.

A Rust graphical Bitcoin wallet that talks to a Blockstream Jade over
USB serial, Bluetooth Low Energy, or an emulated Jade over TCP. The Jade holds the keys and signs. This app holds only
public keys. It runs on Linux, Windows and macOS, and on
[Android phones](android.md).

[Install](install.md) · [Android](android.md) · [Interface](interface.md) ·
[Wallet guide](wallet.md) · [Emulator](emulator.md) ·
[Screenshots](screenshots.md) · [Troubleshooting](troubleshooting.md)

![Overview tab](screenshots/overview.png)

## What it does

1. Connect to a Jade on a serial port, or to an
   [emulated Jade](emulator.md) on a TCP port.
2. Unlock it with `auth_user`. You type the PIN on the Jade itself.
3. Read the account xpub with `get_xpub` and build a watch-only BDK
   descriptor from it.
4. Sync the wallet with an Electrum server (default) or an Esplora API. The first sync is a full
   scan; later syncs check the revealed addresses and the next 20.
5. Show the balance, a receive address, and the transaction list.
   Reveal a new address and confirm it on the Jade screen with
   `get_receive_address`.
6. Build a PSBT with BDK, send it to the Jade with `sign_psbt`,
   finalize it with BDK, and show the signed transaction.
7. Broadcast the signed transaction through the same server when you press
   the broadcast button. Nothing is broadcast before that.

8. Save wallets and open them without the Jade, lock coins with a
   [timelock](wallet.md#timelocked-wallets), see when each coin can be
   spent, and [back up the descriptor](wallet.md#descriptor-backup).

## Quick start

```sh
git clone https://github.com/valerio-vaccaro/JadeW.git
cd JadeW
cargo install --path . --locked
jade-wallet
```

Or run without a Jade, with sample Signet data:

```sh
jade-wallet --demo --tab=send
```

Or with an emulated Jade on `localhost:30121`:

```sh
jade-wallet --tcp
```

See [Install](install.md) for the system packages you need, and the
[wallet guide](wallet.md) for networks, address types and security.

Version 0.2.0 ([changelog](changelog.md)). Author: Valerio Vaccaro. Source:
[github.com/valerio-vaccaro/JadeW](https://github.com/valerio-vaccaro/JadeW).
License: MIT. See [LICENSE](https://github.com/valerio-vaccaro/JadeW/blob/main/LICENSE)
in the repository.
