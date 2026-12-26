---
layout: page
title: Wallet guide
---

How the wallet side of Jade Wallet works: networks, address types,
the step-by-step flow, security, and limits. For the window itself,
see the [interface page](interface.md).

## Networks

| Network | BDK network | Jade network | Default Electrum server | Default Esplora server |
| --- | --- | --- | --- | --- |
| Mainnet | `Bitcoin` | `mainnet` | `ssl://electrum.blockstream.info:50002` | `https://mempool.space/api` |
| Testnet v3 | `Testnet` | `testnet` | `ssl://electrum.blockstream.info:60002` | `https://mempool.space/testnet/api` |
| Testnet v4 | `Testnet4` | `testnet` | `ssl://blackie.c3-soft.com:57010` | `https://mempool.space/testnet4/api` |
| Signet | `Signet` | `testnet` | `ssl://mempool.space:60602` | `https://mempool.space/signet/api` |

Jade firmware only knows mainnet and testnet, so testnet v3, testnet
v4 and signet all use Jade `testnet`. They share testnet keys and
`tb1` addresses. BDK and the server keep the three chains
apart, and each one gets its own wallet file. The Jade must allow
test networks for the last three. 
The app uses an Electrum server by default. To choose Esplora or another URL,
open **Advanced** under **Add new wallet**, or **Change server** in the left
panel while a wallet is open. A saved wallet remembers its server.

Electrum URLs look like `ssl://host:50002`. The server needs a certificate
from a public authority: self-signed ones are refused. `tcp://` works only
for a server on `localhost`, for example `tcp://localhost:50001`.

## Address types and subaccounts

Press **Add new wallet** and pick the address type and subaccount (the
`account'` path element) before you connect. Each type and account gets its own wallet file
and its own account xpub from the Jade.

| Type | Path | Descriptor | Jade variant |
| --- | --- | --- | --- |
| Legacy (BIP44) | `m/44'/coin'/account'` | `pkh(...)` | `pkh(k)` |
| Nested SegWit (BIP49) | `m/49'/coin'/account'` | `sh(wpkh(...))` | `sh(wpkh(k))` |
| Native SegWit (BIP84) | `m/84'/coin'/account'` | `wpkh(...)` | `wpkh(k)` |
| Taproot (BIP86) | `m/86'/coin'/account'` | `tr(...)` | `tr(k)` |

The Receive tab shows the current address plus the first 10 derived
external addresses, with revealed or new state, copy, and per-address
"Verify on Jade". "Derive 10 more addresses" extends the list by 10,
up to 200. Taproot signing needs recent Jade firmware.

## Saved wallets

Give the open wallet a name in the left panel and press **Save
wallet**. It then appears under **Saved wallets** in the left panel, where
**Open** loads it without the Jade: you can sync, see balances and coins,
and get addresses. To verify an address or sign, press **Connect & unlock
Jade**. The app checks that this Jade holds the key of the open wallet.

Saved wallets are JSON files in `~/.jade-wallet/saved`. They contain public
keys only. Removing one from the list deletes that file, not your coins.

## Timelocked wallets

A timelock is optional. The timelock in the **Add new wallet** form starts on **Off**, which gives a
normal wallet. To use one, choose **Absolute** or **Relative** before you
connect. It applies to every coin the wallet receives.

| Timelock | You enter | Coins can be spent | Script |
| --- | --- | --- | --- |
| Absolute, block height | `1000000` | after that block | `after(1000000)` |
| Absolute, time | epoch seconds, or `2027-12-31 12:00` (UTC) | after that time | `after(1830254400)` |
| Relative, blocks | `144` (1 to 65535) | that many blocks after each coin confirms | `older(144)` |
| Relative, time | seconds, or `90d`, `12h`, `1d 12h` (up to 388 days) | that long after each coin confirms | `older(4194473)` for one day |

Things to know first:

- **A lock cannot be undone or shortened**, not even with the recovery
  phrase. Try a short lock on a test network first.
- **Back up the descriptor.** The recovery phrase alone is not enough to find
  the coins, because it does not contain the lock. The app saves timelocked
  wallets by itself, but keep a backup away from this computer too.
- With a relative lock, each coin has its own clock, and it starts when the
  coin confirms. Change from a payment is a new coin, so it is locked again.
