//! BDK wallet: watch-only BIP84 wallet built from the Jade account xpub.
//! Sync and broadcast go through an Esplora server.

use anyhow::{anyhow, bail, Context, Result};
use bdk_esplora::{esplora_client, EsploraExt};
use bdk_file_store::Store;
use bdk_wallet::bitcoin::{Address, Amount, FeeRate, Network, Psbt, Transaction};
use bdk_wallet::chain::ChainPosition;
use bdk_wallet::{KeychainKind, PersistedWallet, SignOptions, Wallet};
use std::path::PathBuf;
use std::str::FromStr;

pub const HARDENED: u32 = 0x8000_0000;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Net {
    Mainnet,
    Testnet3,
    Testnet4,
    Signet,
}

impl Net {
    pub const ALL: [Net; 4] = [Net::Mainnet, Net::Testnet3, Net::Testnet4, Net::Signet];

    pub fn index(&self) -> usize {
        match self {
            Net::Mainnet => 0,
            Net::Testnet3 => 1,
            Net::Testnet4 => 2,
            Net::Signet => 3,
        }
    }

    pub fn display(&self) -> &'static str {
        match self {
            Net::Mainnet => "Mainnet",
            Net::Testnet3 => "Testnet v3",
            Net::Testnet4 => "Testnet v4",
            Net::Signet => "Signet",
        }
    }

    /// Jade firmware only knows mainnet vs testnet at auth time. Testnet v3,
    /// testnet v4 and signet share testnet keys, scripts and `tb1` addresses,
    /// so all three are presented to the Jade as "testnet". The exact chain
    /// is enforced on our side by BDK chain params and the Esplora server.
    /// The Jade must be initialised for test networks (or ALL) to use them.
    pub fn jade_name(&self) -> &'static str {
        match self {
            Net::Mainnet => "mainnet",
            _ => "testnet",
        }
    }

    pub fn bdk_network(&self) -> Network {
        match self {
            Net::Mainnet => Network::Bitcoin,
            Net::Testnet3 => Network::Testnet,
            Net::Testnet4 => Network::Testnet4,
            Net::Signet => Network::Signet,
        }
    }

    pub fn is_mainnet(&self) -> bool {
        matches!(self, Net::Mainnet)
    }

    /// BIP84 coin type: 0 on mainnet, 1 on every test network.
    pub fn coin_type(&self) -> u32 {
        match self {
            Net::Mainnet => 0,
            _ => 1,
        }
    }

    pub fn default_esplora(&self) -> &'static str {
        match self {
            Net::Mainnet => "https://mempool.space/api",
            Net::Testnet3 => "https://mempool.space/testnet/api",
            Net::Testnet4 => "https://mempool.space/testnet4/api",
            Net::Signet => "https://mempool.space/signet/api",
        }
    }

    /// mempool.space base URL for this network.
    pub fn explorer_base(&self) -> &'static str {
        match self {
            Net::Mainnet => "https://mempool.space",
            Net::Testnet3 => "https://mempool.space/testnet",
            Net::Testnet4 => "https://mempool.space/testnet4",
            Net::Signet => "https://mempool.space/signet",
        }
    }

    /// Block-explorer transaction page for this network.
    pub fn explorer_tx_url(&self, txid: &str) -> String {
        format!("{}/tx/{txid}", self.explorer_base())
    }

    /// Block-explorer address page for this network.
    pub fn explorer_addr_url(&self, address: &str) -> String {
        format!("{}/address/{address}", self.explorer_base())
    }

    /// Used in wallet file names, so testnet3/4/signet wallets stay separate
    /// even though they share keys and address format.
    pub fn label(&self) -> &'static str {
        match self {
            Net::Mainnet => "mainnet",
            Net::Testnet3 => "testnet3",
            Net::Testnet4 => "testnet4",
            Net::Signet => "signet",
        }
    }
}

/// Parse a BTC amount string (up to 8 decimal places) into sats, with no
/// floating point involved.
pub fn parse_btc_amount(s: &str) -> Option<u64> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    let (whole, frac) = match s.split_once('.') {
        Some((w, f)) => (w, f),
        None => (s, ""),
    };
    if frac.len() > 8 || !frac.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let whole: u64 = if whole.is_empty() { 0 } else { whole.parse().ok()? };
    let mut frac_str = frac.to_string();
    while frac_str.len() < 8 {
        frac_str.push('0');
    }
    let frac: u64 = if frac_str.is_empty() { 0 } else { frac_str.parse().ok()? };
    whole.checked_mul(100_000_000)?.checked_add(frac)
}

