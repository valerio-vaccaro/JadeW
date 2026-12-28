//! Commands from JSON, events to JSON, and checks for the forms.

use anyhow::{anyhow, bail, Context, Result};
use bdk_wallet::bitcoin::OutPoint;
use serde_json::{json, Value};
use std::os::unix::net::UnixStream;

use jade_wallet::jade::{
    is_loopback_address, parse_tcp_address, Device, DEFAULT_TCP_ADDRESS, JADE_BLE_RX_CHAR_UUID,
    JADE_BLE_SERVICE_UUID, JADE_BLE_TX_CHAR_UUID, JADE_USB_IDS, TCP_PREFIX,
};
use jade_wallet::server::Backend;
use jade_wallet::timelock::{format_unix_time, CoinStatus, LockMode, Timelock};
use jade_wallet::wallet::{wallet_path_string, AddrKind, CoinChoice, Net, WalletSpec};
use jade_wallet::worker::{timelock_text, Command, Event};
use jade_wallet::{demo as sample, mempush};

const LOCK_MODES: [(&str, LockMode); 5] = [
    ("none", LockMode::None),
    ("height", LockMode::AbsoluteHeight),
    ("time", LockMode::AbsoluteTime),
    ("blocks", LockMode::RelativeBlocks),
    ("duration", LockMode::RelativeTime),
];

fn string<'a>(v: &'a Value, key: &str) -> Result<&'a str> {
    v[key].as_str().ok_or_else(|| anyhow!("missing {key}"))
}

fn uint(v: &Value, key: &str) -> Result<u64> {
    v[key].as_u64().ok_or_else(|| anyhow!("missing {key}"))
}

fn net(v: &Value) -> Result<Net> {
    let label = string(v, "net")?;
    Net::from_label(label).ok_or_else(|| anyhow!("unknown network {label}"))
}

fn kind(v: &Value) -> Result<AddrKind> {
    let label = string(v, "kind")?;
    AddrKind::ALL.into_iter().find(|k| k.short_label() == label).ok_or_else(|| anyhow!("unknown address type {label}"))
}

fn timelock(v: &Value) -> Result<Option<Timelock>> {
    let id = string(v, "lockMode")?;
    let (_, mode) = LOCK_MODES.into_iter().find(|(name, _)| *name == id).ok_or_else(|| anyhow!("unknown timelock {id}"))?;
    mode.parse(string(v, "lockText")?)
}

/// The same limits as on the desktop.
pub fn parse_fee(text: &str) -> Result<f32> {
    text.trim()
        .parse::<f32>()
        .ok()
        .filter(|fee| (0.1..=1000.0).contains(fee))
        .ok_or_else(|| anyhow!("the fee must be between 0.1 and 1000 sat/vB"))
}

pub fn command(text: &str, usb: Option<UnixStream>) -> Result<Command> {
    let v: Value = serde_json::from_str(text).context("invalid command")?;
    Ok(match string(&v, "c")? {
        "connect" => {
            let timelock = timelock(&v)?;
            let is_ble = v["transport"].as_str() == Some("ble");
            Command::Connect {
                device: match usb {
                    Some(stream) if is_ble => Device::BleStream(stream),
                    Some(stream) => Device::Stream(stream),
                    None => Device::Name(format!("{TCP_PREFIX}{}", parse_tcp_address(string(&v, "tcp")?)?)),
                },
                net: net(&v)?,
                server_url: string(&v, "server")?.to_string(),
                // The Jade only accepts native SegWit scripts with a timelock.
                kind: if timelock.is_some() { AddrKind::NativeSegwit } else { kind(&v)? },
                account: u32::try_from(uint(&v, "account")?).ok().filter(|a| *a <= 100).ok_or_else(|| anyhow!("the subaccount must be between 0 and 100"))?,
                timelock,
            }
        }
        "listSaved" => Command::ListSaved,
        "openSaved" => Command::OpenSaved { name: string(&v, "name")?.to_string() },
        "saveWallet" => Command::SaveWallet { name: string(&v, "name")?.to_string() },
        "removeSaved" => Command::RemoveSaved { name: string(&v, "name")?.to_string() },
        "exportBackup" => Command::ExportBackup { path: string(&v, "path")?.to_string() },
        "importBackup" => {
            let input = string(&v, "input")?.trim();
            // Other text would count as a file path, which means nothing here.
            if !input.starts_with('{') && !input.contains("([") {
                bail!("this is not a wallet backup or a descriptor");
            }
            Command::ImportBackup { input: input.to_string(), net: net(&v)? }
        }
        "sync" => Command::Sync,
        "abortSync" => Command::AbortSync,
        "checkServer" => Command::CheckServer { url: string(&v, "url")?.to_string(), net: net(&v)? },
        "setServer" => Command::SetServer { url: string(&v, "url")?.to_string() },
        "newAddress" => Command::NewAddress,
        "verifyAddress" => Command::VerifyAddress { index: uint(&v, "index")?.try_into()? },
        "moreAddresses" => Command::MoreAddresses,
        "sign" => {
            let recipients = v["outputs"]
                .as_array()
                .ok_or_else(|| anyhow!("missing outputs"))?
                .iter()
                .map(|o| Ok((string(o, "address")?.trim().to_string(), uint(o, "sat")?)))
                .collect::<Result<Vec<_>>>()?;
            let coins = match &v["coins"] {
                Value::Null => None,
                Value::Array(coins) => Some(
                    coins
                        .iter()
                        .map(|c| c.as_str().and_then(|c| c.parse::<OutPoint>().ok()).ok_or_else(|| anyhow!("invalid coin")))
                        .collect::<Result<Vec<_>>>()?,
                ),
                _ => bail!("invalid coins"),
            };
            let include_locked = v["includeLocked"].as_bool().ok_or_else(|| anyhow!("missing includeLocked"))?;
            Command::BuildAndSign { recipients, fee_sat_vb: parse_fee(string(&v, "fee")?)?, choice: CoinChoice { coins, include_locked } }
        }
        "broadcast" => Command::Broadcast,
        "broadcastMempush" => Command::BroadcastMempush,
        "discardSigned" => Command::DiscardSigned,
        "disconnect" => Command::Disconnect,
        other => bail!("unknown command {other}"),
    })
}