- Relative time counts in steps of 512 seconds. The app rounds up.
- The wallet is `wsh(and_v(v:pk(key),lock))` with the key at
  `m/48'/coin'/account'/2'`. The first time you connect, the Jade asks you to
  confirm this descriptor and stores it under a name such as `jw-1a2b3c4d5e`.
  This needs Jade firmware 1.0.30 or later. The Jade has room for 16.

### Which coins can be spent

The **Coins** tab lists every UTXO as *spendable*, *locked*, or *lock not
started* (a relative lock on an unconfirmed coin). Locked coins show what
they wait for and an estimated release time. Send picks a
locked coin only if you allow it.

Release times are estimates from the last sync, at 10 minutes per block. Time
locks follow the median time of the last 11 blocks, not the clock, so they
open about one hour after the time you set.

### Spending locked coins

Tick **Also spend coins that are still locked** in the Send tab to sign a
payment before the lock has passed. This does not break the lock: the network
refuses the transaction until then. Automatic selection uses locked coins only
when the others are not enough.

The app does not store the signed transaction. Copy its hex and broadcast it
after the release time, or give it to mempush.com, which keeps trying. If you spend
one of its coins in another payment first, it becomes invalid.

## Descriptor backup

The **Descriptor backup** card on the Overview tab shows the wallet's
descriptor, with its checksum. **Copy descriptor** puts it on the clipboard.
**Save backup file** writes a small JSON file to the path you choose, reads it
back to check it, and never replaces an existing file.

To restore, open **Restore from a backup** in the left panel and enter the
path of the file or paste a descriptor. The app checks the checksum and the
first address, then adds the wallet to the saved ones. A bare descriptor does
not say which test network it is for, so pick the network there first. Only
descriptors of wallets that this app can create are accepted.

A backup has no private keys, so it cannot spend. It does show all your
addresses and your balance to anyone who reads it. You still need the
recovery phrase.

## Use

1. Plug in the Jade and turn it on, or start an
   [emulator](emulator.md).
2. Pick the serial port or emulator address, and the network. Check the server.
3. Press "Connect & unlock Jade" and enter the PIN on the Jade.
4. The wallet syncs automatically on connect. Press "Sync wallet"
   any time to sync again, or "Abort sync" while a sync runs to
   cancel it. The log shows which address ranges are being checked.
5. To send, open the Send tab. Enter one output per recipient
   (address and amount in BTC); use "Add output" for more
   recipients and the × button to remove one. Set the fee in
   sat/vB (default 0.1, with 0.1 and 1 preset buttons). Press
   "Build PSBT & sign with Jade" and confirm on the Jade. The Jade
   screen shows every output and the fee before signing.
6. Check the signed transaction, then press "Broadcast transaction".
   "Broadcast with mempush.com" uses that site instead of your server.

## Security

Fixed in this app:

- PIN server and Esplora URLs must be HTTPS, and Electrum servers must
  use `ssl://` with a valid certificate. Plain HTTP and `tcp://` are
  allowed only for localhost. Onion PIN URLs are skipped, because there is
  no Tor here, and the default HTTPS PIN server is used instead.
- PIN server replies are never written to the log or into error text.
- The wallet folder `~/.jade-wallet` is set to owner-only (`0700`)
  on Unix, because an xpub lets anyone watch all of your addresses.
- Before the Jade signs, the Send flow logs and later shows every
  output and the fee. Still check amounts and addresses on the Jade
  screen, because that screen is the final check.
- Demo mode is labelled "DEMO · sample data" in the header.
- The Jade card tells you to compare the fingerprint with your Jade
  and backup. A fake device could give you an attacker's xpub, and
  this check is how you catch that.

Still true by design:

- The TCP connection is for [emulators](emulator.md). It is neither
  encrypted nor authenticated, and an emulator has no secure hardware.
  Do not use it with real funds.
- The Electrum or Esplora server sees your addresses and can lie about balances.
  Use a server you trust, or your own on localhost.
- Keys never leave the Jade, and this app stores only public keys.

## Notes and limits

- Single-sig only, with an optional timelock. No multisig, no Liquid.
- One timelock per wallet, on all of its coins.
- The Jade must already be set up with a wallet. This app does not
  create or restore a seed on the device.
- Signing needs a Jade firmware with `sign_psbt`. Recent firmware
  has it.
- The server must match the network. The app refuses an Electrum
  server for another network, but an Esplora URL is not checked.
