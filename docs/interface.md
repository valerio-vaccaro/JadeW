---
layout: page
title: Interface
---

This page describes the Jade Wallet window area by area. For installation, see [Install](install.md). For networks, address types and security, see the [wallet guide](wallet.md).

## Window layout

The window opens at 1360 × 800 px and can be resized down to a minimum
of 1190 × 620 px. The central area always uses the full width left by
the side panels, at any window size.

![Overview tab](screenshots/overview.png)

The window has five zones:

- a header bar at the top,
- a fixed left panel (302 px) with the wallets,
- a fixed right panel (290 px) with the Jade status and connection,
- the tabbed central area,
- a log panel at the bottom, between the side panels.

Small animations show the app is alive: the Jade logo in the header
breathes and rocks gently, the status dot pulses, a shimmer bar runs
while work is in progress, tab changes fade and rise, and the balance
counts up to its new value after a sync.

## Header

The header shows the app title ("Jade Wallet") with its version, a short
subtitle, and
status pills on the right:

- a coloured dot and pill for the connection state: green
  "Connected · \<network\>" or red "Disconnected",
- an amber "Watch-only · \<network\>" pill for a wallet opened without a
  Jade,
- an amber "Working…" pill and a spinner while a command runs,
- an amber "DEMO · sample data" pill in demo mode,
- a red **Force quit** button at the far right. The first click arms
  it for 3 seconds ("Confirm force quit"); a second click closes the
  app immediately, without waiting for a stuck operation or sync. A
  running sync is cancelled without saving. Use the normal window
  close button for a clean shutdown instead.

While work runs, a thin indeterminate progress bar appears under the
header.

## Left panel

The left panel is for the wallets. It scrolls vertically if the window is
short. It contains these cards:

### Saved wallets