fn wallet(spec: &WalletSpec) -> Value {
    json!({
        "net": spec.net.label(),
        "netName": spec.net.display(),
        "explorer": spec.net.explorer_base(),
        "mempush": mempush::network_url(spec.net),
        "type": spec.type_label(),
        "slug": spec.script_slug(),
        "locked": spec.timelock.is_some(),
        "relative": spec.timelock.is_some_and(|l| l.is_relative()),
        "timelock": timelock_text(spec),
        "receiveNote": spec.timelock.map(|lock| format!("Timelocked wallet: {}. Nobody can spend them earlier.", match lock {
            Timelock::AbsoluteHeight(h) => format!("coins sent here are locked until block {h}"),
            Timelock::AbsoluteTime(t) => format!("coins sent here are locked until {}", format_unix_time(t as u64)),
            _ => lock.describe(),
        })),
        "fingerprint": spec.fingerprint,
        "path": spec.path_string(),
        "xpub": spec.xpub,
        "descriptor": spec.descriptor(),
        "defaultName": spec.default_name(),
    })
}

pub fn event(event: &Event) -> Value {
    match event {
        Event::Log(text) => json!({ "e": "log", "text": text }),
        Event::Notice(text) => json!({ "e": "notice", "text": text }),
        Event::Error(text) => json!({ "e": "error", "text": text }),
        Event::Busy(on) => json!({ "e": "busy", "on": on }),
        Event::SyncState(on) => json!({ "e": "sync", "on": on }),
        Event::Connected { state, info } => json!({
            "e": "connected",
            "state": state,
            "firmware": info.firmware,
            "board": info.board,
            "config": info.config,
            "bluetooth": info.bluetooth,
            "battery": info.battery_level,
            "batteryMv": info.battery_mv,
            "charging": info.charging,
        }),
        Event::Opened { spec, server_url } => json!({ "e": "opened", "wallet": wallet(spec), "server": server_url }),
        Event::ServerSet(url) => json!({ "e": "server", "url": url }),
        Event::Saved(saved) => json!({
            "e": "saved",
            "wallets": saved.iter().map(|s| json!({ "name": s.name, "wallet": wallet(&s.spec) })).collect::<Vec<_>>(),
        }),
        Event::BackupWritten(path) => json!({ "e": "backup", "path": path }),
        Event::Imported => json!({ "e": "imported" }),
        Event::Wallet { balance_sat, coins, address, address_index, addresses, txs } => json!({
            "e": "wallet",
            "balance": balance_sat,
            "address": address,
            "addressIndex": address_index,
            "addresses": addresses.iter().map(|(index, address, revealed)| json!({ "index": index, "address": address, "revealed": revealed })).collect::<Vec<_>>(),
            "coins": coins.iter().map(|c| {
                let (status, reason, estimate) = match &c.status {
                    CoinStatus::Spendable => ("spendable", None, None),
                    CoinStatus::Locked { reason, estimate } => ("locked", Some(reason), Some(estimate)),
                    CoinStatus::AwaitingConfirmation => ("awaiting", None, None),
                };
                json!({
                    "outpoint": c.outpoint.to_string(),
                    "txid": c.outpoint.txid.to_string(),
                    "vout": c.outpoint.vout,
                    "address": c.address,
                    "sat": c.sat,
                    "height": c.height,
                    "confirmations": c.confirmations,
                    "status": status,
                    "reason": reason,
                    "estimate": estimate,
                })
            }).collect::<Vec<_>>(),
            "txs": txs.iter().map(|(txid, net, height, fee, time)| json!({ "txid": txid, "net": net, "height": height, "fee": fee, "time": time })).collect::<Vec<_>>(),
        }),
        Event::Signed { txid, hex, details, locked } => json!({ "e": "signed", "txid": txid, "hex": hex, "details": details, "locked": locked }),
        Event::Broadcasted(txid) => json!({ "e": "broadcasted", "txid": txid }),
        Event::MempushAccepted(txid) => json!({ "e": "mempush", "txid": txid }),
    }
}

