---
layout: page
title: Screenshots
---

The [interface page](interface.md) explains every control.

## Connect over USB

![Disconnected window with the USB serial settings](screenshots/connect-serial.png)

## Choose a timelock

![Timelock card with an absolute date](screenshots/timelock.png)

## Connect to an emulator

![Disconnected window with the emulator settings](screenshots/connect-tcp.png)

## Connected to an emulated Jade

A live session with Jade firmware in QEMU, on Signet, using a public test
seed. Never send funds to these addresses.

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