One row per [saved wallet](wallet.md#saved-wallets), with its network, type,
master fingerprint and timelock (or "no timelock"). **Open** loads it without
a Jade. The bin button removes it after a second click within 3 seconds.

**Add new wallet** opens the [new wallet form](#new-wallet-form) in the
central area, and **Cancel new wallet** closes it. While a wallet is open,
**Close wallet** takes its place: close it to open or add another one.
**Restore from a backup** takes the path of a backup file, or a descriptor
with the network it is for.

### Open wallet, not saved

Appears above the list until you save the open wallet. Enter a name and press
**Save wallet**. Saving writes the fingerprint and timelock to the log.

### Server

Shows the server of the open wallet. **Change server** switches to another
Electrum or Esplora server: edit it, press **Check**, then **Use this server**.
This updates the saved wallet and syncs again.

## Right panel

The right panel is for the Jade.

### Jade status

Shows "Not connected" and what the Jade is needed for, or for a connected Jade its state, the master fingerprint, the network, the
firmware version, the board type, Bluetooth presence (a Bluetooth
icon with the device config, "BLE" or "NORADIO"), and the battery
status (an icon by charge level, the firmware level from 0 to 5, the
measured voltage when reported, and a charging marker). Below that
is a warning to compare the fingerprint with your Jade and backup before trusting
addresses from this app.

### Connection

- **Jade connection**: two pill buttons, **USB serial** for a real
  device and **Emulator (TCP)** for an [emulated Jade](emulator.md).
  Disabled while connected or busy. The field below depends on it:
  - **Serial port**: a drop-down with the USB ports that may be a Jade and a refresh
    button. **Show all serial ports** lists the others too. If no port is found, an amber hint tells you to plug in the
    Jade.
  - **Emulator address**: the `host:port` of the emulator, by default
    `localhost:30121`. A red message explains an invalid address, and
    **Connect** stays disabled until it is fixed. Amber notes remind
    you that emulators are for testing only, and warn when the address
    is not on this computer.

### Connect button

This stays at the bottom of the right panel while the cards scroll. It
needs an open wallet or the new wallet form.

- **Connect & unlock Jade** (primary button) starts the connection;
  you then enter the PIN on the Jade itself. If the Jade sends no
  reply within 10 seconds, the connection aborts with an error. Once
  connected, this becomes a **Disconnect** button, which also closes
  the wallet. A new wallet syncs automatically. The Jade card then shows the refreshed
  unlocked state reported by the device after authentication.

| USB serial | Emulator (TCP) |
| --- | --- |
| ![USB serial settings](screenshots/connect-serial.png) | ![Emulator settings](screenshots/connect-tcp.png) |

## Central tabs

Five tabs span the full width of the central area in equal shares.
Tabs other than Overview are disabled until a wallet is open. **Verify**
and signing also need the Jade.

### Overview without an open wallet

Explains how the wallet works: the Jade keeps the keys, the app watches the
coins, and you approve payments on the Jade. **Add new wallet** starts the
form.

![Overview tab without a wallet](screenshots/welcome.png)

### New wallet form

The settings are fixed once the wallet exists. The steps are:

- **Network**: pill buttons for Mainnet, Testnet v3, Testnet v4 and
  Signet. The Jade sees all test networks as "testnet" and must allow them.
- **Address type**: a drop-down with Legacy (BIP44), Nested SegWit
  (BIP49), Native SegWit (BIP84) and Taproot (BIP86). Taproot shows a
  warning that signing needs recent Jade firmware.
- **Timelock (optional)**: **Off**, **Absolute** or **Relative**. It starts
  on Off, which gives a normal wallet. For the other two, choose blocks or
  time and enter the value. The app repeats what it understood in amber, or
  shows an error in red. The address type is then fixed to P2WSH. See
  [timelocked wallets](wallet.md#timelocked-wallets).
- **Connect the Jade**: choose its connection in the right panel and press
  **Connect & unlock Jade** there. The wallet opens once the Jade has sent
  its public key. Then name it and save it.

**Advanced** holds the settings most people never need:

- **Subaccount**: the `account'` number. The resulting derivation path and
  Jade variant are shown below it.
- **Server for sync and broadcast**: **Electrum** (the default) or
  **Esplora**, and its URL for the selected network, above a **Check**
  button. The button asks the written server for its tip height
  and logs the result, so you can verify the server works before
  connecting. **Default** restores the default URL for the
  chosen type and network.

### Overview of an open wallet

- **Balance** card: the balance in BTC with an animated counter, the same
  amount in sat, the network, and a **Sync** button. Sync also starts
  automatically when a wallet opens. While it runs, the button becomes
  **Abort sync**; the wallet is not saved from a cancelled sync. Below are
  the spendable and locked amounts and the next estimated release, and a
  note when the wallet is watch-only.
- **Latest activity** card: the five most recent transactions. The txid and
  an **Explorer** link are on the left; the amount, fee, date and block
  height or "in mempool" are aligned to the right edge.
- **Wallet details** card: network, address type, timelock (or "no
  timelock"), master fingerprint, derivation path, server, and the
  account xpub with **Copy xpub**. A saved wallet shows its xpub without a
  Jade; for a new wallet, it comes from the Jade when you connect. For a
  saved wallet, you can also save it under another name here.
- **Descriptor backup** card: the descriptor, **Copy descriptor**, and
  **Save backup file** with the target path. For a timelocked wallet it is
  right below the balance, because the recovery phrase alone is not enough.
  See [descriptor backup](wallet.md#descriptor-backup).

### Receive

![Receive tab](screenshots/receive.png)

- **Receive address** card: the first unused address (peeked, not
  revealed) in a reduced dark box, next to a QR code of the same
  address. Clicking the address opens it in the mempool.space
  explorer. Below are its derivation path and address type. Buttons
  follow: **Copy address**, **New address**, and **Verify on Jade**,
  which asks the Jade to show the address on its own screen. A hint
  reminds you to verify on the Jade before sharing the address.
- **Derived addresses** card: a scrollable list of the derived
  external addresses. Each row shows the index and address on the
  left, and a state pill ("revealed" or "new"), a **Copy** button and
  a **Verify** button aligned to the right edge. Addresses are
  clickable and open in the mempool.space explorer. Long addresses
  are shortened in the middle; hover a row to see the full address.
  **Derive 10 more addresses** extends the list by 10, up to 200.

### Send

![Send tab](screenshots/send.png)

- **Send Bitcoin** card: a list of outputs, one row per recipient
  with an address field, an amount (BTC) field and a **Max** button
  that sets the output to 95% of the remaining coins for this payment. **Add
  output** adds a row for another recipient, and the × button
  removes a row. Under **Coins to spend**, **Automatic** lets the app pick
  the coins, and **Choose coins** shows a list to tick: the payment then
  spends exactly those. **Also spend coins that are still locked** appears
  when there are any, see
  [spending locked coins](wallet.md#spending-locked-coins). Next is the fee field in sat/vB,
  defaulting to 0.1, with **0.1** and **1** preset buttons next to
  it. Under the form, the total amount in sat is shown, with red
  validation messages when an output has no address or amount, when
  the total is not above 0 or exceeds the coins for this payment, or when the fee
  is outside 0.1–1000 sat/vB. The primary **Build PSBT & sign with
  Jade** button stays
  disabled until the form is valid and no transaction is awaiting a
  broadcast decision. While signing, a spinner asks you to check the
  Jade screen and confirm.
- **Signed — review before broadcast** card (only after signing):
  the txid with a **Copy** button, the list of outputs and the fee
  that were signed, the signed transaction hex in a collapsible
  section with **Copy hex**, and **Broadcast transaction**, **Broadcast
  with mempush.com** and **Discard** buttons. The second one sends the
  transaction to the page of the wallet's network on mempush.com, which
  pushes it to the network by itself. Follow the link to see its state, and
  sync later to see it in the app. Nothing is broadcast until you press the
  broadcast button.

### Coins

![Coins tab](screenshots/coins.png)

One row per UTXO: amount, txid and output number, address, confirmations,
and a "spendable", "locked" or "lock not started" pill. Locked coins show
the estimated release time and what they wait for. Spendable coins come
first, then the others by release time.

### Transactions

![Transactions tab](screenshots/transactions.png)

- **Transactions** card: a **Sync** button (replaced by **Abort
  sync** while a sync runs), then a scrollable list. Each row shows
  the shortened txid on the left, and the amount, the status pill
  ("block \<height\>" or "in mempool"), a **Copy** button and an
  **Explorer** link aligned to the right edge. A second, muted line
  under each row shows the fee and the block time (or last-seen time
  for unconfirmed transactions) in UTC. Rows are separated by
  full-width lines.

## Log panel

The log sits at the bottom of the window, under the tabs.
It has **Hide**/**Show** and **Clear** buttons, and while work runs it
shows a spinner with "Working — check the Jade screen". Log lines
scroll to the bottom automatically, long lines wrap at the panel
width, and errors are shown in red. During a sync the log also
reports which addresses are being checked: the external and change
ranges scanned (including the stop gap on a full scan), and the
revealed counts when the sync finishes. Closing the window also
closes the Jade port and cancels any running sync.

## Demo mode

Demo mode uses sample Signet data and needs no Jade. It is labelled
"DEMO · sample data" in the header. The tab screenshots on
this page were taken this way:

```sh
cargo run -- --demo
cargo run -- --demo --tab=receive
cargo run -- --demo --tab=send
cargo run -- --demo --tab=coins
cargo run -- --demo --tab=transactions
```

Accepted `--tab` values are `overview`, `receive`, `send`,
`coins` and `transactions`.
