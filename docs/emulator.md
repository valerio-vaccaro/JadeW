---
layout: page
title: Emulator
---

Jade Wallet can talk to the official Jade firmware running in the QEMU
emulator. The emulator exposes the Jade protocol on TCP port 30121, so you
can try the whole wallet, signing included, without a device.

> **Testing only.** An emulator has no secure hardware, and the TCP link is
> not encrypted or authenticated. Use test networks, and never load the seed
> of a wallet that holds real funds.

![Wallet connected to an emulated Jade](screenshots/emulator.png)

## 1. Start the emulator

You need Docker and the [Jade firmware source](https://github.com/Blockstream/Jade).
The image is several gigabytes and the first build takes a while.

```sh
git clone --recurse-submodules https://github.com/Blockstream/Jade.git
cd Jade
docker build -t jade-qemu -f Dockerfile.qemu . \
  --build-arg QEMU_CONFIG_ARGS="--dev --psram --webdisplay"
docker run --rm -it \
  -p 127.0.0.1:30121:30121 -p 127.0.0.1:30122:30122 jade-qemu
```

| Port | Purpose |
| --- | --- |
| 30121 | Jade protocol, used by Jade Wallet |
| 30122 | Web page with the Jade screen and buttons (`--webdisplay` builds) |

The `127.0.0.1:` prefix keeps both ports private to your computer.

Open <http://localhost:30122> to see the virtual Jade, and set it up with a
new test wallet as you would a real one.

## 2. Connect the wallet

Start the app with the emulator already selected:

```sh
jade-wallet --tcp                        # localhost:30121
jade-wallet --tcp=192.168.1.20:30121     # another host
```

Or choose **Emulator (TCP)** under *Jade connection* in the right panel.

![Emulator connection settings](screenshots/connect-tcp.png)

1. Check the address. The default is `localhost:30121`.
2. Press **Add new wallet** in the left panel and pick a test network, such
   as Signet. Or open a saved wallet.
3. Press **Connect & unlock Jade** and enter the PIN on the virtual Jade.

Everything after that works as with a USB Jade.

On a phone, see [Android](android.md#emulated-jade) for the address.

### Address format

| You type | Connects to |
| --- | --- |
| `localhost:30121` | `localhost`, port 30121 |
| `192.168.1.20` | port 30121, the default |
| `tcp:localhost:30121` | same as without `tcp:`, the form `jadepy` uses |
| `[::1]:30121` | IPv6, in square brackets |

The app warns you when the address is not on your own computer, because
anyone on the network path could read or change the traffic. For a remote
emulator, prefer an SSH tunnel:

```sh
ssh -L 30121:localhost:30121 user@emulator-host
```

## Automated test

The repository has an end-to-end test that runs against an emulator. It
unlocks the Jade, compares addresses, and signs a PSBT for all four address
types and all four timelocks. A second test backs up and restores a timelocked wallet. It needs the unattended build, which confirms every prompt by itself:

```sh
# in the Jade source tree; --ci is part of the default arguments
docker build -t jade-qemu-ci -f Dockerfile.qemu .
docker run --rm -it -p 127.0.0.1:30121:30121 jade-qemu-ci

# in the JadeW source tree
JADE_TCP=localhost:30121 cargo test -- --ignored --test-threads=1
```

The test loads a public test mnemonic into the emulator with
`debug_set_mnemonic`, a call that only debug firmware accepts.

## Problems

| Message | What to do |
| --- | --- |
| `failed to connect to … (is the Jade emulator running?)` | Check that the container runs and that port 30121 is published. |
| `timed out waiting for Jade reply after 10s` | The port is open but the firmware is not answering. Wait for it to finish booting. Disconnect other clients. |
| `the Jade closed the TCP connection` | The emulator stopped or restarted. Press **Disconnect**, then connect again. |
