//! End-to-end test against a Jade emulator (QEMU debug build, with
//! unattended confirmation). Ignored by default because it needs one
//! running. It loads a public test mnemonic into the emulator's memory:
//!
//! ```sh
//! JADE_TCP=localhost:30121 cargo test --test emulator -- --ignored
//! ```

use bdk_wallet::bitcoin::{
    absolute::LockTime, bip32::Xpub, psbt::Psbt, transaction::Version, Amount, FeeRate, Network,
    OutPoint, ScriptBuf, Sequence, Transaction, TxIn, TxOut, Txid, Witness,
};
use bdk_wallet::{KeychainKind, SignOptions, Wallet};
use jade_wallet::jade::{JadeClient, DEFAULT_TCP_ADDRESS, TCP_PREFIX};
use jade_wallet::wallet::{
    account_path, descriptors, fingerprint_of_master_xpub, wallet_path, AddrKind, Net, WalletSpec,
};
use jade_wallet::timelock::Timelock;
use serde_cbor::Value;
use std::str::FromStr;

/// BIP39 test vector: public, never fund it.
const TEST_MNEMONIC: &str = "abandon abandon abandon abandon abandon abandon \
                             abandon abandon abandon abandon abandon about";

/// The emulator serves one client at a time.
static EMULATOR: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn unlocked_jade(net: Net) -> JadeClient {
    let address = std::env::var("JADE_TCP").unwrap_or_else(|_| DEFAULT_TCP_ADDRESS.to_string());
    let mut jade = JadeClient::connect(&format!("{TCP_PREFIX}{address}")).unwrap();

    let params = Value::Map(
        [(
            Value::Text("mnemonic".into()),
            Value::Text(TEST_MNEMONIC.into()),
        )]
        .into(),
    );
    jade.call("debug_set_mnemonic", Some(params)).unwrap();

    jade.auth_user(net.jade_name()).unwrap();
    assert!(matches!(jade.jade_state().as_str(), "READY" | "TEMP"));
    jade
}

/// A made-up transaction that pays 100 000 sat to `script`.
fn funding_tx(script: ScriptBuf) -> Transaction {
    Transaction {
        version: Version::TWO,
        lock_time: LockTime::ZERO,
        input: vec![TxIn {
            previous_output: OutPoint::new(Txid::from_str(&"11".repeat(32)).unwrap(), 0),
            script_sig: ScriptBuf::new(),
            sequence: Sequence::MAX,
            witness: Witness::new(),
        }],
        output: vec![TxOut { value: Amount::from_sat(100_000), script_pubkey: script }],
    }
}

#[test]
#[ignore = "needs a running Jade emulator"]
fn unlock_verify_address_and_sign_over_tcp() {
    let _guard = EMULATOR.lock().unwrap_or_else(|e| e.into_inner());
    let net = Net::Signet;
    let mut jade = unlocked_jade(net);

    let master = jade.get_xpub(net.jade_name(), &[]).unwrap();
    let fingerprint = fingerprint_of_master_xpub(&master).unwrap();
    assert_eq!(fingerprint, "73c5da0a");

    for kind in AddrKind::ALL {
        let path = account_path(net, kind, 0);
        let xpub = jade.get_xpub(net.jade_name(), &path).unwrap();
        Xpub::from_str(&xpub).unwrap();
        let (external, internal) = descriptors(net, &fingerprint, &xpub, kind, 0);
        let mut wallet = Wallet::create(external, internal)
            .network(Network::Signet)
            .create_wallet_no_persist()
            .unwrap();

        // The app and the Jade must derive the same address.
        let ours = wallet.reveal_next_address(KeychainKind::External).address;
        let mut address_path = path.clone();
        address_path.extend([0, 0]);
        let theirs = jade
            .get_receive_address(net.jade_name(), kind.jade_variant(), &address_path)
            .unwrap();
        assert_eq!(ours.to_string(), theirs);

        // Spend a made-up coin on that address, signed by the Jade.
        let funding = funding_tx(ours.script_pubkey());
        wallet.apply_unconfirmed_txs([(funding, 1)]);
        let mut builder = wallet.build_tx();
        builder
            .add_recipient(ours.script_pubkey(), Amount::from_sat(40_000))
            .fee_rate(FeeRate::from_sat_per_vb(2).unwrap());
        let psbt = builder.finish().unwrap();
        let signed = jade.sign_psbt(net.jade_name(), &psbt.serialize()).unwrap();
        let mut signed = Psbt::deserialize(&signed).unwrap();
        assert!(
            wallet.finalize_psbt(&mut signed, SignOptions::default()).unwrap(),
            "{} signature did not finalize",
            kind.display()
        );
    }
}

/// Every kind of timelock: register, compare the address, sign and finalize.
#[test]
#[ignore = "needs a running Jade emulator"]
fn register_and_sign_timelocked_wallets() {
    let _guard = EMULATOR.lock().unwrap_or_else(|e| e.into_inner());
    let net = Net::Signet;
    let mut jade = unlocked_jade(net);
    let master = jade.get_xpub(net.jade_name(), &[]).unwrap();
    let fingerprint = fingerprint_of_master_xpub(&master).unwrap();

    for lock in [
        Timelock::absolute_height(150).unwrap(),
        Timelock::absolute_time(1_700_000_000).unwrap(),
        Timelock::relative_blocks(10).unwrap(),
        Timelock::relative_seconds(86_400).unwrap(),
    ] {
        let kind = AddrKind::NativeSegwit;
        let xpub = jade
            .get_xpub(net.jade_name(), &wallet_path(net, kind, 0, Some(lock)))
            .unwrap();
        let spec = WalletSpec {
            net,
            fingerprint: fingerprint.clone(),
            xpub,
            kind,
            account: 0,
            timelock: Some(lock),
        };
        let reg = spec.jade_registration().unwrap();
        // The second call must be accepted without a change.
        for _ in 0..2 {
            jade.register_descriptor(net.jade_name(), &reg.name, &reg.template, &reg.key)
                .unwrap();
        }

        let (external, internal) = spec.descriptors();
        let mut wallet = Wallet::create(external, internal)
            .network(Network::Signet)
            .create_wallet_no_persist()
            .unwrap();
        let ours = wallet.reveal_next_address(KeychainKind::External).address;
        let theirs = jade.get_descriptor_address(net.jade_name(), &reg.name, 0).unwrap();
        assert_eq!(ours.to_string(), theirs, "{lock:?}");

        wallet.apply_unconfirmed_txs([(funding_tx(ours.script_pubkey()), 1)]);
        let mut builder = wallet.build_tx();
        builder
            .add_recipient(ours.script_pubkey(), Amount::from_sat(40_000))
            .fee_rate(FeeRate::from_sat_per_vb(2).unwrap());
        let psbt = builder.finish().unwrap();
        let signed = jade.sign_psbt(net.jade_name(), &psbt.serialize()).unwrap();
        let mut signed = Psbt::deserialize(&signed).unwrap();
        let options = SignOptions { assume_height: Some(u32::MAX), ..Default::default() };
        assert!(
            wallet.finalize_psbt(&mut signed, options).unwrap(),
            "{lock:?} signature did not finalize"
        );
    }
}
