//! The server used for sync and broadcast: an Electrum server (the default)
//! or an Esplora API. The scheme of the URL says which of the two it is:
//! `ssl://` and `tcp://` for Electrum, `https://` and `http://` for Esplora.

use anyhow::{anyhow, bail, Context, Result};
use bdk_electrum::electrum_client::{self, ElectrumApi};
use bdk_electrum::BdkElectrumClient;
use bdk_wallet::bitcoin::constants::genesis_block;
use bdk_wallet::bitcoin::{BlockHash, Transaction};

use crate::wallet::{esplora_tip_height, validate_esplora_url, Net};

pub type ElectrumClient = BdkElectrumClient<electrum_client::Client>;

/// Seconds to wait for each reply.
const ELECTRUM_TIMEOUT: u8 = 30;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Backend {
    Electrum,
    Esplora,
}

impl Backend {
    /// The default comes first.
    pub const ALL: [Backend; 2] = [Backend::Electrum, Backend::Esplora];

    pub fn index(&self) -> usize {
        match self {
            Backend::Electrum => 0,
            Backend::Esplora => 1,
        }
    }

    pub fn display(&self) -> &'static str {
        match self {
            Backend::Electrum => "Electrum",
            Backend::Esplora => "Esplora",
        }
    }

    /// The backend that a complete server URL is for.
    pub fn of(url: &str) -> Result<Backend> {
        match url.trim().split_once("://").map(|(scheme, _)| scheme) {
            Some("ssl" | "tcp") => Ok(Backend::Electrum),
            Some("https" | "http") => Ok(Backend::Esplora),
            _ => bail!("server URL must start with ssl:// (Electrum) or https:// (Esplora): {}", url.trim()),
        }
    }

    pub fn default_url(&self, net: Net) -> &'static str {
        match self {
            Backend::Electrum => net.default_electrum(),
            Backend::Esplora => net.default_esplora(),
        }
    }

    /// Check what the user typed for this backend and complete it: the
    /// encrypted scheme is added when there is none.
    pub fn parse_url(&self, text: &str) -> Result<String> {
        let text = text.trim();
        let url = match (text.contains("://"), self) {
            (true, _) => text.to_string(),
            (false, Backend::Electrum) => format!("ssl://{text}"),
            (false, Backend::Esplora) => format!("https://{text}"),
        };
        if Backend::of(&url)? != *self {
            bail!("this is not an {} URL: {url}", self.display());
        }
        validate_server_url(&url)?;
        Ok(url)
    }
}

/// The server for wallets that do not name one.
pub fn default_server(net: Net) -> &'static str {
    Backend::ALL[0].default_url(net)
}

/// Accept only complete URLs with an encrypted connection, or a server on
/// this computer. Anyone on the path of a plain connection could watch the
/// wallet's addresses or feed it false chain data.
pub fn validate_server_url(url: &str) -> Result<()> {
    match Backend::of(url)? {
        Backend::Esplora => validate_esplora_url(url),
        Backend::Electrum => validate_electrum_url(url),
    }
}

fn validate_electrum_url(url: &str) -> Result<()> {
    let url = url.trim();
    let (scheme, address) = url.split_once("://").unwrap_or(("", url));
    let (host, port) = address
        .rsplit_once(':')
        .ok_or_else(|| anyhow!("Electrum server needs a port, like ssl://host:50002: {url}"))?;
    let ipv6 = host.starts_with('[') && host.ends_with(']');
    if host.is_empty() || host.contains(['/', '@', ' ']) || (host.contains(':') && !ipv6) {
        bail!("Electrum server must look like ssl://host:50002: {url}");
    }
    if !port.parse::<u16>().is_ok_and(|p| p > 0) {
        bail!("Electrum server has an invalid port: {url}");
    }
    if scheme == "tcp" && !matches!(host, "localhost" | "127.0.0.1" | "[::1]") {
        bail!("Electrum server must use ssl:// (tcp:// is only allowed for localhost): {url}");
    }
    Ok(())
}

/// Connect to an Electrum server and check that it follows the chain of `net`.
pub fn connect_electrum(url: &str, net: Net) -> Result<ElectrumClient> {
    validate_electrum_url(url)?;
    // One retry, because the client reports no cause with zero retries.
    let config = electrum_client::ConfigBuilder::new()
        .timeout(Some(ELECTRUM_TIMEOUT))
        .retry(1)
        .build();
    let client = electrum_client::Client::from_config(url.trim(), config)
        .with_context(|| format!("cannot connect to Electrum server {}", url.trim()))?;
    let genesis = client
        .block_header(0)
        .context("reading the first block from the Electrum server")?
        .block_hash();
    if genesis != genesis_block(net.bdk_network()).block_hash() {
        bail!("Electrum server {} is not for {}", url.trim(), net.display());
    }
    Ok(BdkElectrumClient::new(client))
}