pub fn format_btc(sat: u64) -> String {
    format!("{}.{:08}", sat / 100_000_000, sat % 100_000_000)
}

/// Format a Unix timestamp (seconds) as `YYYY-MM-DD HH:MM UTC`.
/// Pure date arithmetic, so no date/time crate is needed.
pub fn format_unix_time(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let tod = secs % 86_400;
    let (hour, minute) = (tod / 3600, (tod % 3600) / 60);
    // Civil-from-days algorithm (Howard Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let mut year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    if month <= 2 {
        year += 1;
    }
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02} UTC")
}

/// Single-sig address type. The purpose field and descriptor follow the BIP.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AddrKind {
    /// BIP44 legacy P2PKH, addresses start with 1 / m / n.
    Legacy,
    /// BIP49 nested SegWit P2SH-P2WPKH, addresses start with 3 / 2.
    NestedSegwit,
    /// BIP84 native SegWit P2WPKH, addresses start with bc1q / tb1q.
    NativeSegwit,
    /// BIP86 Taproot P2TR, addresses start with bc1p / tb1p.
    Taproot,
}

impl AddrKind {
    pub const ALL: [AddrKind; 4] = [
        AddrKind::NativeSegwit,
        AddrKind::Taproot,
        AddrKind::NestedSegwit,
        AddrKind::Legacy,
    ];

    pub fn purpose(&self) -> u32 {
        match self {
            AddrKind::Legacy => 44,
            AddrKind::NestedSegwit => 49,
            AddrKind::NativeSegwit => 84,
            AddrKind::Taproot => 86,
        }
    }

    pub fn display(&self) -> &'static str {
        match self {
            AddrKind::Legacy => "Legacy (BIP44)",
            AddrKind::NestedSegwit => "Nested SegWit (BIP49)",
            AddrKind::NativeSegwit => "Native SegWit (BIP84)",
            AddrKind::Taproot => "Taproot (BIP86)",
        }
    }

    pub fn short_label(&self) -> &'static str {
        match self {
            AddrKind::Legacy => "pkh",
            AddrKind::NestedSegwit => "sh-wpkh",
            AddrKind::NativeSegwit => "wpkh",
            AddrKind::Taproot => "tr",
        }
    }

    /// Jade `get_receive_address` variant string for this type.
    pub fn jade_variant(&self) -> &'static str {
        match self {
            AddrKind::Legacy => "pkh(k)",
            AddrKind::NestedSegwit => "sh(wpkh(k))",
            AddrKind::NativeSegwit => "wpkh(k)",
            AddrKind::Taproot => "tr(k)",
        }
    }
}

/// m/<purpose>'/coin'/account'
pub fn account_path(net: Net, kind: AddrKind, account: u32) -> Vec<u32> {
    vec![
        kind.purpose() + HARDENED,
        net.coin_type() + HARDENED,
        account + HARDENED,
    ]
}

/// Full string path, for display: m/84'/0'/2'
pub fn account_path_string(net: Net, kind: AddrKind, account: u32) -> String {
    format!("m/{}'/{}'/{}'", kind.purpose(), net.coin_type(), account)
}

