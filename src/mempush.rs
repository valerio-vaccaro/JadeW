//! Broadcast through mempush.com instead of the wallet's own server.
//!
//! The site stores the transaction and pushes it to the network by itself,
//! so an accepted transaction is not in the mempool yet.

use anyhow::{anyhow, bail, Context, Result};
use bdk_wallet::bitcoin::consensus::encode::serialize_hex;
use bdk_wallet::bitcoin::Transaction;
use std::time::Duration;

use crate::wallet::Net;

/// The part of the site for this network.
pub fn network_url(net: Net) -> &'static str {
    match net {
        Net::Mainnet => "https://mempush.com/mainchain",
        Net::Testnet3 => "https://mempush.com/testnetv3",
        Net::Testnet4 => "https://mempush.com/testnetv4",
        Net::Signet => "https://mempush.com/signet",
    }
}

/// Page with the state of a submitted transaction.
pub fn transaction_url(net: Net, txid: &str) -> String {
    format!("{}/transaction/{txid}", network_url(net))
}

/// Hand a signed transaction to the site. Returns its txid.
pub fn submit(net: Net, tx: &Transaction) -> Result<String> {
    submit_to(network_url(net), tx)
}

fn submit_to(base: &str, tx: &Transaction) -> Result<String> {
    let reply = ureq::post(&format!("{base}/transaction/submit"))
        .timeout(Duration::from_secs(30))
        .send_json(serde_json::json!({ "raw_tx": serialize_hex(tx) }));
    let reply: serde_json::Value = match reply {
        Ok(reply) => reply.into_json().context("mempush.com sent an unexpected reply")?,
        Err(ureq::Error::Status(code, reply)) => {
            let reason = reply
                .into_json::<serde_json::Value>()
                .ok()
                .and_then(|v| v["error"].as_str().map(str::to_string))
                .unwrap_or_else(|| format!("HTTP status {code}"));
            bail!("mempush.com refused the transaction: {reason}");
        }
        Err(e) => return Err(anyhow!("cannot reach mempush.com: {e}")),
    };
    let txid = tx.compute_txid().to_string();
    if reply["txid"].as_str() != Some(&txid) {
        bail!("mempush.com did not confirm transaction {txid}");
    }
    Ok(txid)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bdk_wallet::bitcoin::{absolute, transaction};
    use std::io::{Read, Write};

    /// Answer one request and return what was sent.
    fn exchange(status: &str, body: String, tx: &Transaction) -> (Result<String>, String) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}/signet", listener.local_addr().unwrap());
        let reply = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let (mut request, mut part) = (String::new(), [0; 4096]);
            while !request.ends_with('}') {
                let n = stream.read(&mut part).unwrap();
                assert!(n > 0, "incomplete request: {request}");
                request.push_str(std::str::from_utf8(&part[..n]).unwrap());
            }
            stream.write_all(reply.as_bytes()).unwrap();
            request
        });
        (submit_to(&base, tx), server.join().unwrap())
    }

    #[test]
    fn submits_the_hex_and_checks_the_reply() {
        let tx = Transaction {
            version: transaction::Version::TWO,
            lock_time: absolute::LockTime::ZERO,
            input: vec![Default::default()],
            output: vec![],
        };
        let txid = tx.compute_txid().to_string();
        let (result, request) = exchange("201 CREATED", format!("{{\"txid\":\"{txid}\"}}"), &tx);
        assert_eq!(result.unwrap(), txid);
        assert!(request.starts_with("POST /signet/transaction/submit "), "{request}");
        assert!(request.contains(&format!("{{\"raw_tx\":\"{}\"}}", serialize_hex(&tx))), "{request}");

        let (result, _) = exchange("400 BAD REQUEST", "{\"error\":\"bad hex\"}".into(), &tx);
        assert!(result.unwrap_err().to_string().contains("bad hex"));
        let (result, _) = exchange("200 OK", "{\"txid\":\"00\"}".into(), &tx);
        assert!(result.is_err(), "another txid is not a success");
    }

    #[test]
    fn every_network_has_its_own_page() {
        assert_eq!(transaction_url(Net::Mainnet, "ab"), "https://mempush.com/mainchain/transaction/ab");
        let mut urls = Net::ALL.map(network_url).to_vec();
        urls.sort_unstable();
        urls.dedup();
        assert_eq!(urls.len(), Net::ALL.len());
    }
}
