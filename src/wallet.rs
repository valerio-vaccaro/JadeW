//! BDK wallet: watch-only wallet built from the Jade account xpub, with an
//! optional timelock on every coin.
//! Sync and broadcast go through an Electrum or Esplora server.

use anyhow::{anyhow, bail, Context, Result};
use bdk_esplora::{esplora_client, EsploraExt};
use bdk_file_store::Store;
use bdk_wallet::bitcoin::bip32::Xpub;
use bdk_wallet::bitcoin::hashes::{sha256, Hash};
use bdk_wallet::bitcoin::{Address, Amount, BlockHash, FeeRate, Network, NetworkKind, OutPoint, Psbt, Transaction, Txid};
use bdk_wallet::chain::spk_client::SyncRequestBuilder;
use bdk_wallet::chain::{BlockId, ChainPosition};
use bdk_wallet::descriptor::calc_checksum;
use bdk_wallet::{KeychainKind, PersistedWallet, SignOptions, Update, Wallet};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::str::FromStr;

use crate::server::{connect_electrum, electrum_broadcast, electrum_median_time, electrum_start_mtp, electrum_tip_height, Backend, ElectrumClient};
use crate::timelock::{ChainTip, CoinStatus, Confirmation, Need, Timelock};
pub use crate::timelock::format_unix_time;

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
    /// is enforced on our side by BDK chain params and the server.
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

    /// Public Electrum servers with a certificate from a public authority.
    /// Blockstream runs none for testnet v4 and signet.
    pub fn default_electrum(&self) -> &'static str {
        match self {
            Net::Mainnet => "ssl://electrum.blockstream.info:50002",
            Net::Testnet3 => "ssl://electrum.blockstream.info:60002",
            Net::Testnet4 => "ssl://blackie.c3-soft.com:57010",
            Net::Signet => "ssl://mempool.space:60602",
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

    /// Inverse of [`Net::label`].
    pub fn from_label(label: &str) -> Option<Net> {
        Net::ALL.into_iter().find(|n| n.label() == label)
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

/// Everything that defines a wallet. The descriptor carries all of it except
/// the exact test network, so backups store the descriptor and the network.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct WalletSpec {
    pub net: Net,
    pub fingerprint: String,
    pub xpub: String,
    /// Always [`AddrKind::NativeSegwit`] when there is a timelock.
    pub kind: AddrKind,
    pub account: u32,
    /// With a timelock the wallet is `wsh(and_v(v:pk(key),lock))`.
    pub timelock: Option<Timelock>,
}

/// A descriptor as the Jade `register_descriptor` call takes it.
pub struct JadeRegistration {
    pub name: String,
    pub template: String,
    pub key: String,
}

/// Account path of a wallet. Timelocked wallets use the BIP48 P2WSH path,
/// so they never share keys with a BIP84 wallet of the same seed.
pub fn wallet_path(net: Net, kind: AddrKind, account: u32, timelock: Option<Timelock>) -> Vec<u32> {
    match timelock {
        None => account_path(net, kind, account),
        Some(_) => [48, net.coin_type(), account, 2].map(|n| n + HARDENED).to_vec(),
    }
}

/// The same path for display and descriptors, without the leading `m/`.
fn wallet_path_body(net: Net, kind: AddrKind, account: u32, timelock: Option<Timelock>) -> String {
    wallet_path(net, kind, account, timelock)
        .iter()
        .map(|n| format!("{}'", n - HARDENED))
        .collect::<Vec<_>>()
        .join("/")
}

pub fn wallet_path_string(net: Net, kind: AddrKind, account: u32, timelock: Option<Timelock>) -> String {
    format!("m/{}", wallet_path_body(net, kind, account, timelock))
}

impl WalletSpec {
    pub fn path(&self) -> Vec<u32> {
        wallet_path(self.net, self.kind, self.account, self.timelock)
    }

    pub fn path_string(&self) -> String {
        wallet_path_string(self.net, self.kind, self.account, self.timelock)
    }

    pub fn type_label(&self) -> &'static str {
        match self.timelock {
            Some(_) => "Timelocked SegWit (P2WSH)",
            None => self.kind.display(),
        }
    }

    /// Script part of the wallet file name and of the default wallet name.
    pub fn script_slug(&self) -> String {
        match self.timelock {
            Some(lock) => format!("wsh-{}", lock.slug()),
            None => self.kind.short_label().to_string(),
        }
    }

    pub fn default_name(&self) -> String {
        format!("{}-{}-a{}-{}", self.net.label(), self.script_slug(), self.account, self.fingerprint)
    }

    /// Key with its origin: `[fingerprint/path]xpub`.
    fn key(&self) -> String {
        let path = wallet_path_body(self.net, self.kind, self.account, self.timelock);
        format!("[{}/{path}]{}", self.fingerprint, self.xpub)
    }

    fn script(&self, key: &str) -> String {
        match (self.timelock, self.kind) {
            (Some(lock), _) => format!("wsh(and_v(v:pk({key}),{}))", lock.fragment()),
            (None, AddrKind::Legacy) => format!("pkh({key})"),
            (None, AddrKind::NestedSegwit) => format!("sh(wpkh({key}))"),
            (None, AddrKind::NativeSegwit) => format!("wpkh({key})"),
            (None, AddrKind::Taproot) => format!("tr({key})"),
        }
    }

    /// Receive and change descriptors, without checksums.
    pub fn descriptors(&self) -> (String, String) {
        let key = self.key();
        (self.script(&format!("{key}/0/*")), self.script(&format!("{key}/1/*")))
    }

    /// Both branches in one descriptor (BIP389 `<0;1>`), with a checksum.
    /// This is the text to back up.
    pub fn descriptor(&self) -> String {
        with_checksum(&self.script(&format!("{}/<0;1>/*", self.key())))
    }

    /// Rebuild a wallet from [`WalletSpec::descriptor`]. Only the script
    /// types of this app are accepted, on their standard paths.
    pub fn from_descriptor(text: &str, net: Net) -> Result<Self> {
        let text = text.trim();
        let body = match text.split_once('#') {
            Some((body, checksum)) => {
                let expected = calc_checksum(body).map_err(|e| anyhow!("invalid descriptor: {e}"))?;
                if checksum != expected {
                    bail!("the descriptor checksum does not match: the text is damaged or was edited");
                }
                body
            }
            None => text,
        };
        let unsupported = || {
            anyhow!("unsupported descriptor: only single-key wallets made by this app can be restored")
        };
        // The key expression sits between the innermost bracket and "/<0;1>/*".
        let start = body.find('[').ok_or_else(unsupported)?;
        let end = body.find("/<0;1>/*").ok_or_else(unsupported)?;
        let key = body.get(start..end).ok_or_else(unsupported)?;
        let (origin, xpub) = key[1..].split_once(']').ok_or_else(unsupported)?;
        let mut origin = origin.split('/');
        let fingerprint = origin.next().unwrap_or_default().to_ascii_lowercase();
        if fingerprint.len() != 8 || !fingerprint.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(unsupported());
        }
        let path: Vec<u32> = origin
            .map(|p| p.strip_suffix(['\'', 'h', 'H'])?.parse().ok().filter(|n| *n < HARDENED))
            .collect::<Option<_>>()
            .ok_or_else(unsupported)?;
        let account = *path.get(2).ok_or_else(unsupported)?;
        let parsed = Xpub::from_str(xpub).context("invalid xpub in the descriptor")?;
        if (parsed.network == NetworkKind::Main) != net.is_mainnet() {
            bail!("the descriptor has {} keys, but the network is {}",
                if parsed.network == NetworkKind::Main { "mainnet" } else { "testnet" }, net.display());
        }
        let (kind, timelock) = match (&body[..start], &body[end + "/<0;1>/*".len()..]) {
            ("pkh(", ")") => (AddrKind::Legacy, None),
            ("sh(wpkh(", "))") => (AddrKind::NestedSegwit, None),
            ("wpkh(", ")") => (AddrKind::NativeSegwit, None),
            ("tr(", ")") => (AddrKind::Taproot, None),
            ("wsh(and_v(v:pk(", tail) => {
                let lock = tail
                    .strip_prefix("),")
                    .and_then(|t| t.strip_suffix("))"))
                    .ok_or_else(unsupported)?;
                (AddrKind::NativeSegwit, Some(Timelock::parse_fragment(lock)?))
            }
            _ => return Err(unsupported()),
        };
        let spec = Self { net, fingerprint, xpub: xpub.to_string(), kind, account, timelock };
        let expected: Vec<u32> = spec.path().iter().map(|n| n - HARDENED).collect();
        if path != expected {
            bail!("unsupported key path in the descriptor: expected {}", spec.path_string());
        }
        Ok(spec)
    }

    /// Timelocked wallets must be registered on the Jade. The name comes from
    /// the descriptor, so registering again changes nothing.
    pub fn jade_registration(&self) -> Option<JadeRegistration> {
        self.timelock?;
        let digest = sha256::Hash::hash(self.descriptor().as_bytes()).to_string();
        Some(JadeRegistration {
            name: format!("jw-{}", &digest[..10]),
            template: self.script("@0/<0;1>/*"),
            key: self.key(),
        })
    }

    /// First receive address, to check a restored backup.
    pub fn first_address(&self) -> Result<String> {
        let (external, internal) = self.descriptors();
        let wallet = Wallet::create(external, internal)
            .network(self.net.bdk_network())
            .create_wallet_no_persist()
            .context("the descriptor does not make a valid wallet")?;
        Ok(wallet.peek_address(KeychainKind::External, 0).address.to_string())
    }
}

