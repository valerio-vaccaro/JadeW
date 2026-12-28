---
layout: page
title: Install
---

Current version: 0.2.0.

This page is about computers. For phones, see [Android](android.md).

## Download a binary

Get the file for your system from the
[releases page](https://github.com/valerio-vaccaro/JadeW/releases):

| System | File | To start it |
| --- | --- | --- |
| Linux, x86-64 | `jade-wallet-<version>-linux-x86_64.tar.gz` | Extract, then run `./jade-wallet` |
| Windows, x86-64 | `jade-wallet-<version>-windows-x86_64.zip` | Extract, then open `jade-wallet.exe` |
| macOS 11 or later, Apple silicon and Intel | `jade-wallet-<version>-macos-universal.zip` | Extract, then open `Jade Wallet.app` |
| Android 8.0 or later | `jade-wallet-<version>-android.apk` | See [Android](android.md#install) |

Check the download against `SHA256SUMS` from the same page:

```sh
sha256sum --check --ignore-missing SHA256SUMS   # Linux
shasum -a 256 jade-wallet-*.zip                 # macOS: compare by eye
Get-FileHash jade-wallet-*.zip                  # Windows PowerShell: compare by eye
```

The files are not signed with an Apple or Microsoft certificate, so the
system warns you the first time:

- **Windows**: choose **More info**, then **Run anyway**.
- **macOS**: try to open the app once, then choose **Open Anyway** in
  **System Settings → Privacy & Security**.

The Linux binary needs glibc 2.35 or later (Ubuntu 22.04, Debian 12) and
libudev. For a USB Jade it also needs the `dialout` group, see below.

Builds of the latest `main` are under
[Actions → Build](https://github.com/valerio-vaccaro/JadeW/actions/workflows/build.yml):
open a run and download from **Artifacts**. GitHub asks you to sign in, and
deletes them after some time.

## Prerequisites to build from source

- A Rust toolchain. If you do not have one, install it with
  [rustup](https://www.rust-lang.org/tools/install). Cargo ships with it.
- Git, if you want to clone the source first.
- On Linux, a C compiler, `pkg-config`, and the development files for
  libudev and libdbus. On Debian and Ubuntu:

  ```sh
  sudo apt install build-essential pkg-config libudev-dev libdbus-1-dev
  ```

  The app also needs a desktop session (X11 or Wayland) with OpenGL.
- For a USB Jade, access to the serial device. On Linux your user usually must be in the
  `dialout` group for `/dev/ttyUSB*` or `/dev/ttyACM*` devices:

  ```sh
  sudo usermod -aG dialout $USER
  ```

  Log out and back in for the group change to take effect.

## Install from source

Clone the repository and install the package from the checkout:

```sh
git clone https://github.com/valerio-vaccaro/JadeW.git
cd JadeW
cargo install --path . --locked
```

Cargo compiles the app in release mode and copies the `jade-wallet`
binary into your Cargo bin directory (`~/.cargo/bin` by default). Make
sure that directory is on your `PATH`, then run:

```sh
jade-wallet
```

Useful variations:

- From inside the source directory, `cargo run --release` builds and
  runs the app without installing it.
- To update an existing installation, pull the new source and run
  `cargo install --path . --locked` again. Cargo replaces the binary.
- To remove the app, run `cargo uninstall jade-wallet`.
- If your Cargo home is read-only, point it at a writable directory
  first:

  ```sh
  CARGO_HOME=/tmp/cargo-home cargo install --path . --locked
  ```

## Install from crates.io

Once version 0.2.0 is published on crates.io, this is enough:

```sh
cargo install jade-wallet --locked
```

## Command-line options

| Option | Effect |
| --- | --- |
| `--tcp` | Select the emulator connection, at `localhost:30121` |
| `--tcp=host:port` | Select the emulator connection at another address |
| `--ble` | Select Bluetooth and scan for nearby Jades |
| `--ble=id` | Select Bluetooth with a specific device id or name |
| `--demo` | Show sample data, without a Jade |
| `--demo --no-wallet` | Demo mode without an open wallet |
| `--demo --new-wallet` | Demo mode with the new wallet form open |
| `--tab=name` | With `--demo`, the first tab: `overview`, `receive`, `send`, `coins` or `transactions` |

`--tcp` only fills in the form. You still open or add a wallet and press
**Connect & unlock Jade**.

## Data files

The app writes its watch-only wallet databases under
`~/.jade-wallet/`, one file per network, address type, subaccount and
Jade fingerprint. Wallets you save are in
`~/.jade-wallet/saved/`. On Windows, `~` is your user folder, such as
`C:\Users\you`. The folder is created with owner-only permissions
(`0700`) on Unix. Uninstalling the binary does not delete these files.

## Run without installing

From the source directory, this builds and runs the app directly:

```sh
cargo run --release
```

See the [interface page](interface.md) for a tour of the window, and the [wallet guide](wallet.md) for networks and security.
