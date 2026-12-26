//! Saved wallets and descriptor backups.
//!
//! Both are the same small JSON document. It holds the network and the
//! descriptor, which is all that is needed to rebuild a watch-only wallet.
//! There is no secret in it, but it lets anyone see the wallet's history.

use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::server::validate_server_url;
use crate::wallet::{data_dir, home_dir, with_checksum, Net, WalletSpec};

const FORMAT: &str = "jade-wallet";
const VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
struct Document {
    format: String,
    version: u32,
    name: String,
    network: String,
    /// Receive and change branches in one descriptor.
    descriptor: String,
    /// The same two branches apart, for software without `<0;1>` support.
    /// Informative, like the timelock text: only `descriptor` is read back.
    #[serde(default)]
    receive_descriptor: String,
    #[serde(default)]
    change_descriptor: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    timelock: Option<String>,
    /// Checked when the document is read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    first_address: Option<String>,
    /// Files from version 0.1 call it `esplora_url`.
    #[serde(default, alias = "esplora_url", skip_serializing_if = "Option::is_none")]
    server_url: Option<String>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct SavedWallet {
    pub name: String,
    pub spec: WalletSpec,
    /// Only in saved wallets, never in backups.
    pub server_url: Option<String>,
}

impl SavedWallet {
    fn to_json(&self, with_server: bool) -> Result<String> {
        let (receive, change) = self.spec.descriptors();
        let doc = Document {
            format: FORMAT.into(),
            version: VERSION,
            name: self.name.clone(),
            network: self.spec.net.label().into(),
            descriptor: self.spec.descriptor(),
            receive_descriptor: with_checksum(&receive),
            change_descriptor: with_checksum(&change),
            timelock: self.spec.timelock.map(|l| l.describe()),
            first_address: Some(self.spec.first_address()?),
            server_url: self.server_url.clone().filter(|_| with_server),
        };
        Ok(serde_json::to_string_pretty(&doc)? + "\n")
    }

    fn from_json(text: &str) -> Result<Self> {
        let doc: Document = serde_json::from_str(text).context("not a Jade Wallet file")?;
        if doc.format != FORMAT {
            bail!("not a Jade Wallet file");
        }
        if doc.version > VERSION {
            bail!("this file was made by a newer version of Jade Wallet");
        }
        check_name(&doc.name)?;
        let net = Net::from_label(&doc.network)
            .ok_or_else(|| anyhow!("unknown network \"{}\"", doc.network))?;
        let spec = WalletSpec::from_descriptor(&doc.descriptor, net)?;
        if let Some(expected) = doc.first_address {
            if spec.first_address()? != expected {
                bail!("the first address does not match the descriptor: the file is damaged or was edited");
            }
        }
        Ok(Self {
            name: doc.name,
            spec,
            server_url: doc.server_url.filter(|u| validate_server_url(u).is_ok()),
        })
    }
}

/// Names become file names, so keep them simple.
pub fn check_name(name: &str) -> Result<()> {
    let ok = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ' ');
    if name.is_empty() || name.len() > 64 || name.trim() != name || !name.chars().all(ok) {
        bail!("wallet names use 1 to 64 letters, digits, spaces, - and _");
    }
    Ok(())
}

/// Create `path` readable only by its owner. Fails if it exists.
fn write_new(path: &Path, text: &str) -> Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(path)
        .with_context(|| format!("cannot create {}", path.display()))?;
    file.write_all(text.as_bytes())
        .and_then(|_| file.sync_all())
        .with_context(|| format!("writing {}", path.display()))
}

/// The folder with one JSON file per saved wallet.
pub struct SavedWallets {
    dir: PathBuf,
}

impl SavedWallets {
    /// `~/.jade-wallet/saved`
    pub fn open_default() -> Result<Self> {
        Self::open(data_dir()?.join("saved"))
    }

    pub fn open(dir: PathBuf) -> Result<Self> {
        std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
        Ok(Self { dir })
    }

    fn file(&self, name: &str) -> Result<PathBuf> {
        check_name(name)?;
        Ok(self.dir.join(format!("{name}.json")))
    }