pub fn with_checksum(descriptor: &str) -> String {
    let checksum = calc_checksum(descriptor).expect("descriptor characters are valid");
    format!("{descriptor}#{checksum}")
}

/// One unspent output, with its lock state at the last known chain tip.
#[derive(Clone, Debug)]
pub struct Coin {
    pub outpoint: OutPoint,
    pub address: String,
    pub sat: u64,
    pub height: Option<u32>,
    pub confirmations: u32,
    pub status: CoinStatus,
}

/// Which coins a payment may spend.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct CoinChoice {
    /// Spend exactly these coins. `None` picks coins automatically.
    pub coins: Option<Vec<OutPoint>>,
    /// Also allow coins that are still locked. The transaction can be signed
    /// now, but the network accepts it only after the locks have passed.
    pub include_locked: bool,
}

pub type WalletStore = Store<bdk_wallet::ChangeSet>;

pub struct AppWallet {
    pub wallet: PersistedWallet<WalletStore>,
    pub persister: WalletStore,
    pub spec: WalletSpec,
    /// Electrum or Esplora, see [`Backend::of`].
    pub server_url: String,
    /// Chain tip with its median time, read at the last sync.
    tip: Option<ChainTip>,
    /// Block hash of a coin to the MTP of the block before it, where its
    /// relative time lock starts.
    start_mtps: HashMap<BlockHash, u64>,
}

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Unused addresses to check after the last used one. BDK recognises up to 25
/// addresses that are not revealed yet, so do not go above that.
const STOP_GAP: usize = 20;

/// Addresses in one Electrum batch request.
const ELECTRUM_BATCH: usize = 20;

/// Parallel requests in each attempt to sync with Esplora.
const SYNC_PARALLEL: [usize; 3] = [20, 5, 2];

/// Run `fetch` with the number of parallel requests to use. The Esplora
/// client never retries a timeout, so one stalled request ends the whole
/// sync. Public servers stall requests that come too fast: try again with
/// fewer at a time. Other errors, such as an HTTP status, are final.
fn fetch_with_retry<T>(
    cancelled: &std::sync::atomic::AtomicBool,
    progress: &mut dyn FnMut(String),
    mut fetch: impl FnMut(usize) -> std::result::Result<T, Box<esplora_client::Error>>,
) -> Result<T> {
    let mut next = SYNC_PARALLEL.iter().skip(1);
    let mut parallel = SYNC_PARALLEL[0];
    loop {
        let error = match fetch(parallel) {
            Ok(update) => return Ok(update),
            Err(e) => e,
        };
        if cancelled.load(std::sync::atomic::Ordering::SeqCst) {
            bail!("sync cancelled");
        }
        if !matches!(*error, esplora_client::Error::Minreq(_)) {
            return Err(error.into());
        }
        let Some(&fewer) = next.next() else {
            return Err(anyhow::Error::from(error).context(format!(
                "no reply after {} attempts, try again later or use another server",
                SYNC_PARALLEL.len()
            )));
        };
        parallel = fewer;
        progress(format!("Connection problem ({error}). Trying again with {parallel} parallel requests…"));
    }
}

