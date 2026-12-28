---
layout: page
title: Screenshots
---

The [interface page](interface.md) explains every control.

For the phone app, see [Android](android.md).

## First start

![Overview tab without a wallet, explaining how the wallet works](screenshots/welcome.png)

## Add a wallet over USB

![New wallet form with the USB serial settings](screenshots/connect-serial.png)

## Choose a timelock

![New wallet form with a timelock on an absolute date](screenshots/timelock.png)

## Add a wallet from an emulator

![New wallet form with the emulator settings](screenshots/connect-tcp.png)

## Connected to an emulated Jade

A live session with Jade firmware in QEMU, on Testnet v3, using a public
test seed and the default Electrum server. Never send funds to these addresses.

![Overview tab connected to an emulated Jade](screenshots/emulator.png)

![Receive tab connected to an emulated Jade](screenshots/emulator-receive.png)

## Demo mode

The screenshots below use demo mode, which shows sample Signet data and
needs no Jade. The addresses and transactions are made up.

### Overview

![Overview tab](screenshots/overview.png)

### Receive

![Receive tab](screenshots/receive.png)

### Send

![Send tab](screenshots/send.png)

### Coins

![Coins tab](screenshots/coins.png)

### Transactions

![Transactions tab](screenshots/transactions.png)

To open the same views yourself:

```sh
jade-wallet --demo --tab=send
```
