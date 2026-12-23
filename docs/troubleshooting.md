---
layout: page
title: Troubleshooting
---

The log at the bottom of the window shows every step and error. Errors are
red.

## Connection

**No serial port is listed.** Use a USB cable that carries data, turn the
Jade on, and press the refresh button next to the list.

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

For emulator problems, see [Emulator](emulator.md#problems).

## Sync

**`Esplora sync failed` or `Esplora full scan failed … the timeout of the request was reached`.**
The Esplora server took more than 30 seconds to answer. Public servers can
be slow or limit requests. The app tries three times, with fewer requests at
once each time. If that is not enough, press **Sync wallet** to try again, or use
another server: press **Disconnect**, then **Add new wallet**. Pick the same
settings, change the URL under **Advanced**, press **Check**, and connect again. Public
alternatives run by Blockstream:

| Network | URL |
| --- | --- |
| Mainnet | `https://blockstream.info/api` |
| Testnet v3 | `https://blockstream.info/testnet/api` |
| Signet | `https://blockstream.info/signet/api` |

**The Esplora URL is refused.** It must use HTTPS. Plain HTTP works only for
a server on `localhost`.

**The balance is wrong or zero.** Check that the network, address type and
subaccount are those of the wallet you expect, and that the Esplora URL is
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