    /// All readable wallets by name, and one message per unreadable file.
    pub fn list(&self) -> Result<(Vec<SavedWallet>, Vec<String>)> {
        let (mut wallets, mut problems) = (Vec::new(), Vec::new());
        for entry in std::fs::read_dir(&self.dir)? {
            let path = entry?.path();
            if path.extension().is_none_or(|e| e != "json") {
                continue;
            }
            let name = path.file_stem().unwrap_or_default().to_string_lossy();
            match self.load(&name) {
                Ok(w) => wallets.push(w),
                Err(e) => problems.push(format!("Skipped {}: {e:#}", path.display())),
            }
        }
        wallets.sort_by(|a, b| a.name.cmp(&b.name));
        Ok((wallets, problems))
    }

    pub fn load(&self, name: &str) -> Result<SavedWallet> {
        let path = self.file(name)?;
        let text = std::fs::read_to_string(&path)
            .with_context(|| format!("reading {}", path.display()))?;
        // The file name decides, also after the user renamed the file.
        Ok(SavedWallet { name: name.to_string(), ..SavedWallet::from_json(&text)? })
    }

    /// Save a wallet. A name that belongs to a different wallet is refused,
    /// because replacing it could lose the only copy of its descriptor.
    pub fn save(&self, wallet: &SavedWallet) -> Result<()> {
        let path = self.file(&wallet.name)?;
        if path.exists() {
            match self.load(&wallet.name) {
                Ok(old) if old.spec == wallet.spec => {}
                _ => bail!("another wallet is already saved as \"{}\"", wallet.name),
            }
        }
        // Write next to the target and rename, so a crash leaves the old file.
        let temp = self.dir.join(format!("{}.tmp", wallet.name));
        let _ = std::fs::remove_file(&temp);
        write_new(&temp, &wallet.to_json(true)?)?;
        std::fs::rename(&temp, &path).with_context(|| format!("saving {}", path.display()))
    }

    /// Change the server of every saved copy of a wallet. Returns how many.
    pub fn set_server(&self, spec: &WalletSpec, url: &str) -> Result<usize> {
        let copies: Vec<_> = self.list()?.0.into_iter().filter(|w| w.spec == *spec).collect();
        for wallet in &copies {
            self.save(&SavedWallet { server_url: Some(url.to_string()), ..wallet.clone() })?;
        }
        Ok(copies.len())
    }

    pub fn remove(&self, name: &str) -> Result<()> {
        let path = self.file(name)?;
        std::fs::remove_file(&path).with_context(|| format!("removing {}", path.display()))
    }
}

/// `~/x` to a full path.
fn expand_home(path: &str) -> PathBuf {
    match (path.strip_prefix("~/"), home_dir()) {
        (Some(rest), Some(home)) => home.join(rest),
        _ => PathBuf::from(path),
    }
}

/// Write a backup file and read it back. Never replaces a file.
pub fn export_backup(path: &str, wallet: &SavedWallet) -> Result<PathBuf> {
    let path = path.trim();
    if path.is_empty() {
        bail!("choose a file for the backup");
    }
    let path = expand_home(path);
    write_new(&path, &wallet.to_json(false)?)?;
    let text = std::fs::read_to_string(&path).context("reading the backup back")?;
    if SavedWallet::from_json(&text)?.spec != wallet.spec {
        bail!("the backup in {} does not match the wallet", path.display());
    }
    Ok(path)
}

