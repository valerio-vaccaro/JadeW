---
layout: page
title: Wallet guide
---

How the wallet side of Jade Wallet works: networks, address types,
the step-by-step flow, security, and limits. For the window itself,
see the [interface page](interface.md).

## Networks

| Network | BDK network | Jade network | Default Esplora server |
| --- | --- | --- | --- |
| Mainnet | `Bitcoin` | `mainnet` | `https://mempool.space/api` |
| Testnet v3 | `Testnet` | `testnet` | `https://mempool.space/testnet/api` |
| Testnet v4 | `Testnet4` | `testnet` | `https://mempool.space/testnet4/api` |
| Signet | `Signet` | `testnet` | `https://mempool.space/signet/api` |

Jade firmware only knows mainnet and testnet, so testnet v3, testnet
v4 and signet all use Jade `testnet`. They share testnet keys and
`tb1` addresses. BDK and the Esplora server keep the three chains
apart, and each one gets its own wallet file. The Jade must allow
test networks for the last three. You can edit the Esplora server per
network in the left panel. Disconnect before you change network.

## Address types and subaccounts

Pick the address type and subaccount (the `account'` path element)
before you connect. Each type and account gets its own wallet file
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

## Use

1. Plug in the Jade and turn it on, or start an
   [emulator](emulator.md).
2. Pick the serial port or emulator address, and the network. Check the Esplora URL.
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

## Security

Fixed in this app:

- PIN server and Esplora URLs must be HTTPS. Plain HTTP is allowed
  only for localhost. Onion PIN URLs are skipped, because there is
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
- The Esplora server sees your addresses and can lie about balances.
  Use a server you trust, or your own Esplora on localhost.
- Keys never leave the Jade, and this app stores only public keys.

## Notes and limits

- Single-sig only. No multisig, no Liquid.
- The Jade must already be set up with a wallet. This app does not
  create or restore a seed on the device.
- Signing needs a Jade firmware with `sign_psbt`. Recent firmware
  has it.
- The Esplora URL must match the network. A wrong server gives a
  wrong sync.