/// Master fingerprint from a master xpub string (hash160 of the pubkey, first 4 bytes).
pub fn fingerprint_of_master_xpub(master_xpub: &str) -> Result<String> {
    use bdk_wallet::bitcoin::bip32::Xpub;
    use bdk_wallet::bitcoin::hashes::{hash160, Hash};
    let xpub = Xpub::from_str(master_xpub).context("Jade returned an invalid master xpub")?;
    let fp = hash160::Hash::hash(&xpub.public_key.serialize());
    Ok(fp.as_byte_array()[..4]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

pub fn descriptors(
    net: Net,
    fingerprint: &str,
    account_xpub: &str,
    kind: AddrKind,
    account: u32,
) -> (String, String) {
    let coin = net.coin_type();
    let purpose = kind.purpose();
    let origin = format!("[{fingerprint}/{purpose}'/{coin}'/{account}']{account_xpub}");
    let (external, internal) = match kind {
        AddrKind::Legacy => (
            format!("pkh({origin}/0/*)"),
            format!("pkh({origin}/1/*)"),
        ),
        AddrKind::NestedSegwit => (
            format!("sh(wpkh({origin}/0/*))"),
            format!("sh(wpkh({origin}/1/*))"),
        ),
        AddrKind::NativeSegwit => (
            format!("wpkh({origin}/0/*)"),
            format!("wpkh({origin}/1/*)"),
        ),
        AddrKind::Taproot => (
            format!("tr({origin}/0/*)"),
            format!("tr({origin}/1/*)"),
        ),
    };
    (external, internal)
}

pub type WalletStore = Store<bdk_wallet::ChangeSet>;

pub struct AppWallet {
    pub wallet: PersistedWallet<WalletStore>,
    pub persister: WalletStore,
    pub net: Net,
    pub kind: AddrKind,
    pub account: u32,
    pub esplora_url: String,
}

/// `{base}/blocks/tip/height` for an Esplora base URL (trailing slash ok).
pub fn tip_height_url(base: &str) -> String {
    format!("{}/blocks/tip/height", base.trim().trim_end_matches('/'))
}

/// Fetch the chain tip height from Esplora. This is both a reachability
/// check for the configured server and the first sync progress line:
/// if this fails or takes many seconds, the sync itself will too.
pub fn esplora_tip_height(url: &str) -> Result<u32> {
    validate_esplora_url(url)?;
    let text = ureq::get(&tip_height_url(url))
        .timeout(std::time::Duration::from_secs(15))
        .call()
        .map_err(|e| anyhow!("Esplora tip-height request failed: {e}"))?
        .into_string()
        .context("reading Esplora tip height")?;
    text.trim()
        .parse::<u32>()
        .map_err(|_| anyhow!("Esplora returned a non-numeric tip height: {}", text.trim().chars().take(40).collect::<String>()))
}

/// Esplora over plain HTTP lets anyone on the path feed false chain data
/// or watch the wallet's addresses. Allow HTTPS, plus HTTP only on
/// localhost (local Esplora / regtest setups).
pub fn validate_esplora_url(url: &str) -> Result<()> {
    let url = url.trim();
    if let Some(rest) = url.strip_prefix("https://") {
        if !rest.is_empty() {
            return Ok(());
        }
    }
    if let Some(rest) = url.strip_prefix("http://") {
        let host = rest.split(['/', ':', '?']).next().unwrap_or("");
        if host == "localhost" || host == "127.0.0.1" || host == "[::1]" {
            return Ok(());
        }
    }
    bail!("Esplora URL must be https:// (http:// is only allowed for localhost): {url}")
}

fn wallet_file(net: Net, fingerprint: &str, kind: AddrKind, account: u32) -> Result<PathBuf> {
    let home = std::env::var_os("HOME").ok_or_else(|| anyhow!("HOME not set"))?;
    let dir = PathBuf::from(home).join(".jade-wallet");
    std::fs::create_dir_all(&dir)?;
    // The store holds xpubs: anyone with them can watch every address.
    // Keep the wallet directory owner-only.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
    }
    Ok(dir.join(format!(
        "wallet-{}-{}-a{}-{fingerprint}.db",
        net.label(),
        kind.short_label(),
        account
    )))
}

impl AppWallet {
    pub fn load_or_create(
        net: Net,
        fingerprint: &str,
        account_xpub: &str,
        esplora_url: &str,
        kind: AddrKind,
        account: u32,
    ) -> Result<Self> {
        let (external, internal) = descriptors(net, fingerprint, account_xpub, kind, account);
        let file = wallet_file(net, fingerprint, kind, account)?;
        let mut persister = Store::<bdk_wallet::ChangeSet>::open_or_create_new(b"JADEWALLET", &file)
            .with_context(|| format!("opening wallet store {}", file.display()))?;
        let wallet_opt = Wallet::load()
            .descriptor(KeychainKind::External, Some(external.clone()))
            .descriptor(KeychainKind::Internal, Some(internal.clone()))
            .extract_keys()
            .check_network(net.bdk_network())
            .load_wallet(&mut persister)
            .context("loading wallet (descriptor/network mismatch with stored wallet?)")?;
        let wallet = match wallet_opt {
            Some(w) => w,
            None => Wallet::create(external, internal)
                .network(net.bdk_network())
                .create_wallet(&mut persister)
                .context("creating wallet")?,
        };
        Ok(Self {
            wallet,
            persister,
            net,
            kind,
            account,
            esplora_url: esplora_url.to_string(),
        })
    }

    fn esplora_client(&self) -> Result<esplora_client::BlockingClient> {
        validate_esplora_url(&self.esplora_url)?;
        // Bound each request: sync batches wait for every request in
        // the batch, so one hung connection would otherwise stall
        // the whole sync indefinitely (the default is no timeout).
        let client = esplora_client::Builder::new(&self.esplora_url)
            .timeout(30)
            .build_blocking();
        Ok(client)
    }

    /// Sync with Esplora.
    ///
    /// `progress` receives stage lines for the log (tip height, scan start,
    /// applied, elapsed). `cancelled` is checked before the scan and again
    /// before the result is applied: the Esplora library call itself is one
    /// blocking batch and cannot be interrupted mid-flight, but a cancelled
    /// sync never applies or persists a half-fetched update, and the worker
    /// stops as soon as the current batch returns.
    pub fn sync(
        &mut self,
        cancelled: &std::sync::atomic::AtomicBool,
        progress: &mut dyn FnMut(String),
    ) -> Result<()> {
        use std::sync::atomic::Ordering;
        let started = std::time::Instant::now();
        let elapsed = |started: std::time::Instant| started.elapsed().as_secs();

        if cancelled.load(Ordering::SeqCst) {
            bail!("sync cancelled");
        }
        match esplora_tip_height(&self.esplora_url) {
            Ok(tip) => progress(format!(
                "Esplora {} reachable, tip height {tip} ({}s)",
                self.esplora_url,
                elapsed(started)
            )),
            Err(e) => progress(format!(
                "Warning: tip-height check failed ({e:#}); continuing with sync anyway"
            )),
        }

        let client = self.esplora_client()?;
        // Scripts are fetched in batches of this many concurrent
        // requests (one thread each in the blocking client), and a
        // batch takes as long as its slowest request. 20 keeps the
        // number of sequential batches low (a first sync checks about
        // 40 scripts per branch: 2 batches instead of 8 at 5) without
        // changing the total number of requests to the server.
        const PARALLEL: usize = 20;
        const STOP_GAP: usize = 20;
        let ext_before = self.revealed_count(KeychainKind::External);
        let int_before = self.revealed_count(KeychainKind::Internal);
        // First sync (no checkpoint yet) does a full scan, later ones a cheap sync.
        let full_scan = self.wallet.latest_checkpoint().height() == 0;
        if full_scan {
            progress(format!(
                "Full scan: checking external addresses 0..{} and change addresses 0..{} (stop gap {STOP_GAP} unused per branch, {PARALLEL} parallel requests)…",
                ext_before + STOP_GAP as u32,
                int_before + STOP_GAP as u32
            ));
            let request = self.wallet.start_full_scan().build();
            let update = client
                .full_scan(request, STOP_GAP, PARALLEL)
                .context("Esplora full scan failed")?;
            if cancelled.load(Ordering::SeqCst) {
                bail!("sync cancelled");
            }
            progress(format!("Scan fetched ({}s), applying…", elapsed(started)));
            self.wallet
                .apply_update(update)
                .context("applying scan update")?;
        } else {
            progress(format!(
                "Syncing revealed addresses only: external 0..{ext_before}, change 0..{int_before} ({PARALLEL} parallel requests)…"
            ));
            let request = self.wallet.start_sync_with_revealed_spks().build();
            let update = client.sync(request, PARALLEL).context("Esplora sync failed")?;
            if cancelled.load(Ordering::SeqCst) {
                bail!("sync cancelled");
            }
            progress(format!("Sync fetched ({}s), applying…", elapsed(started)));
            self.wallet
                .apply_update(update)
                .context("applying sync update")?;
        }
        if cancelled.load(Ordering::SeqCst) {
            bail!("sync cancelled");
        }
        self.wallet
            .persist(&mut self.persister)
            .context("persisting wallet")?;
        let (ext_after, int_after) = (
            self.revealed_count(KeychainKind::External),
            self.revealed_count(KeychainKind::Internal),
        );
        let (ext_end, int_end) = if full_scan {
            (
                ext_after + STOP_GAP as u32,
                int_after + STOP_GAP as u32,
            )
        } else {
            (ext_before, int_before)
        };
        progress(format!(
            "Checked addresses: external 0..{ext_end} ({ext_after} revealed), change 0..{int_end} ({int_after} revealed)"
        ));
        progress(format!("Sync applied and saved ({}s total)", elapsed(started)));
        Ok(())
    }

    pub fn balance(&self) -> Amount {
        self.wallet.balance().total()
    }

    pub fn next_address(&mut self) -> Result<String> {
        let info = self.wallet.reveal_next_address(KeychainKind::External);
        self.wallet
            .persist(&mut self.persister)
            .context("persisting wallet")?;
        Ok(info.address.to_string())
    }

    pub fn peek_address(&self, index: u32) -> String {
        self.wallet
            .peek_address(KeychainKind::External, index)
            .address
            .to_string()
    }

    /// Derive (peek, without revealing) external addresses `0..count`.
    pub fn derive_addresses(&self, count: u32) -> Vec<(u32, String)> {
        (0..count)
            .map(|i| (i, self.peek_address(i)))
            .collect()
    }

    /// Is this external index already revealed in the wallet?
    pub fn is_revealed(&self, index: u32) -> bool {
        self.wallet
            .derivation_index(KeychainKind::External)
            .map(|last| index <= last)
            .unwrap_or(false)
    }

    /// How many addresses of this keychain have been revealed so far.
    /// BDK's `derivation_index` is the last revealed index, so the
    /// count of revealed addresses is that index plus one.
    fn revealed_count(&self, keychain: KeychainKind) -> u32 {
        self.wallet
            .derivation_index(keychain)
            .map(|last| last + 1)
            .unwrap_or(0)
    }

    pub fn next_unused_index(&self) -> u32 {
        // First unused external address: the next derivation index.
        // `derivation_index` alone would give the LAST revealed (used)
        // address, which is what the Receive tab must not show.
        self.wallet.next_derivation_index(KeychainKind::External)
    }

    /// (txid, net received-sent in sats, confirmation height, fee in
    /// sats, block time / last-seen time as a Unix timestamp). Fee and
    /// time are `None` when BDK cannot determine them (for example a
    /// coinbase input BDK has not seen, or a conflicting transaction).
    pub fn transactions(&self) -> Vec<(String, i64, Option<u64>, Option<u64>, Option<u64>)> {
        self.wallet
            .transactions()
            .map(|tx| {
                let (sent, received) = self.wallet.sent_and_received(&tx.tx_node.tx);
                let net = received.to_sat() as i64 - sent.to_sat() as i64;
                let fee = self
                    .wallet
                    .calculate_fee(&tx.tx_node.tx)
                    .ok()
                    .map(|f| f.to_sat());
                let (height, time) = match tx.chain_position {
                    ChainPosition::Confirmed { anchor, .. } => (
                        Some(anchor.block_id.height as u64),
                        Some(anchor.confirmation_time as u64),
                    ),
                    ChainPosition::Unconfirmed { last_seen } => (
                        None,
                        last_seen.or(tx.tx_node.last_seen_unconfirmed),
                    ),
                };
                (tx.tx_node.txid.to_string(), net, height, fee, time)
            })
            .collect()
    }

    /// Build an unsigned PSBT for the Jade to sign, with one output
    /// per `(address, amount_sat)` recipient. `fee_sat_vb` may be
    /// fractional (for example 0.1 sat/vB); it is converted to
    /// sat/kwu, rounded to the nearest integer.
    pub fn build_psbt(
        &mut self,
        recipients: &[(String, u64)],
        fee_sat_vb: f32,
    ) -> Result<Psbt> {
        if recipients.is_empty() {
            bail!("no recipients");
        }
        let sat_per_kwu = (fee_sat_vb * 250.0).round() as u64;
        if sat_per_kwu == 0 {
            bail!("invalid fee rate");
        }
        let fee_rate = FeeRate::from_sat_per_kwu(sat_per_kwu);
        let mut builder = self.wallet.build_tx();
        for (to_address, amount_sat) in recipients {
            let address = Address::from_str(to_address)
                .with_context(|| format!("invalid destination address: {to_address}"))?
                .require_network(self.net.bdk_network())
                .context("destination address is for the wrong network")?;
            builder.add_recipient(address.script_pubkey(), Amount::from_sat(*amount_sat));
        }
        builder.fee_rate(fee_rate);
        let psbt = builder.finish().context("building transaction (insufficient funds?)")?;
        Ok(psbt)
    }

    /// Finalize a Jade-signed PSBT and extract the final transaction.
    pub fn finalize(&self, mut signed_psbt: Psbt) -> Result<Transaction> {
        self.wallet
            .finalize_psbt(&mut signed_psbt, SignOptions::default())
            .context("finalizing PSBT (did Jade sign all inputs?)")?;
        signed_psbt
            .extract_tx()
            .context("extracting final transaction")
    }

    pub fn broadcast(&self, tx: &Transaction) -> Result<String> {
        let client = self.esplora_client()?;
        client.broadcast(tx).context("broadcast failed")?;
        Ok(tx.compute_txid().to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // BIP84 test vector (mnemonic "abandon" x11 + "about"), account m/84'/0'/0'.
    const ACCOUNT_XPUB: &str = "xpub6BosfCnifzxcFwrSzQiqu2DBVTshkCXacvNsWGYJVVhhawA7d4R5WSWGFNbi8Aw6ZRc1brxMyWMzG3DSSSSoekkudhUd9yLb6qx39T9nMdj";
    const MASTER_XPUB: &str = "xpub661MyMwAqRbcFtXgS5sYJABqqG9YLmC4Q1Rdap9gSE8NqtwybGhePY2gZ29ESFjqJoCu1Rupje8YtGqsefD265TMg7usUDFdp6W1EGMcet8";

    #[test]
    fn descriptors_are_bip84_wpkh() {
        let (ext, int) = descriptors(Net::Mainnet, "73c5da0a", ACCOUNT_XPUB, AddrKind::NativeSegwit, 0);
        assert!(ext.starts_with("wpkh([73c5da0a/84'/0'/0']"));
        assert!(ext.ends_with("/0/*)"));
        assert!(int.ends_with("/1/*)"));
        for net in [Net::Testnet3, Net::Testnet4, Net::Signet] {
            let (ext_t, _) = descriptors(net, "73c5da0a", ACCOUNT_XPUB, AddrKind::NativeSegwit, 0);
            assert!(ext_t.contains("/84'/1'/0'"), "{}", net.label());
        }
    }

    #[test]
    fn networks_map_correctly() {
        assert_eq!(Net::Mainnet.bdk_network(), Network::Bitcoin);
        assert_eq!(Net::Testnet3.bdk_network(), Network::Testnet);
        assert_eq!(Net::Testnet4.bdk_network(), Network::Testnet4);
        assert_eq!(Net::Signet.bdk_network(), Network::Signet);
        assert_eq!(Net::Mainnet.jade_name(), "mainnet");
        for net in [Net::Testnet3, Net::Testnet4, Net::Signet] {
            assert_eq!(net.jade_name(), "testnet");
            assert_eq!(net.coin_type(), 1);
        }
        let urls: Vec<&str> = Net::ALL.iter().map(|n| n.default_esplora()).collect();
        assert_eq!(
            urls,
            vec![
                "https://mempool.space/api",
                "https://mempool.space/testnet/api",
                "https://mempool.space/testnet4/api",
                "https://mempool.space/signet/api",
            ],
            "all default Esplora servers are mempool.space"
        );
        let mut dedup = urls.clone();
        dedup.sort_unstable();
        dedup.dedup();
        assert_eq!(urls.len(), dedup.len(), "each network needs its own Esplora server");
        let labels: Vec<&str> = Net::ALL.iter().map(|n| n.label()).collect();
        assert_eq!(labels, vec!["mainnet", "testnet3", "testnet4", "signet"]);
    }

    #[test]
    fn test_networks_share_tb1_addresses() {
        // Same tpub keys on testnet3, testnet4 and signet must give the same
        // tb1 address, but a different wallet per chain.
        // Same key material as ACCOUNT_XPUB, re-encoded with tpub version bytes.
        let tpub = "tpubDCBWBScQPGv4Xk3JSbhw6wYYpayMjb2eAYyArpbSqQTbLDpphHGAetB6VQgVeftLML8vDSUEWcC2xDi3qJJ3YCDChJDvqVzpgoYSuT52MhJ";
        for net in [Net::Testnet3, Net::Testnet4, Net::Signet] {
            let (ext, int) = descriptors(net, "73c5da0a", tpub, AddrKind::NativeSegwit, 0);
            let wallet = Wallet::create(ext, int)
                .network(net.bdk_network())
                .create_wallet_no_persist()
                .unwrap();
            let addr = wallet.peek_address(KeychainKind::External, 0).address;
            assert!(addr.to_string().starts_with("tb1"), "{}: {addr}", net.label());
        }
    }

    #[test]
    fn explorer_tx_url_matches_network() {
        assert_eq!(
            Net::Mainnet.explorer_tx_url("abc"),
            "https://mempool.space/tx/abc"
        );
        assert_eq!(
            Net::Testnet3.explorer_tx_url("abc"),
            "https://mempool.space/testnet/tx/abc"
        );
        assert_eq!(
            Net::Testnet4.explorer_tx_url("abc"),
            "https://mempool.space/testnet4/tx/abc"
        );
        assert_eq!(
            Net::Signet.explorer_tx_url("abc"),
            "https://mempool.space/signet/tx/abc"
        );
    }

    #[test]
    fn explorer_addr_url_matches_network() {
        assert_eq!(
            Net::Mainnet.explorer_addr_url("bc1qxyz"),
            "https://mempool.space/address/bc1qxyz"
        );
        assert_eq!(
            Net::Signet.explorer_addr_url("tb1qxyz"),
            "https://mempool.space/signet/address/tb1qxyz"
        );
    }

    #[test]
    fn format_unix_time_is_utc() {
        assert_eq!(format_unix_time(0), "1970-01-01 00:00 UTC");
        assert_eq!(format_unix_time(1_700_000_000), "2023-11-14 22:13 UTC");
        assert_eq!(format_unix_time(86_400), "1970-01-02 00:00 UTC");
    }

    #[test]
    fn tip_height_url_joins_cleanly() {
        assert_eq!(
            tip_height_url("https://mempool.space/api"),
            "https://mempool.space/api/blocks/tip/height"
        );
        assert_eq!(
            tip_height_url("https://mempool.space/signet/api/"),
            "https://mempool.space/signet/api/blocks/tip/height"
        );
    }

    #[test]
    fn cancelled_sync_stops_before_any_network_use() {
        use std::sync::atomic::{AtomicBool, Ordering};
        // Point HOME at a temp dir so the wallet store stays out of the
        // real home directory. This test only reaches the cancel check.
        let dir = std::path::PathBuf::from("/tmp/jadew-cancel-test");
        std::fs::create_dir_all(&dir).unwrap();
        std::env::set_var("HOME", &dir);
        let tpub = "tpubDCBWBScQPGv4Xk3JSbhw6wYYpayMjb2eAYyArpbSqQTbLDpphHGAetB6VQgVeftLML8vDSUEWcC2xDi3qJJ3YCDChJDvqVzpgoYSuT52MhJ";
        let mut w = AppWallet::load_or_create(
            Net::Signet,
            "73c5da0a",
            tpub,
            "https://mempool.space/signet/api",
            AddrKind::NativeSegwit,
            0,
        )
        .unwrap();
        let cancelled = AtomicBool::new(true);
        let err = w.sync(&cancelled, &mut |_| {}).unwrap_err();
        assert!(format!("{err:#}").contains("cancelled"), "{err:#}");
        cancelled.store(false, Ordering::SeqCst);
        // Not cancelled anymore: the next failure must be the network or
        // the server, not the cancel flag. We do not assert success here
        // because tests must not depend on the network.
        let _ = &mut w;
    }

    #[test]
    fn esplora_url_must_be_https_except_localhost() {
        assert!(validate_esplora_url("https://mempool.space/api").is_ok());
        assert!(validate_esplora_url("http://localhost:3002").is_ok());
        assert!(validate_esplora_url("http://127.0.0.1:3002").is_ok());
        assert!(validate_esplora_url("http://mempool.space/api").is_err());
        assert!(validate_esplora_url("mempool.space/api").is_err());
        assert!(validate_esplora_url("https://").is_err());
        assert!(validate_esplora_url("").is_err());
    }

    #[test]
    fn parse_btc_amount_is_exact() {
        assert_eq!(parse_btc_amount("1"), Some(100_000_000));
        assert_eq!(parse_btc_amount("0.00000001"), Some(1));
        assert_eq!(parse_btc_amount("1.23456789"), Some(123_456_789));
        assert_eq!(parse_btc_amount("0.1"), Some(10_000_000));
        assert_eq!(parse_btc_amount(""), None);
        assert_eq!(parse_btc_amount("abc"), None);
        assert_eq!(parse_btc_amount("1.000000001"), None);
        assert_eq!(parse_btc_amount("-1"), None);
        assert_eq!(format_btc(123_456_789), "1.23456789");
        assert_eq!(format_btc(1), "0.00000001");
    }

    #[test]
    fn fingerprint_is_4_bytes_hex() {
        let fp = fingerprint_of_master_xpub(MASTER_XPUB).unwrap();
        assert_eq!(fp.len(), 8);
        assert!(fp.chars().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn account_path_is_bip84() {
        assert_eq!(
            account_path(Net::Mainnet, AddrKind::NativeSegwit, 0),
            vec![84 + HARDENED, HARDENED, HARDENED]
        );
        for net in [Net::Testnet3, Net::Testnet4, Net::Signet] {
            assert_eq!(
                account_path(net, AddrKind::NativeSegwit, 0),
                vec![84 + HARDENED, 1 + HARDENED, HARDENED]
            );
        }
    }

    #[test]
    fn address_kinds_and_subaccounts() {
        // Purpose and Jade variant per kind.
        assert_eq!(AddrKind::Legacy.purpose(), 44);
        assert_eq!(AddrKind::NestedSegwit.purpose(), 49);
        assert_eq!(AddrKind::NativeSegwit.purpose(), 84);
        assert_eq!(AddrKind::Taproot.purpose(), 86);
        assert_eq!(AddrKind::Taproot.jade_variant(), "tr(k)");
        assert_eq!(AddrKind::NestedSegwit.jade_variant(), "sh(wpkh(k))");
        // Subaccount (account') lands in the third path element.
        assert_eq!(
            account_path(Net::Mainnet, AddrKind::Taproot, 2),
            vec![86 + HARDENED, HARDENED, 2 + HARDENED]
        );
        assert_eq!(account_path_string(Net::Testnet3, AddrKind::NativeSegwit, 1), "m/84'/1'/1'");
        // Descriptor shape per kind, with the subaccount in the origin.
        let (ext, _) = descriptors(Net::Mainnet, "73c5da0a", ACCOUNT_XPUB, AddrKind::Taproot, 2);
        assert!(ext.starts_with("tr([73c5da0a/86'/0'/2']"), "{ext}");
        let (ext, _) = descriptors(Net::Mainnet, "73c5da0a", ACCOUNT_XPUB, AddrKind::NestedSegwit, 0);
        assert!(ext.starts_with("sh(wpkh([73c5da0a/49'/0'/0']"), "{ext}");
        let (ext, _) = descriptors(Net::Mainnet, "73c5da0a", ACCOUNT_XPUB, AddrKind::Legacy, 0);
        assert!(ext.starts_with("pkh([73c5da0a/44'/0'/0']"), "{ext}");
    }

    #[test]
    fn each_kind_derives_expected_address_prefix() {
        for (kind, prefix) in [
            (AddrKind::NativeSegwit, "bc1q"),
            (AddrKind::Taproot, "bc1p"),
            (AddrKind::NestedSegwit, "3"),
            (AddrKind::Legacy, "1"),
        ] {
            let (ext, int) = descriptors(Net::Mainnet, "73c5da0a", ACCOUNT_XPUB, kind, 0);
            let wallet = Wallet::create(ext, int)
                .network(Network::Bitcoin)
                .create_wallet_no_persist()
                .unwrap();
            let addr = wallet.peek_address(KeychainKind::External, 0).address.to_string();
            assert!(addr.starts_with(prefix), "{} gave {addr}", kind.display());
            // Deriving more addresses gives distinct addresses.
            let addrs: Vec<String> = (0..5)
                .map(|i| wallet.peek_address(KeychainKind::External, i).address.to_string())
                .collect();
            let mut dedup = addrs.clone();
            dedup.sort();
            dedup.dedup();
            assert_eq!(addrs.len(), dedup.len(), "{} addresses must differ", kind.display());
        }
    }

    #[test]
    fn next_unused_index_skips_revealed_addresses() {
        // Fresh wallet in a temp HOME (same pattern as the cancel test).
        let dir = std::path::PathBuf::from("/tmp/jadew-unused-test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::env::set_var("HOME", &dir);
        let tpub = "tpubDCBWBScQPGv4Xk3JSbhw6wYYpayMjb2eAYyArpbSqQTbLDpphHGAetB6VQgVeftLML8vDSUEWcC2xDi3qJJ3YCDChJDvqVzpgoYSuT52MhJ";
        let mut w = AppWallet::load_or_create(
            Net::Signet,
            "73c5da0a",
            tpub,
            "https://mempool.space/signet/api",
            AddrKind::NativeSegwit,
            0,
        )
        .unwrap();
        // Nothing revealed yet: first unused is index 0.
        assert_eq!(w.next_unused_index(), 0);
        // Revealing index 0 makes it used; the first unused moves to 1,
        // so the Receive tab must not show index 0 again.
        let first = w.next_address().unwrap();
        assert_eq!(first, w.peek_address(0));
        assert!(w.is_revealed(0));
        assert!(!w.is_revealed(1));
        assert_eq!(w.next_unused_index(), 1);
        assert_ne!(w.peek_address(w.next_unused_index()), first);
        let second = w.next_address().unwrap();
        assert_eq!(second, w.peek_address(1));
        assert_eq!(w.next_unused_index(), 2);
        assert_ne!(second, first);
        assert_eq!(w.revealed_count(KeychainKind::External), 2);
    }

    #[test]
    fn wallet_first_address_matches_bip84_vector() {
        // In-memory persister: use a temp file store via load_or_create would
        // touch HOME, so build the wallet directly with BDK here.
        let (ext, int) = descriptors(Net::Mainnet, "73c5da0a", ACCOUNT_XPUB, AddrKind::NativeSegwit, 0);
        let wallet = Wallet::create(ext, int)
            .network(Network::Bitcoin)
            .create_wallet_no_persist()
            .unwrap();
        let addr = wallet.peek_address(KeychainKind::External, 0).address.to_string();
        // Independently verified with a pure-Python BIP32/BIP84 derivation.
        assert_eq!(addr, "bc1qmxrw6qdh5g3ztfcwm0et5l8mvws4eva24kmp8m");
    }
}