/// The parts of an Esplora `/block/:hash` reply that timelocks need.
#[derive(serde::Deserialize)]
struct BlockInfo {
    height: u32,
    mediantime: u64,
    previousblockhash: Option<String>,
}

fn esplora_get(base: &str, path: &str) -> Result<String> {
    validate_esplora_url(base)?;
    ureq::get(&format!("{}/{path}", base.trim().trim_end_matches('/')))
        .timeout(std::time::Duration::from_secs(15))
        .call()
        .map_err(|e| anyhow!("Esplora request {path} failed: {e}"))?
        .into_string()
        .with_context(|| format!("reading Esplora reply to {path}"))
}

fn esplora_block(base: &str, hash: &str) -> Result<BlockInfo> {
    let text = esplora_get(base, &format!("block/{hash}"))?;
    serde_json::from_str(&text).context("Esplora returned an unexpected block")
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

/// The user's home folder. Windows sets `USERPROFILE` instead of `HOME`.
pub fn home_dir() -> Option<PathBuf> {
    ["HOME", "USERPROFILE"]
        .into_iter()
        .filter_map(std::env::var_os)
        .find(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// `~/.jade-wallet`, created if missing and readable only by its owner.
pub fn data_dir() -> Result<PathBuf> {
    let dir = home_dir()
        .ok_or_else(|| anyhow!("no home folder: HOME or USERPROFILE is not set"))?
        .join(".jade-wallet");
    std::fs::create_dir_all(&dir)?;
    // The store holds xpubs: anyone with them can watch every address.
    // Keep the wallet directory owner-only.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
    }
    Ok(dir)
}

impl AppWallet {
    pub fn load_or_create(spec: WalletSpec, server_url: &str) -> Result<Self> {
        let (external, internal) = spec.descriptors();
        let net = spec.net;
        let file = data_dir()?.join(format!("wallet-{}.db", spec.default_name()));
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
            spec,
            server_url: server_url.to_string(),
            tip: None,
            start_mtps: HashMap::new(),
        })
    }

    fn esplora_client(&self) -> Result<esplora_client::BlockingClient> {
        validate_esplora_url(&self.server_url)?;
        // Bound each request: sync batches wait for every request in
        // the batch, so one hung connection would otherwise stall
        // the whole sync indefinitely (the default is no timeout).
        let client = esplora_client::Builder::new(&self.server_url)
            .timeout(30)
            .build_blocking();
        Ok(client)
    }

    /// Sync with the wallet's server.
    ///
    /// `progress` receives stage lines for the log (tip height, scan start,
    /// applied, elapsed). `cancelled` is checked before the scan and again
    /// before the result is applied: the library call itself is one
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
        let backend = Backend::of(&self.server_url)?;
        let name = backend.display();
        let electrum = match backend {
            Backend::Electrum => {
                let client = connect_electrum(&self.server_url, self.spec.net)?;
                // Transactions never change: do not download them again.
                client.populate_tx_cache(self.wallet.tx_graph().full_txs().map(|tx| tx.tx));
                Some(client)
            }
            Backend::Esplora => None,
        };
        let tip = match &electrum {
            Some(client) => electrum_tip_height(client),
            None => esplora_tip_height(&self.server_url),
        };
        match tip {
            Ok(tip) => progress(format!(
                "{name} server {} reachable, tip height {tip} ({}s)",
                self.server_url,
                elapsed(started)
            )),
            Err(e) => progress(format!(
                "Warning: tip-height check failed ({e:#}); continuing with sync anyway"
            )),
        }

        // Esplora scripts are fetched in batches of this many concurrent
        // requests (one thread each in the blocking client), and a
        // batch takes as long as its slowest request. 20 keeps the
        // number of sequential batches low (a first sync checks about
        // 40 scripts per branch: 2 batches instead of 8 at 5) without
        // changing the total number of requests to the server. Retries
        // after a connection problem use fewer, see `fetch_with_retry`.
        const PARALLEL: usize = SYNC_PARALLEL[0];
        let requests = match backend {
            Backend::Electrum => format!("{ELECTRUM_BATCH} addresses per request"),
            Backend::Esplora => format!("{PARALLEL} parallel requests"),
        };
        let ext_before = self.revealed_count(KeychainKind::External);
        let int_before = self.revealed_count(KeychainKind::Internal);
        // First sync (no checkpoint yet) does a full scan, later ones a cheap sync.
        let full_scan = self.wallet.latest_checkpoint().height() == 0;
        if full_scan {
            progress(format!(
                "Full scan: checking external addresses 0..{} and change addresses 0..{} (stop gap {STOP_GAP} unused per branch, {requests})…",
                ext_before + STOP_GAP as u32,
                int_before + STOP_GAP as u32
            ));
            let update: Result<Update> = match &electrum {
                Some(client) => client
                    .full_scan(self.wallet.start_full_scan(), STOP_GAP, ELECTRUM_BATCH, false)
                    .map_err(Into::into)
                    .and_then(|response| self.with_spent_outputs(client, response.into())),
                None => {
                    let client = self.esplora_client()?;
                    fetch_with_retry(cancelled, progress, |parallel| {
                        client.full_scan(self.wallet.start_full_scan().build(), STOP_GAP, parallel)
                    })
                    .map(Into::into)
                }
            };
            let update = update.with_context(|| format!("{name} full scan failed"))?;
            if cancelled.load(Ordering::SeqCst) {
                bail!("sync cancelled");
            }
            progress(format!("Scan fetched ({}s), applying…", elapsed(started)));
            self.wallet
                .apply_update(update)
                .context("applying scan update")?;
        } else {
            progress(format!(
                "Syncing used and next addresses: external 0..{}, change 0..{} ({requests})…",
                ext_before + STOP_GAP as u32,
                int_before + STOP_GAP as u32
            ));
            let update: Result<Update> = match &electrum {
                Some(client) => client
                    .sync(self.sync_request(), ELECTRUM_BATCH, false)
                    .map_err(Into::into)
                    .and_then(|response| self.with_spent_outputs(client, response.into())),
                None => {
                    let client = self.esplora_client()?;
                    fetch_with_retry(cancelled, progress, |parallel| {
                        client.sync(self.sync_request().build(), parallel)
                    })
                    .map(Into::into)
                }
            };
            let update = update.with_context(|| format!("{name} sync failed"))?;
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
            (ext_before + STOP_GAP as u32, int_before + STOP_GAP as u32)
        };
        progress(format!(
            "Checked addresses: external 0..{ext_end} ({ext_after} revealed), change 0..{int_end} ({int_after} revealed)"
        ));
        if let Err(e) = self.refresh_chain_times(electrum.as_ref()) {
            progress(format!("Warning: could not read block times ({e:#}); time-locked coins stay locked and estimates are rough"));
        }
        progress(format!("Sync applied and saved ({}s total)", elapsed(started)));
        Ok(())
    }

    /// Everything to check in a normal sync: the revealed addresses, and the
    /// next ones too, because the Receive tab shows addresses before they are
    /// revealed. A payment to them would otherwise stay invisible.
    fn sync_request(&self) -> SyncRequestBuilder<(KeychainKind, u32)> {
        let next = [KeychainKind::External, KeychainKind::Internal].into_iter().flat_map(|keychain| {
            let start = self.revealed_count(keychain);
            (start..start + STOP_GAP as u32)
                .map(move |i| ((keychain, i), self.wallet.peek_address(keychain, i).script_pubkey()))
        });
        self.wallet.start_sync_with_revealed_spks().spks_with_indexes(next)
    }

    /// Add the outputs that new transactions spend, which are needed to show
    /// fees. BDK can do this too, but downloads all of them at every sync.
    fn with_spent_outputs(&self, client: &ElectrumClient, mut update: Update) -> Result<Update> {
        for tx in update.tx_update.txs.iter().filter(|tx| !tx.is_coinbase()) {
            for spent in tx.input.iter().map(|input| input.previous_output) {
                if self.wallet.tx_graph().get_txout(spent).is_some() {
                    continue;
                }
                let parent = client.fetch_tx(spent.txid)?;
                let output = parent
                    .output
                    .get(spent.vout as usize)
                    .ok_or_else(|| anyhow!("server sent a wrong transaction for {}", spent.txid))?;
                update.tx_update.txouts.insert(spent, output.clone());
            }
        }
        Ok(update)
    }

    /// Read the tip's median time, and where the relative time lock of each
    /// coin starts. Other wallets skip the network requests.
    fn refresh_chain_times(&mut self, electrum: Option<&ElectrumClient>) -> Result<()> {
        self.tip = None;
        let height = self.wallet.latest_checkpoint().height();
        let time_based = matches!(
            self.spec.timelock,
            Some(Timelock::AbsoluteTime(_) | Timelock::RelativeTime(_))
        );
        if !time_based {
            self.tip = Some(ChainTip { height, mtp: None, seen_at: unix_now() });
            return Ok(());
        }
        let (height, mtp) = match electrum {
            Some(client) => (height, electrum_median_time(client, height)?),
            None => {
                let hash = esplora_get(&self.server_url, "blocks/tip/hash")?;
                let tip = esplora_block(&self.server_url, hash.trim())?;
                (tip.height, tip.mediantime)
            }
        };
        self.tip = Some(ChainTip { height, mtp: Some(mtp), seen_at: unix_now() });
        if !matches!(self.spec.timelock, Some(Timelock::RelativeTime(_))) {
            return Ok(());
        }
        // Coins that count as spendable with the later block time do not need
        // the exact start.
        let blocks: HashSet<BlockId> = self
            .wallet
            .list_unspent()
            .zip(self.coins())
            .filter(|(_, coin)| !coin.status.is_spendable())
            .filter_map(|(utxo, _)| match utxo.chain_position {
                ChainPosition::Confirmed { anchor, .. } => Some(anchor.block_id),
                _ => None,
            })
            .filter(|block| !self.start_mtps.contains_key(&block.hash))
            .collect();
        for BlockId { height, hash } in blocks {
            if let Some(client) = electrum {
                if let Some(start) = electrum_start_mtp(client, height, hash)? {
                    self.start_mtps.insert(hash, start);
                }
                continue;
            }
            let block = esplora_block(&self.server_url, &hash.to_string())?;
            if let Some(previous) = block.previousblockhash {
                let start = esplora_block(&self.server_url, &previous)?.mediantime;
                self.start_mtps.insert(hash, start);
            }
        }
        Ok(())
    }

    /// Every unspent output, in the order of BDK's `list_unspent`.
    pub fn coins(&self) -> Vec<Coin> {
        let tip = self.tip.unwrap_or_else(|| ChainTip {
            height: self.wallet.latest_checkpoint().height(),
            mtp: None,
            seen_at: unix_now(),
        });
        let coinbase: HashSet<Txid> = self
            .wallet
            .transactions()
            .filter(|tx| tx.tx_node.tx.is_coinbase())
            .map(|tx| tx.tx_node.txid)
            .collect();
        self.wallet
            .list_unspent()
            .map(|utxo| {
                let confirmed = match utxo.chain_position {
                    ChainPosition::Confirmed { anchor, .. } => Some(Confirmation {
                        height: anchor.block_id.height,
                        start_mtp: self
                            .start_mtps
                            .get(&anchor.block_id.hash)
                            .copied()
                            .unwrap_or(anchor.confirmation_time),
                    }),
                    ChainPosition::Unconfirmed { .. } => None,
                };
                let lock = match &self.spec.timelock {
                    Some(lock) => lock.need(confirmed),
                    None => Some(Need::default()),
                };
                let status = match lock {
                    Some(mut need) => {
                        // Mined coins also need 100 confirmations.
                        if let (true, Some(c)) = (coinbase.contains(&utxo.outpoint.txid), confirmed) {
                            need.height = need.height.max(c.height + 99);
                        }
                        need.status(&tip)
                    }
                    None => CoinStatus::AwaitingConfirmation,
                };
                Coin {
                    outpoint: utxo.outpoint,
                    address: Address::from_script(&utxo.txout.script_pubkey, self.spec.net.bdk_network())
                        .map(|a| a.to_string())
                        .unwrap_or_default(),
                    sat: utxo.txout.value.to_sat(),
                    height: confirmed.map(|c| c.height),
                    confirmations: confirmed.map_or(0, |c| (tip.height + 1).saturating_sub(c.height)),
                    status,
                }
            })
            .collect()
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
    /// Newest first, starting with those that wait in the mempool.
    pub fn transactions(&self) -> Vec<(String, i64, Option<u64>, Option<u64>, Option<u64>)> {
        let mut txs: Vec<_> = self
            .wallet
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
            .collect();
        txs.sort_by_key(|(_, _, height, _, time)| std::cmp::Reverse((height.unwrap_or(u64::MAX), *time)));
        txs
    }

    /// Build an unsigned PSBT for the Jade to sign, with one output
    /// per `(address, amount_sat)` recipient. `fee_sat_vb` may be
    /// fractional (for example 0.1 sat/vB); it is converted to
    /// sat/kwu, rounded to the nearest integer. Automatic coin choice takes
    /// locked coins only if they are allowed and the others are not enough.
    pub fn build_psbt(
        &mut self,
        recipients: &[(String, u64)],
        fee_sat_vb: f32,
        choice: &CoinChoice,
    ) -> Result<Psbt> {
        if recipients.is_empty() {
            bail!("no recipients");
        }
        let sat_per_kwu = (fee_sat_vb * 250.0).round() as u64;
        if sat_per_kwu == 0 {
            bail!("invalid fee rate");
        }
        let fee_rate = FeeRate::from_sat_per_kwu(sat_per_kwu);
        let (locked, open): (Vec<Coin>, Vec<Coin>) =
            self.coins().into_iter().partition(|c| !c.status.is_spendable());
        let open_and_locked: Vec<(OutPoint, u64)> =
            open.iter().chain(&locked).map(|c| (c.outpoint, c.sat)).collect();
        let total = |coins: &[Coin]| coins.iter().map(|c| c.sat).sum::<u64>();
        let funds = format!(
            "building transaction ({} sat spendable, {} sat locked)",
            total(&open),
            total(&locked)
        );
        let mut outputs = Vec::new();
        for (to_address, amount_sat) in recipients {
            let address = Address::from_str(to_address)
                .with_context(|| format!("invalid destination address: {to_address}"))?
                .require_network(self.spec.net.bdk_network())
                .context("destination address is for the wrong network")?;
            outputs.push((address.script_pubkey(), Amount::from_sat(*amount_sat)));
        }
        // BDK does not know which coins are still timelocked.
        let locked: Vec<OutPoint> = locked.iter().map(|c| c.outpoint).collect();
        if let Some(coins) = &choice.coins {
            if coins.is_empty() {
                bail!("no coins selected");
            }
            if !choice.include_locked && coins.iter().any(|c| locked.contains(c)) {
                bail!("a selected coin is still locked");
            }
            let mut builder = self.wallet.build_tx();
            builder.add_utxos(coins).context("a selected coin is not in the wallet anymore")?;
            builder.manually_selected_only().set_recipients(outputs).fee_rate(fee_rate);
            let sat: u64 = open_and_locked.iter().filter(|(c, _)| coins.contains(c)).map(|(_, sat)| sat).sum();
            return builder.finish().with_context(|| format!("building transaction ({sat} sat in the selected coins)"));
        }
        let mut builder = self.wallet.build_tx();
        builder.unspendable(locked.clone()).set_recipients(outputs.clone()).fee_rate(fee_rate);
        let result = builder.finish();
        if result.is_ok() || !choice.include_locked || locked.is_empty() {
            return result.context(funds);
        }
        let mut builder = self.wallet.build_tx();
        builder.set_recipients(outputs).fee_rate(fee_rate);
        builder.finish().context(funds)
    }

    /// The coins spent by `tx` that are still locked.
    pub fn locked_inputs(&self, tx: &Transaction) -> Vec<Coin> {
        let spent: HashSet<OutPoint> = tx.input.iter().map(|i| i.previous_output).collect();
        self.coins()
            .into_iter()
            .filter(|c| spent.contains(&c.outpoint) && !c.status.is_spendable())
            .collect()
    }

    /// Finalize a Jade-signed PSBT and extract the final transaction.
    pub fn finalize(&self, mut signed_psbt: Psbt) -> Result<Transaction> {
        // BDK compares every lock with a block height, which is wrong for time
        // locks. `build_psbt` uses locked coins only on request and the network
        // checks every lock, so let BDK assume that locks have passed.
        let options = SignOptions { assume_height: Some(u32::MAX), ..Default::default() };
        let complete = self
            .wallet
            .finalize_psbt(&mut signed_psbt, options)
            .context("finalizing PSBT")?;
        if !complete {
            bail!("the signed transaction is incomplete (did the Jade sign all inputs?)");
        }
        signed_psbt
            .extract_tx()
            .context("extracting final transaction")
    }

    /// The transaction is already out, so a failure to save it is not an
    /// error: the next sync finds it again.
    fn record_broadcast(&mut self, tx: &Transaction) {
        self.wallet.apply_unconfirmed_txs([(tx.clone(), unix_now())]);
        let _ = self.wallet.persist(&mut self.persister);
    }

    /// Broadcast, and show the transaction at once instead of after a sync.
    pub fn broadcast(&mut self, tx: &Transaction) -> Result<String> {
        match Backend::of(&self.server_url)? {
            Backend::Electrum => {
                let client = connect_electrum(&self.server_url, self.spec.net)?;
                electrum_broadcast(&client, tx).context("broadcast failed")?;
            }
            Backend::Esplora => self.esplora_client()?.broadcast(tx).context("broadcast failed")?,
        }
        self.record_broadcast(tx);
        Ok(tx.compute_txid().to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // BIP84 test vector (mnemonic "abandon" x11 + "about"), account m/84'/0'/0'.
    const ACCOUNT_XPUB: &str = "xpub6BosfCnifzxcFwrSzQiqu2DBVTshkCXacvNsWGYJVVhhawA7d4R5WSWGFNbi8Aw6ZRc1brxMyWMzG3DSSSSoekkudhUd9yLb6qx39T9nMdj";
    const MASTER_XPUB: &str = "xpub661MyMwAqRbcFtXgS5sYJABqqG9YLmC4Q1Rdap9gSE8NqtwybGhePY2gZ29ESFjqJoCu1Rupje8YtGqsefD265TMg7usUDFdp6W1EGMcet8";

    const TPUB: &str = "tpubDCBWBScQPGv4Xk3JSbhw6wYYpayMjb2eAYyArpbSqQTbLDpphHGAetB6VQgVeftLML8vDSUEWcC2xDi3qJJ3YCDChJDvqVzpgoYSuT52MhJ";

    fn signet_spec(timelock: Option<Timelock>) -> WalletSpec {
        WalletSpec {
            net: Net::Signet,
            fingerprint: "73c5da0a".into(),
            xpub: TPUB.into(),
            kind: AddrKind::NativeSegwit,
            account: 0,
            timelock,
        }
    }

    const LOCKS: [Timelock; 4] = [
        Timelock::AbsoluteHeight(150),
        Timelock::AbsoluteTime(1_800_000_000),
        Timelock::RelativeBlocks(10),
        Timelock::RelativeTime(169),
    ];

    #[test]
    fn descriptors_round_trip() {
        for kind in AddrKind::ALL {
            let spec = WalletSpec { kind, account: 3, ..signet_spec(None) };
            assert_eq!(WalletSpec::from_descriptor(&spec.descriptor(), Net::Signet).unwrap(), spec);
            // Same output as the plain function, so existing wallet files load.
            assert_eq!(spec.descriptors(), descriptors(Net::Signet, "73c5da0a", TPUB, kind, 3));
        }
        for lock in LOCKS {
            let spec = signet_spec(Some(lock));
            let text = spec.descriptor();
            assert!(text.contains(&format!("),{}))#", lock.fragment())), "{text}");
            assert_eq!(WalletSpec::from_descriptor(&text, Net::Signet).unwrap(), spec);
            assert!(spec.first_address().unwrap().starts_with("tb1q"));
            assert!(spec.jade_registration().unwrap().name.len() < 16);
        }
        assert!(signet_spec(None).jade_registration().is_none());
    }

    #[test]
    fn bad_descriptors_are_rejected() {
        let good = signet_spec(Some(Timelock::RelativeBlocks(144))).descriptor();
        let body = good.split('#').next().unwrap();
        let reject = |text: &str, net| assert!(WalletSpec::from_descriptor(text, net).is_err(), "{text}");
        reject(&good.replace("older(144)", "older(145)"), Net::Signet); // checksum
        reject(&good, Net::Mainnet);
        reject(&body.replace("48'", "49'"), Net::Signet);
        reject(&body.replace("older(144)", "sha256(00)"), Net::Signet);
        reject(&body.replace("<0;1>", "<2;3>"), Net::Signet);
        reject("", Net::Signet);
        reject("/<0;1>/*[", Net::Signet);
        reject("wpkh([é/<0;1>/*)", Net::Signet);
        // Without a checksum, and with h for hardened steps, it still loads.
        assert!(WalletSpec::from_descriptor(&body.replace('\'', "h"), Net::Signet).is_ok());
    }

    /// Wallet with two coins confirmed at heights 100 and 105, tip at 111.
    fn funded(lock: Option<Timelock>, tip_mtp: Option<u64>) -> AppWallet {
        use bdk_wallet::bitcoin::{absolute, transaction, TxOut};
        use bdk_wallet::chain::{BlockId, ConfirmationBlockTime, TxUpdate};
        let file = std::env::temp_dir().join(format!(
            "jadew-funded-{}-{:?}.db", std::process::id(), std::thread::current().id()));
        let _ = std::fs::remove_file(&file);
        let spec = signet_spec(lock);
        let (external, internal) = spec.descriptors();
        let mut persister = Store::open_or_create_new(b"JADEWALLET", &file).unwrap();
        let mut wallet = Wallet::create(external, internal)
            .network(Network::Signet)
            .create_wallet(&mut persister)
            .unwrap();
        let _ = std::fs::remove_file(&file);
        let mut chain = wallet.latest_checkpoint();
        let mut update = TxUpdate::default();
        for (height, sat) in [(100u32, 50_000u64), (105, 70_000), (111, 0)] {
            let block = BlockId { height, hash: BlockHash::from_byte_array([height as u8; 32]) };
            chain = chain.push(block).unwrap();
            if sat == 0 {
                continue;
            }
            let address = wallet.reveal_next_address(KeychainKind::External).address;
            let tx = Transaction {
                version: transaction::Version::TWO,
                lock_time: absolute::LockTime::ZERO,
                input: vec![bdk_wallet::bitcoin::TxIn {
                    previous_output: OutPoint::new(Txid::from_byte_array([height as u8; 32]), 0),
                    ..Default::default()
                }],
                output: vec![TxOut { value: Amount::from_sat(sat), script_pubkey: address.script_pubkey() }],
            };
            let anchor = ConfirmationBlockTime { block_id: block, confirmation_time: height as u64 * 600 };
            update.anchors.insert((anchor, tx.compute_txid()));
            update.txs.push(tx.into());
        }
        wallet
            .apply_update(bdk_wallet::Update { chain: Some(chain), tx_update: update, ..Default::default() })
            .unwrap();
        AppWallet {
            wallet,
            persister,
            spec,
            server_url: String::new(),
            tip: Some(ChainTip { height: 111, mtp: tip_mtp, seen_at: 1_000_000 }),
            start_mtps: HashMap::new(),
        }
    }

    fn open_coins(w: &AppWallet) -> Vec<u64> {
        let mut sats: Vec<u64> =
            w.coins().iter().filter(|c| c.status.is_spendable()).map(|c| c.sat).collect();
        sats.sort();
        sats
    }

    #[test]
    fn coins_unlock_per_wallet_lock() {
        assert_eq!(open_coins(&funded(None, None)), [50_000, 70_000]);
        assert_eq!(open_coins(&funded(Some(Timelock::AbsoluteHeight(111)), None)), [50_000, 70_000]);
        assert!(open_coins(&funded(Some(Timelock::AbsoluteHeight(112)), None)).is_empty());
        // Only the older coin is 10 blocks deep.
        assert_eq!(open_coins(&funded(Some(Timelock::RelativeBlocks(10)), None)), [50_000]);
        // One unit after 100 * 600 seconds, but not after 105 * 600.
        let relative = Some(Timelock::RelativeTime(1));
        assert_eq!(open_coins(&funded(relative, Some(60_512))), [50_000]);
        assert!(open_coins(&funded(relative, None)).is_empty());
        let absolute = Some(Timelock::AbsoluteTime(1_800_000_000));
        assert!(open_coins(&funded(absolute, Some(1_800_000_000))).is_empty());
        assert_eq!(open_coins(&funded(absolute, Some(1_800_000_001))).len(), 2);
    }

    #[test]
    fn mempool_transactions_are_found_and_listed_first() {
        let mut w = funded(None, None);
        // The Receive tab shows this address, but it is not revealed.
        let index = w.next_unused_index();
        assert!(!w.is_revealed(index));
        let script = w.wallet.peek_address(KeychainKind::External, index).script_pubkey();
        let mut request = w.sync_request().build();
        assert!(request.iter_spks().any(|spk| spk == script));

        let mut tx = Transaction::clone(&w.wallet.transactions().next().unwrap().tx_node.tx);
        tx.input[0].previous_output = OutPoint::new(Txid::from_byte_array([9; 32]), 0);
        tx.output[0].value = Amount::from_sat(1_234);
        tx.output[0].script_pubkey = script;
        w.record_broadcast(&tx);
        assert!(w.is_revealed(index), "a used address must not be offered again");
        let txs = w.transactions();
        assert_eq!(txs.iter().map(|t| t.2).collect::<Vec<_>>(), [None, Some(105), Some(100)]);
        assert_eq!((txs[0].0.as_str(), txs[0].1), (tx.compute_txid().to_string().as_str(), 1_234));
        assert_eq!(w.balance().to_sat(), 121_234);
    }

    #[test]
    fn locked_coins_are_never_selected() {
        let to = signet_spec(None).first_address().unwrap();
        let mut w = funded(Some(Timelock::RelativeBlocks(10)), None);
        let psbt = w.build_psbt(&[(to.clone(), 20_000)], 1.0, &CoinChoice::default()).unwrap();
        assert_eq!(psbt.unsigned_tx.input.len(), 1);
        assert_eq!(psbt.inputs[0].witness_utxo.as_ref().unwrap().value.to_sat(), 50_000);
        assert_eq!(psbt.unsigned_tx.input[0].sequence.to_consensus_u32(), 10);
        let err = w.build_psbt(&[(to.clone(), 60_000)], 1.0, &CoinChoice::default()).unwrap_err();
        assert!(format!("{err:#}").contains("70000 sat locked"), "{err:#}");

        let mut w = funded(Some(Timelock::AbsoluteTime(1_800_000_000)), Some(1_800_000_001));
        let psbt = w.build_psbt(&[(to.clone(), 20_000)], 1.0, &CoinChoice::default()).unwrap();
        assert_eq!(psbt.unsigned_tx.lock_time.to_consensus_u32(), 1_800_000_000);
        // An unsigned transaction must not pass as final.
        assert!(w.finalize(psbt).is_err());
    }

    #[test]
    fn locked_coins_are_spent_only_on_request() {
        let to = signet_spec(None).first_address().unwrap();
        let allow = CoinChoice { include_locked: true, ..Default::default() };
        let mut w = funded(Some(Timelock::RelativeBlocks(10)), None);
        // The open coin is enough, so the locked one stays.
        let psbt = w.build_psbt(&[(to.clone(), 20_000)], 1.0, &allow).unwrap();
        assert!(w.locked_inputs(&psbt.unsigned_tx).is_empty());
        let psbt = w.build_psbt(&[(to.clone(), 100_000)], 1.0, &allow).unwrap();
        assert_eq!(psbt.unsigned_tx.input.len(), 2);
        assert!(psbt.unsigned_tx.input.iter().all(|i| i.sequence.to_consensus_u32() == 10));
        assert_eq!(w.locked_inputs(&psbt.unsigned_tx).iter().map(|c| c.sat).collect::<Vec<_>>(), [70_000]);

        // An absolute lock ends up in the transaction itself.
        for lock in [500, 1_800_000_000] {
            let timelock = if lock == 500 { Timelock::AbsoluteHeight(500) } else { Timelock::AbsoluteTime(lock) };
            let mut w = funded(Some(timelock), None);
            assert!(w.build_psbt(&[(to.clone(), 20_000)], 1.0, &CoinChoice::default()).is_err());
            let psbt = w.build_psbt(&[(to.clone(), 20_000)], 1.0, &allow).unwrap();
            assert_eq!(psbt.unsigned_tx.lock_time.to_consensus_u32(), lock);
            assert!(psbt.unsigned_tx.input.iter().all(|i| i.sequence.enables_absolute_lock_time()));
        }
    }

    #[test]
    fn selected_coins_are_spent_exactly() {
        let to = signet_spec(None).first_address().unwrap();
        let mut w = funded(None, None);
        for coin in w.coins() {
            let choice = CoinChoice { coins: Some(vec![coin.outpoint]), include_locked: false };
            let psbt = w.build_psbt(&[(to.clone(), 20_000)], 1.0, &choice).unwrap();
            let spent: Vec<_> = psbt.unsigned_tx.input.iter().map(|i| i.previous_output).collect();
            assert_eq!(spent, [coin.outpoint]);
            // Never tops up from coins that were not selected.
            let err = w.build_psbt(&[(to.clone(), 90_000)], 1.0, &choice).unwrap_err();
            assert!(format!("{err:#}").contains(&format!("{} sat in the selected", coin.sat)), "{err:#}");
        }
        let all: Vec<_> = w.coins().iter().map(|c| c.outpoint).collect();
        let both = CoinChoice { coins: Some(all), include_locked: false };
        assert_eq!(w.build_psbt(&[(to.clone(), 1_000)], 1.0, &both).unwrap().unsigned_tx.input.len(), 2);
        let none = CoinChoice { coins: Some(vec![]), include_locked: true };
        assert!(w.build_psbt(&[(to.clone(), 1_000)], 1.0, &none).is_err());

        let mut w = funded(Some(Timelock::RelativeBlocks(10)), None);
        let locked = w.coins().into_iter().find(|c| !c.status.is_spendable()).unwrap().outpoint;
        let mut choice = CoinChoice { coins: Some(vec![locked]), include_locked: false };
        assert!(w.build_psbt(&[(to.clone(), 1_000)], 1.0, &choice).is_err());
        choice.include_locked = true;
        let psbt = w.build_psbt(&[(to, 1_000)], 1.0, &choice).unwrap();
        assert_eq!(w.locked_inputs(&psbt.unsigned_tx).len(), 1);
    }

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

    /// Both backends must agree on the balance, fees and block times.
    #[test]
    #[ignore = "needs public servers"]
    fn electrum_and_esplora_give_the_same_wallet() {
        let sync = |url: &str| {
            let mut w = funded(None, None);
            // Account 2 of the well-known test phrase "abandon … about": it has
            // some history, but not hundreds of transactions.
            w.spec.net = Net::Testnet3;
            w.spec.account = 2;
            w.spec.xpub = "tpubDC8msFGeGuwnQ8VZgpg4cMgT311TvHzKTEqpgbScZgPVW51JnTJm6dPUVU6q6KiBNoAydst8U2FLJw3QGWXvtEUBiEuzAMuthW7tFEh7EiW".into();
            let file = std::env::temp_dir().join(format!(
                "jadew-live-{}-{:?}.db", std::process::id(), std::thread::current().id()));
            let _ = std::fs::remove_file(&file);
            w.persister = Store::open_or_create_new(b"JADEWALLET", &file).unwrap();
            let _ = std::fs::remove_file(&file);
            let (external, internal) = w.spec.descriptors();
            w.wallet = Wallet::create(external, internal)
                .network(Network::Testnet)
                .create_wallet(&mut w.persister)
                .unwrap();
            w.server_url = url.into();
            let go = std::sync::atomic::AtomicBool::new(false);
            // A full scan, then a sync of the revealed addresses.
            for _ in 0..2 {
                w.sync(&go, &mut |line| {
                    println!("{line}");
                    assert!(!line.starts_with("Warning"), "{line}");
                })
                .unwrap();
            }
            w
        };
        let (electrum, esplora) = std::thread::scope(|scope| {
            let electrum = scope.spawn(|| sync(Net::Testnet3.default_electrum()));
            let esplora = scope.spawn(|| sync("https://blockstream.info/testnet/api"));
            (electrum.join().unwrap(), esplora.join().unwrap())
        });
        println!("{} sat, {} transactions", electrum.balance().to_sat(), electrum.transactions().len());
        assert_eq!(electrum.balance(), esplora.balance());
        assert_eq!(electrum.transactions(), esplora.transactions());
        // The same block must give the same median time.
        let client = connect_electrum(Net::Testnet3.default_electrum(), Net::Testnet3).unwrap();
        let base = "https://blockstream.info/testnet/api";
        let hash = esplora_get(base, "block-height/2500000").unwrap();
        let expected = esplora_block(base, hash.trim()).unwrap().mediantime;
        assert_eq!(electrum_median_time(&client, 2_500_000).unwrap(), expected);
        assert!(connect_electrum(Net::Testnet3.default_electrum(), Net::Mainnet).is_err());
    }

    #[test]
    fn cancelled_sync_stops_before_any_network_use() {
        use std::sync::atomic::{AtomicBool, Ordering};
        // Point HOME at a temp dir so the wallet store stays out of the
        // real home directory. This test only reaches the cancel check.
        let dir = std::path::PathBuf::from("/tmp/jadew-cancel-test");
        std::fs::create_dir_all(&dir).unwrap();
        std::env::set_var("HOME", &dir);
        let mut w = AppWallet::load_or_create(signet_spec(None), "https://mempool.space/signet/api")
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
    fn sync_retries_timeouts_with_fewer_requests() {
        use std::sync::atomic::{AtomicBool, Ordering};
        // A refused connection is the same kind of error as a timeout.
        let timeout = || {
            let client = esplora_client::Builder::new("http://127.0.0.1:1").timeout(5).build_blocking();
            Box::new(client.get_height().unwrap_err())
        };
        let run = |cancelled: &AtomicBool, reply: &mut dyn FnMut(usize) -> std::result::Result<u8, Box<esplora_client::Error>>| {
            let mut tried = Vec::new();
            let result = fetch_with_retry(cancelled, &mut |_| {}, |n| {
                tried.push(n);
                reply(n)
            });
            (result, tried)
        };
        let go = AtomicBool::new(false);

        let (result, tried) = run(&go, &mut |n| if n > 5 { Err(timeout()) } else { Ok(7) });
        assert_eq!((result.unwrap(), tried), (7, vec![20, 5]));

        let (result, tried) = run(&go, &mut |_| Err(timeout()));
        assert!(format!("{:#}", result.unwrap_err()).contains("after 3 attempts"));
        assert_eq!(tried, SYNC_PARALLEL);

        // Not a connection problem: no retry.
        let (result, tried) = run(&go, &mut |_| Err(Box::new(esplora_client::Error::HttpResponse { status: 400, message: String::new() })));
        assert!(result.is_err());
        assert_eq!(tried, [20]);

        // Aborted while waiting: no retry.
        let stop = AtomicBool::new(false);
        let (result, tried) = run(&stop, &mut |_| {
            stop.store(true, Ordering::SeqCst);
            Err(timeout())
        });
        assert!(result.unwrap_err().to_string().contains("cancelled"));
        assert_eq!(tried, [20]);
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
        let mut w = AppWallet::load_or_create(signet_spec(None), "https://mempool.space/signet/api")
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
