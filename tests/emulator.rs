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
    account_path, descriptors, fingerprint_of_master_xpub, AddrKind, Net,
};
use serde_cbor::Value;
use std::str::FromStr;

/// BIP39 test vector: public, never fund it.
const TEST_MNEMONIC: &str = "abandon abandon abandon abandon abandon abandon \
                             abandon abandon abandon abandon abandon about";

#[test]
#[ignore = "needs a running Jade emulator"]
fn unlock_verify_address_and_sign_over_tcp() {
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

    let net = Net::Signet;
    jade.auth_user(net.jade_name()).unwrap();
    assert!(matches!(jade.jade_state().as_str(), "READY" | "TEMP"));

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
        let funding = Transaction {
            version: Version::TWO,
            lock_time: LockTime::ZERO,
            input: vec![TxIn {
                previous_output: OutPoint::new(Txid::from_str(&"11".repeat(32)).unwrap(), 0),
                script_sig: ScriptBuf::new(),
                sequence: Sequence::MAX,
                witness: Witness::new(),
            }],
            output: vec![TxOut {
                value: Amount::from_sat(100_000),
                script_pubkey: ours.script_pubkey(),
            }],
        };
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
