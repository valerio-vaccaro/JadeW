---
layout: page
title: Troubleshooting
---

The log at the bottom of the window shows every step and error. Errors are
red.

## Connection

**No serial port is listed.** Use a USB cable that carries data, turn the
Jade on, and press the refresh button next to the list. The list has only USB
devices with the id of a Jade. For other hardware, tick **Show all serial ports**.

**`failed to open serial port`, permission denied.** On Linux, add your user
to the `dialout` group, then log out and back in:

```sh
sudo usermod -aG dialout $USER
```

**Timeout after 10 seconds.** The port opened but no Jade answered. Check
that you picked the right port and that no other wallet app is using the
Jade.

**The Jade rejects the network.** A Jade used on mainnet must allow test
networks before it accepts Testnet or Signet.

For a phone, see [Android](android.md#problems). For emulator problems, see [Emulator](emulator.md#problems).

## Sync

**`Electrum sync failed`, `Esplora sync failed` or `cannot connect to Electrum server`.**
The server is down, or took more than 30 seconds to answer. Public servers can
be slow or limit requests. Press **Sync wallet** to try again, or use another
server: open **Change server** in the left panel, choose
**Electrum** or **Esplora**, edit the URL, press **Check**, then **Use this
server**. Public Esplora alternatives run by Blockstream:

| Network | URL |
| --- | --- |
| Mainnet | `https://blockstream.info/api` |
| Testnet v3 | `https://blockstream.info/testnet/api` |
| Signet | `https://blockstream.info/signet/api` |

**The first sync with Electrum is slow.** The app asks for transactions one by
one, so a wallet with hundreds of them takes minutes. Esplora can be
faster for such a wallet.

**The server URL is refused.** Esplora must use HTTPS and Electrum must use
`ssl://host:port`. Plain HTTP and `tcp://` work only for a server on `localhost`.

**The Electrum server's certificate is refused.** Self-signed certificates are
not accepted. Use a server with a certificate from a public authority, or reach
your own server through `localhost`, for example with an SSH tunnel.

**The balance is wrong or zero.** Check that the network, address type and
subaccount are those of the wallet you expect, and that the server is
for the same network.

## Signing

**Signing fails for Taproot.** Update the Jade firmware. Older versions
cannot sign Taproot inputs.

**The Jade does not register the timelocked wallet.** Update the Jade to
firmware 1.0.30 or later. It stores up to 16 descriptors: remove one on the
Jade if it is full.

**A coin is still locked after its release time.** Press **Sync**. The time is
an estimate, and time locks open about one hour after the time you set. If the
log says that block times could not be read, time-locked coins stay locked
until a sync succeeds.

**"This Jade cannot sign for the open wallet".** The Jade was unlocked with
another recovery phrase or passphrase than the one of the open wallet.

## Report a bug

Open an issue at
[github.com/valerio-vaccaro/JadeW/issues](https://github.com/valerio-vaccaro/JadeW/issues)
with the app version, operating system, Jade firmware version and log text.
The log can contain addresses and transaction details: remove what you want
to keep private. Never share your recovery phrase or PIN.