/// Tip height of a server, which also shows that the server works.
pub fn server_tip_height(url: &str, net: Net) -> Result<u32> {
    match Backend::of(url)? {
        Backend::Esplora => esplora_tip_height(url),
        Backend::Electrum => electrum_tip_height(&connect_electrum(url, net)?),
    }
}

pub fn electrum_tip_height(client: &ElectrumClient) -> Result<u32> {
    let tip = client.inner.block_headers_subscribe().context("reading Electrum tip height")?;
    u32::try_from(tip.height).context("Electrum server returned an invalid tip height")
}

/// Median time of the block at `height` and the 10 blocks before it.
/// Electrum has no request for it, unlike Esplora.
pub fn electrum_median_time(client: &ElectrumClient, height: u32) -> Result<u64> {
    let start = height.saturating_sub(10);
    let count = (height - start + 1) as usize;
    let headers = client.inner.block_headers(start as usize, count)?.headers;
    if headers.len() != count {
        bail!("Electrum server returned {} of {count} block headers", headers.len());
    }
    Ok(median_time(headers.iter().map(|h| h.time).collect()))
}

/// Where the relative time lock of a coin in this block starts: the median
/// time of the block before it. `None` if the block was reorganised away.
pub fn electrum_start_mtp(client: &ElectrumClient, height: u32, hash: BlockHash) -> Result<Option<u64>> {
    if height == 0 || client.inner.block_header(height as usize)?.block_hash() != hash {
        return Ok(None);
    }
    electrum_median_time(client, height - 1).map(Some)
}

/// The middle time, as Bitcoin Core picks it.
fn median_time(mut times: Vec<u32>) -> u64 {
    times.sort_unstable();
    times.get(times.len() / 2).copied().unwrap_or(0).into()
}

pub fn electrum_broadcast(client: &ElectrumClient, tx: &Transaction) -> Result<()> {
    let Err(error) = client.transaction_broadcast(tx) else { return Ok(()) };
    // The client sends again after a lost reply, and the server then refuses
    // a transaction that it already has.
    if client.inner.transaction_get(&tx.compute_txid()).is_ok() {
        return Ok(());
    }
    Err(error.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn electrum_is_the_default_and_every_default_is_valid() {
        for net in Net::ALL {
            assert_eq!(Backend::of(default_server(net)).unwrap(), Backend::Electrum);
            for backend in Backend::ALL {
                let url = backend.default_url(net);
                assert_eq!(backend.parse_url(url).unwrap(), url);
            }
        }
        let mut urls = Net::ALL.map(default_server).to_vec();
        urls.sort_unstable();
        urls.dedup();
        assert_eq!(urls.len(), Net::ALL.len(), "each network needs its own server");
    }

    #[test]
    fn electrum_urls_are_encrypted_or_local() {
        for url in ["ssl://example.com:50002", "tcp://localhost:50001", "tcp://127.0.0.1:50001", "tcp://[::1]:50001"] {
            validate_server_url(url).unwrap();
        }
        for url in [
            "", "ssl://", "ssl://example.com", "ssl://:50002", "ssl://example.com:0", "ssl://example.com:99999",
            "ssl://example.com:50002/", "ssl://example.com:50002:s", "tcp://example.com:50001",
            "tcp://localhost.example.com:50001", "example.com:50002", "ftp://example.com:21", "http://example.com/api",
        ] {
            assert!(validate_server_url(url).is_err(), "{url}");
        }
    }

    #[test]
    fn typed_urls_are_completed_for_their_backend() {
        assert_eq!(Backend::Electrum.parse_url(" example.com:50002 ").unwrap(), "ssl://example.com:50002");
        assert_eq!(Backend::Esplora.parse_url("example.com/api").unwrap(), "https://example.com/api");
        assert!(Backend::Electrum.parse_url("https://example.com/api").is_err());
        assert!(Backend::Esplora.parse_url("ssl://example.com:50002").is_err());
        assert!(Backend::Electrum.parse_url("").is_err());
        assert!(Backend::Esplora.parse_url("").is_err());
    }

    #[test]
    fn median_time_is_the_middle_of_unsorted_times() {
        assert_eq!(median_time(vec![5, 1, 9, 3, 7, 11, 2, 8, 4, 10, 6]), 6);
        assert_eq!(median_time(vec![2, 1]), 2);
        assert_eq!(median_time(vec![4]), 4);
    }
}