/// Restore from a backup file path, the text of a backup, or a bare
/// descriptor. `net` is used for a bare descriptor only.
pub fn import_backup(input: &str, net: Net) -> Result<SavedWallet> {
    let input = input.trim();
    if input.is_empty() {
        bail!("enter a backup file or a descriptor");
    }
    if input.starts_with('{') {
        return Ok(SavedWallet { server_url: None, ..SavedWallet::from_json(input)? });
    }
    if input.contains("([") {
        let spec = WalletSpec::from_descriptor(input, net)?;
        return Ok(SavedWallet { name: spec.default_name(), spec, server_url: None });
    }
    let path = expand_home(input);
    let text = std::fs::read_to_string(&path)
        .with_context(|| format!("reading {}", path.display()))?;
    let text = text.trim();
    if !text.starts_with('{') && !text.contains("([") {
        bail!("{} is not a wallet backup", path.display());
    }
    import_backup(text, net)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timelock::Timelock;
    use crate::wallet::AddrKind;

    fn wallet(name: &str, timelock: Option<Timelock>) -> SavedWallet {
        SavedWallet {
            name: name.into(),
            spec: WalletSpec {
                net: Net::Testnet4,
                fingerprint: "73c5da0a".into(),
                xpub: "tpubDCBWBScQPGv4Xk3JSbhw6wYYpayMjb2eAYyArpbSqQTbLDpphHGAetB6VQgVeftLML8vDSUEWcC2xDi3qJJ3YCDChJDvqVzpgoYSuT52MhJ".into(),
                kind: AddrKind::NativeSegwit,
                account: 0,
                timelock,
            },
            server_url: Some("https://example.com/api".into()),
        }
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("jadew-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn saved_wallets_are_listed_and_loaded() {
        let dir = temp_dir("saved");
        let store = SavedWallets::open(dir.clone()).unwrap();
        let a = wallet("savings 2030", Some(Timelock::AbsoluteHeight(900_000)));
        let b = wallet("daily", None);
        store.save(&a).unwrap();
        store.save(&b).unwrap();
        store.save(&b).unwrap(); // the same wallet again is fine
        std::fs::write(dir.join("broken.json"), "{}").unwrap();
        let (list, problems) = store.list().unwrap();
        assert_eq!(list, [b.clone(), a.clone()]);
        assert_eq!(problems.len(), 1);
        // A different wallet must not replace a saved one.
        assert!(store.save(&wallet("daily", Some(Timelock::RelativeBlocks(1)))).is_err());
        assert!(store.save(&wallet("broken", None)).is_err());
        assert!(store.save(&wallet("../evil", None)).is_err());
        let url = "ssl://example.com:50002";
        assert_eq!(store.set_server(&b.spec, url).unwrap(), 1);
        assert_eq!(store.load("daily").unwrap().server_url.as_deref(), Some(url));
        assert_eq!(store.load(&a.name).unwrap(), a);
        store.remove("daily").unwrap();
        assert!(store.load("daily").is_err());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.join("savings 2030.json")).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_server_is_saved_and_old_files_keep_theirs() {
        let electrum = SavedWallet { server_url: Some("ssl://example.com:50002".into()), ..wallet("daily", None) };
        let text = electrum.to_json(true).unwrap();
        assert_eq!(SavedWallet::from_json(&text).unwrap(), electrum);
        let old = wallet("daily", None);
        let text = old.to_json(true).unwrap().replace("server_url", "esplora_url");
        assert!(text.contains("esplora_url"));
        assert_eq!(SavedWallet::from_json(&text).unwrap(), old);
        // An unsafe server is dropped, so the default is used.
        let text = text.replace("https://", "http://");
        assert_eq!(SavedWallet::from_json(&text).unwrap().server_url, None);
    }

    #[test]
    fn backups_restore_the_same_wallet() {
        let dir = temp_dir("backup");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("backup.json");
        let path = path.to_str().unwrap();
        let w = wallet("vault", Some(Timelock::RelativeTime(169)));
        export_backup(path, &w).unwrap();
        assert!(export_backup(path, &w).is_err(), "must not replace a file");

        // The file knows its network. The server URL stays out of backups.
        let expected = SavedWallet { server_url: None, ..w.clone() };
        assert_eq!(import_backup(path, Net::Signet).unwrap(), expected);
        let text = std::fs::read_to_string(path).unwrap();
        assert!(!text.contains("example.com"));
        assert_eq!(import_backup(&text, Net::Signet).unwrap(), expected);

        let bare = import_backup(&w.spec.descriptor(), Net::Testnet4).unwrap();
        assert_eq!(bare.spec, w.spec);
        check_name(&bare.name).unwrap();

        // An edited backup is refused, here through the first address.
        let edited = text.replace("testnet4", "signet");
        assert!(import_backup(&edited, Net::Signet).is_ok(), "same keys and addresses");
        let mut json: serde_json::Value = serde_json::from_str(&text).unwrap();
        json["descriptor"] = w.spec.descriptor().split('#').next().unwrap()
            .replace("4194473", "4194474").into();
        assert!(import_backup(&json.to_string(), Net::Signet).is_err());
        assert!(import_backup("/nonexistent/file", Net::Signet).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
