---
layout: page
title: Install
---

Current version: 0.0.1.

## Prerequisites

- A Rust toolchain. If you do not have one, install it with
  [rustup](https://www.rust-lang.org/tools/install). Cargo ships with it.
- Git, if you want to clone the source first.
- On Linux, a C compiler, `pkg-config`, and the development files for
  OpenSSL and libudev. On Debian and Ubuntu:

  ```sh
  sudo apt install build-essential pkg-config libssl-dev libudev-dev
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

Once version 0.0.1 is published on crates.io, this is enough:

```sh
cargo install jade-wallet --locked
```

## Command-line options

| Option | Effect |
| --- | --- |
| `--tcp` | Select the emulator connection, at `localhost:30121` |
| `--tcp=host:port` | Select the emulator connection at another address |
| `--demo` | Show sample data, without a Jade |
| `--tab=name` | With `--demo`, the first tab: `overview`, `receive`, `send` or `transactions` |

`--tcp` only fills in the form. You still press **Connect & unlock Jade**.

## Data files

The app writes its watch-only wallet databases under
`~/.jade-wallet/`, one file per network, address type, subaccount and
Jade fingerprint. That folder is created with owner-only permissions
(`0700`) on Unix. Uninstalling the binary does not delete these files.

## Run without installing

From the source directory, this builds and runs the app directly:

```sh
cargo run --release
```

See the [interface page](interface.md) for a tour of the window, and the [wallet guide](wallet.md) for networks and security.
