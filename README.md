# Jade Wallet

> [!WARNING]
> **Research & testing only:** Use this app only for research and testing. We are not responsible for any funds lost or locked.

A Rust graphical Bitcoin wallet that talks to a Blockstream Jade over USB
serial, Bluetooth Low Energy, or an emulated Jade over TCP. The Jade holds the keys and signs. This app holds only public keys.

It runs on Linux, Windows and macOS, and as a phone app on
[Android](docs/android.md).

Documentation: <https://valerio-vaccaro.github.io/JadeW/>

![Overview tab](https://raw.githubusercontent.com/valerio-vaccaro/JadeW/main/docs/screenshots/overview.png)

Built with egui/eframe for the window, BDK (`bdk_wallet`) for the
watch-only wallet, an Electrum server or Esplora API for sync and broadcast, and a small CBOR client
for the Jade protocol.

## What it does

1. Connect to a Jade on a serial port (115200 baud, CBOR RPC), or to the
   Jade QEMU emulator on a TCP port (same CBOR RPC).
2. Unlock it with `auth_user`. You type the PIN on the Jade itself. If the
   Jade asks for the blind PIN server, the app forwards the opaque payload
   to the PIN server and passes the reply back with `pin`. When the Jade
   sends no PIN URL, the default `https://jadepin.blockstream.com/get_pin` is used.
3. Read the master xpub and the BIP84 account xpub at `m/84'/coin'/0'`
   with `get_xpub`. Build a watch-only BDK descriptor from them:
   `wpkh([fingerprint/84'/coin'/0']xpub/0/*)` and the `/1/*` change branch.
4. Sync the wallet with an Electrum server (default) or an Esplora API. The first sync is a full scan.
   Later syncs check the revealed addresses and the next 20.
   Both include transactions in the mempool. The wallet is saved under
   `~/.jade-wallet/wallet-<network>-<kind>-a<account>-<fingerprint>.db`.
   The log shows sync progress: the server's tip height first, then the
   scan stage, elapsed seconds, and a heartbeat line every 5 seconds
   while the server is slow to answer. Sync runs on its own thread, so
   closing the app cancels the sync, closes the Jade port, and stops
   the worker instead of leaving it running. A cancelled sync never
   applies or saves a half-fetched update.
5. Show the balance, a receive address, and the transaction list. You can
   reveal a new address and confirm it on the Jade screen with
   `get_receive_address`.
6. Build a PSBT with BDK, send it to the Jade with `sign_psbt`, finalize
   it with BDK, and show the signed transaction. Fragmented Jade replies
   (`seqnum`/`seqlen` plus `get_extended_data`) are joined for you.
7. Broadcast the signed transaction through the same server when you press the
   broadcast button, or through mempush.com with the button next to it.
   Nothing is broadcast before that.

## Download

Binaries for Linux, Windows and macOS, and an APK for Android, are on the
[releases page](https://github.com/valerio-vaccaro/JadeW/releases). See
[how to install them](docs/install.md#download-a-binary) and the
[changelog](CHANGELOG.md).

## Build and run

You need Rust. On Linux you also need the libudev development
files (`libudev-dev` on Debian and Ubuntu), and access to
the serial device. Your user
usually must be in the `dialout` group for `/dev/ttyUSB*` or
`/dev/ttyACM*`.

```sh
cargo run --release
```

If your Cargo home is read-only, set a writable one first:

```sh
CARGO_HOME=/tmp/cargo-home cargo run --release
```

To install the `jade-wallet` binary with Cargo instead of running it
from the source tree, see
[Installing via Cargo](docs/install.md).

## Android

The app in [android/](android) has the same functions, for a Jade on the USB
port of a phone:

```sh
cd android && ./build.sh    # APK in android/dist/
```

See the [Android guide](docs/android.md) for how to use and build it, and
[android/fdroid](android/fdroid/README.md) for F-Droid.

## Emulated Jade over TCP

Start the [Jade QEMU emulator](docs/emulator.md), then:

```sh
cargo run --release -- --tcp                    # localhost:30121
cargo run --release -- --tcp=192.168.1.20:30121
```

You can also choose "Emulator (TCP)" in the right panel. This is for testing
only: an emulator has no secure hardware and the TCP link is not encrypted.

## Networks

| Network | BDK network | Jade network | Default Electrum server | Default Esplora server |
| --- | --- | --- | --- | --- |
| Mainnet | `Bitcoin` | `mainnet` | `ssl://electrum.blockstream.info:50002` | `https://mempool.space/api` |
| Testnet v3 | `Testnet` | `testnet` | `ssl://electrum.blockstream.info:60002` | `https://mempool.space/testnet/api` |
| Testnet v4 | `Testnet4` | `testnet` | `ssl://blackie.c3-soft.com:57010` | `https://mempool.space/testnet4/api` |
| Signet | `Signet` | `testnet` | `ssl://mempool.space:60602` | `https://mempool.space/signet/api` |

Jade firmware only knows mainnet and testnet, so testnet v3, testnet v4 and
signet all use Jade `testnet`. They share testnet keys and `tb1` addresses.
BDK and the server keep the three chains apart, and each one gets
its own wallet file. The Jade must allow test networks for the last three.

The app uses an Electrum server by default. To choose Esplora or another URL,
open **Advanced** under **Add new wallet**, or **Change server** in the left
panel while a wallet is open. A saved wallet remembers its server.

## Screenshots

Demo mode with sample Signet data, also handy for UI work without a Jade:

```sh
cargo run -- --demo --tab=send
```

- [First start](docs/screenshots/welcome.png)
- [Connect over USB](docs/screenshots/connect-serial.png)
- [Connect to an emulator](docs/screenshots/connect-tcp.png)
- [Connected to an emulated Jade](docs/screenshots/emulator.png)
- [Overview](docs/screenshots/overview.png)
- [Receive](docs/screenshots/receive.png)
- [Send](docs/screenshots/send.png)
- [Coins](docs/screenshots/coins.png)
- [Transactions](docs/screenshots/transactions.png)

For a description of every window area and for installation with
Cargo, see the documentation site sources in [docs/](docs/index.md):
[interface](docs/interface.md), [install](docs/install.md),
[Android](docs/android.md), [wallet guide](docs/wallet.md), [emulator](docs/emulator.md),
[screenshots](docs/screenshots.md) and
[troubleshooting](docs/troubleshooting.md). The same pages are published with
GitHub Pages from the `docs/` folder.

## Address types and subaccounts

Pick the address type and subaccount (the `account'` path element) before
you connect. Each type and account gets its own wallet file and its own
account xpub from the Jade.

| Type | Path | Descriptor | Jade variant |
| --- | --- | --- | --- |
| Legacy (BIP44) | `m/44'/coin'/account'` | `pkh(...)` | `pkh(k)` |
| Nested SegWit (BIP49) | `m/49'/coin'/account'` | `sh(wpkh(...))` | `sh(wpkh(k))` |
| Native SegWit (BIP84) | `m/84'/coin'/account'` | `wpkh(...)` | `wpkh(k)` |
| Taproot (BIP86) | `m/86'/coin'/account'` | `tr(...)` | `tr(k)` |

The Receive tab shows the current address plus the first 10 derived
external addresses, with revealed or new state, copy, and per-address
"Verify on Jade". "Derive 10 more addresses" extends the list by 10, up to
200. Taproot signing needs recent Jade firmware.

## Saved wallets, timelocks and backups

- Save a wallet under a name and open it later without the Jade, as
  watch-only. Connect the Jade when you want to verify an address or sign.
- Add an optional timelock to a new wallet: absolute (block height or epoch
  time) or relative (blocks or time after each coin confirms). The Jade
  registers the descriptor, which needs firmware 1.0.30 or later.
- The Coins tab shows which UTXOs can be spent, and the estimated release
  time of the locked ones.
- Back up the descriptor to a file, and restore from it. **For a timelocked
  wallet you need this backup and the recovery phrase**: the phrase does not
  contain the lock.

A timelock cannot be undone. Read the
[wallet guide](docs/wallet.md#timelocked-wallets) first.

![Coins tab](https://raw.githubusercontent.com/valerio-vaccaro/JadeW/main/docs/screenshots/coins.png)

## Security

Fixed in this app:

- PIN server and Esplora URLs must be HTTPS, and Electrum servers must use
  `ssl://` with a valid certificate. Plain HTTP and `tcp://` are allowed only
  for localhost. Onion PIN URLs are skipped, because there is no Tor here,
  and the default HTTPS PIN server is used instead.
- PIN server replies are never written to the log or into error text.
- The wallet folder `~/.jade-wallet` is set to owner-only (`0700`) on
  Unix, because an xpub lets anyone watch all of your addresses.
- Before the Jade signs, the Send flow logs and later shows every output
  and the fee. Still check amounts and addresses on the Jade screen,
  because that screen is the final check.
- Demo mode is labelled "DEMO · sample data" in the header.
- The Jade card tells you to compare the fingerprint with your Jade and
  backup. A fake device could give you an attacker's xpub, and this check
  is how you catch that.

Still true by design:

- The Electrum or Esplora server sees your addresses and can lie about balances. Use
  a server you trust, or your own on localhost.
- Keys never leave the Jade, and this app stores only public keys.

## Interface

The window has a header with a live connection pill, a left panel for
the wallets, a right panel for the Jade status and connection, and tabs for Overview, Receive,
Send, Coins and Transactions. The log sits at the bottom. Small animations show
the app is alive: a breathing Jade logo, a pulsing status dot, a shimmer
bar while work runs, tab changes that fade and rise, and a balance counter
that counts to the new value after a sync.

## Use

1. Plug in the Jade and turn it on, or start an emulator.
2. Pick the serial port or emulator address, and the network. Check the server.
3. Press "Connect & unlock Jade" and enter the PIN on the Jade.
4. Press "Sync wallet".
5. To send, open the Send tab. Enter an address, an amount in BTC, and a
   fee in sat/vB. Press "Build PSBT & sign with Jade" and confirm on the Jade.
6. Check the signed transaction, then press "Broadcast transaction".

## Notes and limits

- Single-sig only, with an optional timelock. No multisig, no Liquid.
- The Jade must already be set up with a wallet. This app does not create
  or restore a seed on the device.
- Signing needs a Jade firmware with `sign_psbt`. Recent firmware has it.
- The server must match the network. The app refuses an Electrum server for
  another network, but an Esplora URL is not checked.
- `tests/emulator.rs` tests unlock, addresses and signing end to end
  against a running emulator. It is ignored by default; see the
  [emulator page](docs/emulator.md#automated-test). USB serial has no
  automated device test.

## Layout

- `src/main.rs` — the egui window.
- `src/worker.rs` — worker thread that owns the Jade and wallet, for the desktop and Android apps.
- `src/demo.rs` — sample data for the demo mode.
- `src/jade.rs` — Jade CBOR client over serial or TCP: version, unlock, xpub, address, `sign_psbt`.
- `src/wallet.rs` — BDK wallet: descriptors, sync, PSBT build, finalize, broadcast.
- `src/server.rs` — Electrum or Esplora: default servers, URL checks, Electrum client.
- `src/mempush.rs` — broadcast through mempush.com.
- `src/timelock.rs` — timelock rules and release time estimates.
- `src/saved.rs` — saved wallets and descriptor backups.
- `android/` — Android app: Kotlin interface in `app/`, JNI bridge to the crate in `rust/`.
- `fastlane/` — texts and pictures for F-Droid.
- `tests/emulator.rs` — end-to-end test against a Jade emulator.

## License

MIT. See [LICENSE](LICENSE).
