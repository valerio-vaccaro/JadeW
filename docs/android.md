---
layout: page
title: Android
---

> **Research & testing only:** Use this app only for research and testing. We are not responsible for any funds lost or locked.

Jade Wallet for Android has the functions of the desktop app on a phone
screen. It uses the same wallet code, so both apps make the same wallets, and
a descriptor backup from one opens in the other.

![Overview on Android](screenshots/android-overview.png)
![Receive on Android](screenshots/android-receive.png)
![Send on Android](screenshots/android-send.png)

## What you need

- Android 8.0 or later.
- A Blockstream Jade that is already set up, connected either over **Bluetooth
  Low Energy** (on BLE-capable Jade firmware) or with a **USB-C data cable**
  (the phone must support USB OTG / host mode, as most do).

As on the desktop, you can also use an [emulated Jade](emulator.md) over TCP.

## Install

- **F-Droid**: the app is prepared for [F-Droid](https://f-droid.org) but not
  published there yet.
- **APK**: from version 0.2.0, download `jade-wallet-<version>-android.apk` from the
  [releases page](https://github.com/valerio-vaccaro/JadeW/releases), check it
  against `SHA256SUMS`, and open it. Android asks you to allow installs from
  your browser or file manager the first time.
- **Latest `main`**: open a run under
  [Actions → Android](https://github.com/valerio-vaccaro/JadeW/actions/workflows/android.yml)
  and download **jade-wallet-android** from its artifacts.

APKs from F-Droid and from GitHub have different signatures, so one cannot
update the other. You must uninstall first, which **deletes the saved
wallets**: [back up their descriptors](#backups) before.

## First use

1. Press **Add new wallet**. Choose the network, address type and an optional
   [timelock](wallet.md#timelocked-wallets). If unsure, keep the defaults.
2. Plug the Jade into the phone and turn it on. Android may offer to open
   Jade Wallet, and asks if the app may use the USB device: allow it.
3. Press **Connect & unlock Jade** and enter the PIN on the Jade.
4. The wallet opens and syncs. Compare the fingerprint with your Jade, then
   save the wallet under a name.

Later, open the wallet from the list without the Jade. It is then
**watch-only**. To verify an address or to pay, press **Watch-only** at the top
and connect the Jade.

**Look around with sample data** on the first screen shows the app without a
Jade.

## Where things are

| On the desktop | On the phone |
| --- | --- |
| Left panel: saved wallets, add, restore | First screen, while no wallet is open |
| Right panel: Jade status and connection | The **Jade connected** or **Watch-only** button at the top |
| Tabs | Bar at the bottom. *Transactions* is called **Activity** |
| Change server | **Overview → Wallet details** |
| Close wallet, Force quit | Menu at the top right |
| Log | Menu at the top right. Errors and results also show at the top of the screen |
| Serial port list | USB device list in the connection form |

If you unplug the Jade, the wallet stays open as watch-only. Connect again to
continue.

The amounts, coin choice, fees and both broadcast buttons work as described on
the [interface page](interface.md#send). **Paste address** also accepts a
`bitcoin:` link and takes the address from it. Always compare the address and
amount on the Jade screen before you confirm.

> A signed transaction that you have not broadcast is only in the app's
> memory. Android can stop an app in the background, so broadcast it or copy
> its hex before you switch to another app for long.

## Backups

**Save backup file** asks where to put the file, for example in *Downloads* or on a
USB stick, writes it and reads it back. Restore it on the first screen, under
**Restore from a backup**: choose the file, or paste its text or a bare
descriptor.

The app keeps its files in private storage. They are not part of Android's
cloud backup, because the public keys in them show all your addresses. If you
uninstall the app or lose the phone, only your own backup is left. For a
timelocked wallet, **you need the descriptor backup and the recovery phrase**.

## Emulated Jade

Choose **Emulator (TCP)** in the connection form.

| Emulator runs on | Address |
| --- | --- |
| The computer that runs the Android emulator | `10.0.2.2:30121` |
| A computer connected with a cable and `adb reverse tcp:30121 tcp:30121` | `localhost:30121` |
| Another computer on the network | its address, such as `192.168.1.20:30121` |

This is for testing only, see the [emulator page](emulator.md).

## Permissions

The app uses network access (for your Electrum or Esplora server, the Jade PIN
server, and mempush.com if you press its button). For a USB Jade, Android asks
separately about each USB device. For a Bluetooth Jade, Android asks for
Bluetooth permission when you scan (on Android 8–11, Android also requires
location permission to return Bluetooth scan results; the app does not read or
store your location). There are no ads, accounts or tracking.

## Problems

| Problem | What to do |
| --- | --- |
| *No Jade found* | Use a data cable, turn the Jade on, turn on OTG in the phone's settings if there is such a switch, then press the refresh button. |
| The Jade charges but is not listed | Tick **Show all USB serial devices**. |
| *Android needs your permission* | Press **Connect & unlock Jade** again and allow the device. |
| *timed out waiting for Jade reply after 10s* | Unplug the Jade, wait until it has started, plug it in and connect again. |
| *The Jade was unplugged* | Check the cable and connect again. The wallet is still open. |
| *No Bluetooth Jade found* | Enable Bluetooth on the Jade (requires BLE firmware, not `NORADIO`) and press **Scan**. On first connection, confirm the 6-digit pairing code shown on both screens. |

More under [Troubleshooting](troubleshooting.md).

## Build the APK

You need:

- [Rust](https://rustup.rs) from rustup. It installs the version and
  targets named in `android/rust/rust-toolchain.toml` by itself.
- A JDK, 17 or newer.
- The Android SDK with `platforms;android-36`, `build-tools;36.0.0` and
  `ndk;28.2.13676358`, in `ANDROID_HOME`.

```sh
cd android
./build.sh             # tests, lint, and the release APK in android/dist/
./build.sh install     # the same, then installs it over adb
ABIS=arm64-v8a ./build.sh debug     # quick build for one kind of processor
```

Without your own key the APK is signed with a debug key, which is fine for your own
phone. For your own key, set `JADEW_KEYSTORE`, `JADEW_KEYSTORE_PASSWORD` and
`JADEW_KEY_ALIAS`.

### In GitHub Actions

The **Android** workflow builds the APK for every push and pull request, and
adds it to the release of a version tag. To sign it with a lasting key, make
one and add three repository secrets:

```sh
keytool -genkeypair -v -keystore jadew.jks -alias jadew -keyalg RSA -keysize 4096 -validity 10000
base64 -w0 jadew.jks
```

| Secret | Value |
| --- | --- |
| `ANDROID_KEYSTORE_BASE64` | the output of `base64` |
| `ANDROID_KEYSTORE_PASSWORD` | the password that you chose |
| `ANDROID_KEY_ALIAS` | `jadew` |

Keep a safe copy of the key: without it, new versions cannot update installed
ones. Without the secrets each run signs with a new debug key.

### For F-Droid

F-Droid builds and signs the app itself. The recipe and the steps to submit
it are in
[android/fdroid](https://github.com/valerio-vaccaro/JadeW/blob/main/android/fdroid/README.md).

### How it is made

- `android/app`: the Kotlin and Compose user interface, and the USB drivers
  ([usb-serial-for-android](https://github.com/mik3y/usb-serial-for-android)).
- `android/rust`: a small JNI library around the `jade-wallet` crate. Commands
  and events cross it as JSON, and the bytes of the USB port through a
  socket pair.
- `src/worker.rs`: the worker thread that both apps share.
