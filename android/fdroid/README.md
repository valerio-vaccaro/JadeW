# Publishing on F-Droid

F-Droid builds the app from the public source code and signs it with its own key. You submit a small
recipe once. After that it picks up new versions from the git tags.

| File | Purpose |
| --- | --- |
| `android/fdroid/io.github.valerio_vaccaro.jadewallet.yml` | the recipe to submit |
| `fastlane/metadata/android/en-US/` | store texts, icon, screenshots and changelogs. F-Droid only looks for this folder at the top of the repository |
| `android/rust/rust-toolchain.toml` | the Rust version of the build |

## First release

1. Check that the **Android** workflow passes, and test its APK with a real Jade.
2. Tag the release and push the tag, without a `v`, as for the desktop app:

   ```sh
   git tag 0.2.0
   git push origin 0.2.0
   git rev-parse '0.2.0^{commit}'   # the hash for the next step
   ```

3. Fork <https://gitlab.com/fdroid/fdroiddata>. In a new branch named after the app ID, add the recipe as
   `metadata/io.github.valerio_vaccaro.jadewallet.yml` and replace `REPLACE_WITH_COMMIT_HASH`.
4. Optional, with [fdroidserver](https://f-droid.org/docs/Installing_the_Server_and_Repo_Tools/) installed,
   check it in the fdroiddata folder:

   ```sh
   fdroid lint io.github.valerio_vaccaro.jadewallet
   fdroid build io.github.valerio_vaccaro.jadewallet:200
   ```

5. Open a merge request titled `New App: io.github.valerio_vaccaro.jadewallet`, choose the app inclusion
   template and fill in its checklist. The app appears some days after the merge.

### Text for the merge request

> Jade Wallet is a watch-only Bitcoin wallet that signs with a Blockstream Jade hardware wallet over USB.
>
> - I am the author. License: MIT.
> - The wallet code is Rust, built from this repository and crates.io with a pinned toolchain and lock file.
> - Other dependencies: AndroidX and Compose (Apache-2.0) from Google's Maven repository, and
>   usb-serial-for-android (MIT) from JitPack. No ads, tracking or proprietary parts.
> - `INTERNET` is used for the Electrum or Esplora server that the user chooses, the PIN server of the Jade,
>   mempush.com if the user asks for it, and an emulated Jade over TCP.
> - The app starts and has a demo mode without the hardware.

## Later releases

1. Set the new version in `Cargo.toml`, `android/rust/Cargo.toml` and `versionName` in
   `android/app/build.gradle`. Set `versionCode` to major × 10000 + minor × 100 + patch. Run
   `cargo check` here and in `android/rust` to update both lock files. The workflow checks that all match.
2. Add `fastlane/metadata/android/en-US/changelogs/<versionCode>.txt`, at most 500 characters.
3. Commit, tag and push. F-Droid finds the tag by itself.

## Good to know

- **The app ID can never change** after the first release.
- F-Droid and GitHub APKs have different signatures. Users must uninstall one to switch to the other, which
  deletes the saved wallets: back up their descriptors first.
- Without the `JADEW_*` variables a release build is unsigned, so run plain `./gradlew assembleRelease` to see
  what F-Droid sees. `./build.sh` adds a debug signature for local installs.
