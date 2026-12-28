//! Sample Signet data for screenshots and for a look around without a Jade.
//! Nothing here is a real wallet.

use crate::jade::JadeDeviceInfo;
use crate::saved::SavedWallet;
use crate::server::default_server;
use crate::timelock::{unix_now, CoinStatus, Timelock};
use crate::wallet::{AddrKind, Coin, Net, WalletSpec};
use crate::worker::Event;

/// Outputs for the send form: address and amount in BTC.
pub const OUTPUTS: [(&str, &str); 2] = [
    ("tb1qrecipient0000000000000000000000abc123", "0.00050000"),
    ("tb1qsecond0000000000000000000000000000def456", "0.00030000"),
];

/// What the worker would report with an open wallet and a connected Jade.
pub fn events() -> Vec<Event> {
    let spec = WalletSpec {
        net: Net::Signet,
        fingerprint: "73c5da0a".to_string(),
        xpub: "tpubDCBWBScQPGv4Xk3JSbhw6wYYpayMjb2eAYyArpbSqQTbLDpphHGAetB6VQgVeftLML8vDSUEWcC2xDi3qJJ3YCDChJDvqVzpgoYSuT52MhJ".to_string(),
        kind: AddrKind::NativeSegwit,
        account: 0,
        timelock: Some(Timelock::RelativeBlocks(1008)),
    };
    let saved = [("Daily", None), ("Weekly vault", spec.timelock), ("Until 2030", Some(Timelock::AbsoluteTime(1_893_456_000)))]
        .map(|(name, timelock)| SavedWallet {
            name: name.to_string(),
            spec: WalletSpec { timelock, ..spec.clone() },
            server_url: None,
        })
        .to_vec();
    let info = JadeDeviceInfo {
        firmware: Some("1.0.32".to_string()),
        board: Some("JADE_V1.1".to_string()),
        config: Some("BLE".to_string()),
        bluetooth: Some(true),
        battery_level: Some(4),
        battery_mv: Some(3950),
        charging: Some(false),
    };
    let now = unix_now();
    let coins = [(50_000u64, 1_100u32, None), (42_000, 1_010, None), (21_456, 420, Some(588u64)), (10_000, 0, None)]
        .into_iter()
        .enumerate()
        .map(|(i, (sat, confirmations, left))| Coin {
            outpoint: format!("{}:{i}", format!("{:x}", i + 10).repeat(64)).parse().expect("valid demo outpoint"),
            address: format!("tb1qdemoaddress{i:030}"),
            sat,
            height: (confirmations > 0).then(|| 336_300 - confirmations),
            confirmations,
            status: match left {
                Some(n) => CoinStatus::Locked { reason: format!("needs {n} more blocks"), estimate: now + n * 600 },
                None if confirmations == 0 => CoinStatus::AwaitingConfirmation,
                None => CoinStatus::Spendable,
            },
        })
        .collect();
    let mut events = vec![
        Event::Saved(saved),
        Event::Opened { spec, server_url: default_server(Net::Signet).to_string() },
        Event::Connected { state: "READY".to_string(), info },
        Event::Wallet {
            balance_sat: 123_456,
            coins,
            address: "tb1qmxrw6qdh5g3ztfcwm0et5l8mvws4eva2xyz9".to_string(),
            address_index: 4,
            addresses: (0..10u32).map(|i| (i, format!("tb1qdemoaddress{i:030}"), i <= 3)).collect(),
            txs: vec![
                ("1234567890abcdef1234567890abcdef1234567890abcdef1234567890abcdef".to_string(), 85_956, None, Some(140), Some(1_700_050_000)),
                ("a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4e5f6a1b2".to_string(), 50_000, Some(812_345), Some(120), Some(1_700_000_000)),
                ("f6e5d4c3b2a1f6e5d4c3b2a1f6e5d4c3b2a1f6e5d4c3b2a1f6e5d4c3b2a1f6e5".to_string(), -12_500, Some(812_400), Some(95), Some(1_699_900_000)),
            ],
        },
    ];
    let log = ["Jade unlocked.", "Sync complete.", "Demo mode: sample data, no Jade connected."];
    events.extend(log.map(|line| Event::Log(line.to_string())));
    events
}