pub fn demo() -> Value {
    json!({
        "events": sample::events().iter().map(event).collect::<Vec<_>>(),
        "outputs": sample::OUTPUTS.map(|(address, amount)| json!({ "address": address, "amount": amount })),
    })
}

pub fn options() -> Value {
    json!({
        "nets": Net::ALL.map(|n| json!({
            "id": n.label(),
            "name": n.display(),
            "mainnet": n.is_mainnet(),
            "electrum": n.default_electrum(),
            "esplora": n.default_esplora(),
        })),
        "kinds": AddrKind::ALL.map(|k| json!({ "id": k.short_label(), "name": k.display() })),
        "hints": LOCK_MODES.into_iter().map(|(id, mode)| (id.to_string(), mode.hint().into())).collect::<serde_json::Map<_, _>>(),
        "tcp": DEFAULT_TCP_ADDRESS,
        "usb": JADE_USB_IDS.map(|(vendor, product)| json!([vendor, product])),
        "ble": {
            "service": JADE_BLE_SERVICE_UUID,
            "rx": JADE_BLE_RX_CHAR_UUID,
            "tx": JADE_BLE_TX_CHAR_UUID,
        },
        "version": env!("CARGO_PKG_VERSION"),
    })
}

/// Checks whatever parts of a form are present. Errors come back per part.
pub fn check(text: &str) -> Value {
    let v: Value = serde_json::from_str(text).unwrap_or_default();
    let mut out = json!({});
    let mut put = |key: &str, result: Result<String>| match result {
        Ok(value) => out[key] = value.into(),
        Err(e) => out[format!("{key}Error")] = format!("{e:#}").into(),
    };
    if v["lockMode"].is_string() {
        let lock = timelock(&v);
        if let (Ok(net), Ok(kind)) = (net(&v), kind(&v)) {
            let account = v["account"].as_u64().unwrap_or(0) as u32;
            let locked = v["lockMode"] != "none";
            // Every timelock uses the same path.
            let path = wallet_path_string(net, kind, account, locked.then_some(Timelock::RelativeBlocks(1)));
            put("path", Ok(if locked { path } else { format!("{path} · Jade variant {}", kind.jade_variant()) }));
        }
        put("lock", lock.map(|l| l.map(|l| l.describe()).unwrap_or_default()));
    }
    if let Some(url) = v["server"].as_str() {
        let backend = if v["backend"] == "esplora" { Backend::Esplora } else { Backend::Electrum };
        put("server", backend.parse_url(url));
    }
    if let Some(address) = v["tcp"].as_str() {
        let address = parse_tcp_address(address);
        let local = address.as_ref().is_ok_and(|a| is_loopback_address(a));
        put("tcp", address);
        out["tcpLocal"] = local.into();
    }
    out
}

pub fn qr(content: &str) -> Option<String> {
    let code = qrcode::QrCode::with_error_correction_level(content, qrcode::EcLevel::M).ok()?;
    let rows: Vec<String> = code
        .to_colors()
        .chunks(code.width())
        .map(|row| row.iter().map(|c| c.select('1', '0')).collect())
        .collect();
    Some(rows.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use jade_wallet::server::default_server;

    fn connect(extra: Value) -> Value {
        let mut v = json!({ "c": "connect", "net": "signet", "kind": "tr", "account": 2, "lockMode": "none", "lockText": "", "server": default_server(Net::Signet), "tcp": "10.0.2.2" });
        v.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        v
    }

    #[test]
    fn connect_uses_tcp_or_the_usb_stream() {
        let Command::Connect { device: Device::Name(name), net: Net::Signet, kind: AddrKind::Taproot, account: 2, timelock: None, .. } =
            command(&connect(json!({})).to_string(), None).unwrap() else { panic!() };
        assert_eq!(name, "tcp:10.0.2.2:30121");
        let (usb, _peer) = UnixStream::pair().unwrap();
        let locked = connect(json!({ "lockMode": "blocks", "lockText": "144" }));
        let Command::Connect { device: Device::Stream(_), kind: AddrKind::NativeSegwit, timelock: Some(Timelock::RelativeBlocks(144)), .. } =
            command(&locked.to_string(), Some(usb)).unwrap() else { panic!() };
        let (ble, _ble_peer) = UnixStream::pair().unwrap();
        let Command::Connect { device: Device::BleStream(_), .. } =
            command(&connect(json!({ "transport": "ble" })).to_string(), Some(ble)).unwrap() else { panic!() };
        for bad in [json!({ "lockMode": "blocks" }), json!({ "account": 101 }), json!({ "net": "regtest" }), json!({ "tcp": "" })] {
            assert!(command(&connect(bad.clone()).to_string(), None).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_payment_keeps_its_amounts_and_coins() {
        let coin = format!("{}:1", "ab".repeat(32));
        let mut v = json!({ "c": "sign", "outputs": [{ "address": " tb1q ", "sat": 2_100_000_000_000_000u64 }], "fee": "1.5", "coins": [coin], "includeLocked": true });
        let Command::BuildAndSign { recipients, fee_sat_vb, choice } = command(&v.to_string(), None).unwrap() else { panic!() };
        assert_eq!(recipients, [("tb1q".to_string(), 2_100_000_000_000_000)]);
        assert_eq!(fee_sat_vb, 1.5);
        assert_eq!(choice.coins.unwrap()[0].to_string(), coin);
        assert!(choice.include_locked);
        for (key, bad) in [("fee", json!("0")), ("fee", json!("NaN")), ("coins", json!(["x"])), ("coins", json!("x")), ("includeLocked", json!(null)), ("outputs", json!([{ "address": "a", "sat": -1 }]))] {
            let good = std::mem::replace(&mut v[key], bad.clone());
            assert!(command(&v.to_string(), None).is_err(), "{key} {bad}");
            v[key] = good;
        }
    }

    #[test]
    fn only_backups_and_descriptors_are_imported() {
        let import = |input: &str| command(&json!({ "c": "importBackup", "net": "signet", "input": input }).to_string(), None);
        assert!(import(" {} ").is_ok());
        assert!(import("wpkh([73c5da0a/84'/1'/0']tpub/<0;1>/*)").is_ok());
        assert!(import("/data/data/x").is_err());
    }

    #[test]
    fn forms_report_each_problem() {
        let ok = check(&json!({ "net": "mainnet", "kind": "wpkh", "account": 1, "lockMode": "none", "lockText": "", "backend": "electrum", "server": "example.com:50002", "tcp": "localhost" }).to_string());
        assert_eq!(ok, json!({ "lock": "", "path": "m/84'/0'/1' · Jade variant wpkh(k)", "server": "ssl://example.com:50002", "tcp": "localhost:30121", "tcpLocal": true }));
        let bad = check(&json!({ "net": "mainnet", "kind": "wpkh", "account": 1, "lockMode": "height", "lockText": "x", "backend": "esplora", "server": "http://example.com", "tcp": "a b" }).to_string());
        for key in ["lockError", "serverError", "tcpError"] {
            assert!(bad[key].is_string(), "{key}: {bad}");
        }
        assert_eq!(check("{}"), json!({}));
    }

    #[test]
    fn demo_and_options_are_complete() {
        let demo = demo();
        let names: Vec<&str> = demo["events"].as_array().unwrap().iter().map(|e| e["e"].as_str().unwrap()).collect();
        assert_eq!(names[..4], ["saved", "opened", "connected", "wallet"]);
        assert_eq!(demo["events"][3]["coins"][2]["status"], "locked");
        assert_eq!(options()["nets"].as_array().unwrap().len(), 4);
        assert_eq!(options()["hints"]["blocks"], "Blocks, 1 to 65535");
    }

    #[test]
    fn qr_codes_are_square() {
        let qr = qr("tb1qmxrw6qdh5g3ztfcwm0et5l8mvws4eva2xyz9").unwrap();
        let rows: Vec<&str> = qr.lines().collect();
        assert!(rows.len() >= 21 && rows.iter().all(|r| r.len() == rows.len()));
        assert!(rows[0].starts_with("11111110"));
    }
}
