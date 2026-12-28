//! The worker thread behind every front end: it owns the Jade connection and
//! the wallet, takes [`Command`]s and answers with [`Event`]s.

use bdk_wallet::psbt::PsbtUtils as _;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

use crate::jade::{self, Device};
use crate::mempush;
use crate::saved::{export_backup, import_backup, SavedWallet, SavedWallets};
use crate::server::{default_server, server_tip_height, validate_server_url};
use crate::timelock::{release_text, unix_now, CoinStatus, Timelock};
use crate::wallet::{fingerprint_of_master_xpub, wallet_path, AddrKind, AppWallet, Coin, CoinChoice, Net, WalletSpec};

pub enum Command {
    /// Open the wallet these settings describe, or attach the Jade to the
    /// wallet that is already open (the settings are then ignored).
    Connect { device: Device, net: Net, server_url: String, kind: AddrKind, account: u32, timelock: Option<Timelock> },
    ListSaved,
    /// Open a saved wallet without a Jade.
    OpenSaved { name: String },
    SaveWallet { name: String },
    RemoveSaved { name: String },
    ExportBackup { path: String },
    ImportBackup { input: String, net: Net },
    Sync,
    AbortSync,
    CheckServer { url: String, net: Net },
    /// Use another server for the open wallet, also in its saved copies.
    SetServer { url: String },
    NewAddress,
    VerifyAddress { index: u32 },
    MoreAddresses,
    BuildAndSign { recipients: Vec<(String, u64)>, fee_sat_vb: f32, choice: CoinChoice },
    Broadcast,
    /// Give the signed transaction to mempush.com.
    BroadcastMempush,
    DiscardSigned,
    Disconnect,
    /// Stop the worker now: cancel any running sync, close the Jade
    /// connection, drop the wallet, and exit the thread.
    Shutdown,
}

pub enum Event {
    Log(String),
    /// The result of something the user asked for. Also belongs in the log.
    Notice(String),
    Busy(bool),
    SyncState(bool),
    Connected { state: String, info: jade::JadeDeviceInfo },
    /// A wallet is open, with or without a Jade.
    Opened { spec: WalletSpec, server_url: String },
    ServerSet(String),
    Saved(Vec<SavedWallet>),
    BackupWritten(String),
    Imported,
    Wallet { balance_sat: u64, coins: Vec<Coin>, address: String, address_index: u32, addresses: Vec<(u32, String, bool)>, txs: Vec<(String, i64, Option<u64>, Option<u64>, Option<u64>)> },
    /// `locked` says when the transaction becomes valid, if it is not yet.
    Signed { txid: String, hex: String, details: String, locked: Option<String> },
    Broadcasted(String),
    MempushAccepted(String),
    Error(String),
}

struct SyncDone {
    wallet: AppWallet,
    result: Result<(), String>,
}

struct WorkerState {
    jade: Option<jade::JadeClient>,
    wallet: Option<AppWallet>,
    address_count: u32,
    pending_tx: Option<bdk_wallet::bitcoin::Transaction>,
    /// While a sync runs on its own thread: its result channel, its
    /// cancellation flag, and timing for heartbeat log lines. Commands
    /// received in the meantime wait in `pending`.
    sync_done: Option<Receiver<SyncDone>>,
    sync_cancel: Option<std::sync::Arc<AtomicBool>>,
    sync_started: Option<Instant>,
    last_heartbeat: Instant,
    pending: VecDeque<Command>,
}

fn wallet_snapshot(w: &AppWallet, address_count: u32) -> Event {
    Event::Wallet {
        balance_sat: w.balance().to_sat(),
        coins: {
            // Spendable first, then by release time.
            let mut coins = w.coins();
            coins.sort_by_key(|c| match &c.status {
                CoinStatus::Spendable => (0, 0),
                CoinStatus::Locked { estimate, .. } => (1, *estimate),
                CoinStatus::AwaitingConfirmation => (2, 0),
            });
            coins
        },
        address: w.peek_address(w.next_unused_index()),
        address_index: w.next_unused_index(),
        addresses: w
            .derive_addresses(address_count)
            .into_iter()
            .map(|(i, a)| (i, a, w.is_revealed(i)))
            .collect(),
        txs: w.transactions(),
    }
}

/// Unlock the Jade and read the key for a wallet. For timelocked wallets,
/// also register the descriptor, which the user confirms on the Jade.
fn unlock_jade(
    device: Device,
    net: Net,
    kind: AddrKind,
    account: u32,
    timelock: Option<Timelock>,
    open: Option<&WalletSpec>,
    log: &dyn Fn(String),
) -> anyhow::Result<(jade::JadeClient, WalletSpec)> {
    log(format!("Opening {device} on {} …", net.display()));
    let mut client = jade::JadeClient::open(device)?;
    log(format!("Jade: {}", serde_json::to_string_pretty(&client.version_info).unwrap_or_default()));
    if client.jade_state() != "READY" {
        log("Unlock your Jade: enter the PIN on the device when prompted …".into());
    }
    if !net.is_mainnet() {
        log(format!("Note: {} is presented to the Jade as \"testnet\" (same keys and addresses). The Jade must allow test networks.", net.display()));
    }
    client.auth_user(net.jade_name())?;
    log(format!("Jade unlocked (state: {}).", client.jade_state()));
    let master_xpub = client.get_xpub(net.jade_name(), &[])?;
    let spec = WalletSpec {
        net,
        fingerprint: fingerprint_of_master_xpub(&master_xpub)?,
        xpub: client.get_xpub(net.jade_name(), &wallet_path(net, kind, account, timelock))?,
        kind,
        account,
        timelock,
    };
    if let Some(open) = open {
        if *open != spec {
            anyhow::bail!(
                "this Jade cannot sign for the open wallet: its fingerprint is {}, the wallet needs {}",
                spec.fingerprint, open.fingerprint
            );
        }
    }
    if let Some(reg) = spec.jade_registration() {
        log(format!("Registering the timelocked wallet as \"{}\". Check the descriptor on the Jade and confirm …\n{}\n@0 = {}", reg.name, reg.template, reg.key));
        client
            .register_descriptor(net.jade_name(), &reg.name, &reg.template, &reg.key)
            .map_err(|e| e.context("the Jade did not register the timelocked wallet (it needs firmware 1.0.30 or later)"))?;
    }
    Ok((client, spec))
}

fn send_saved(tx: &Sender<Event>) -> anyhow::Result<()> {
    let (wallets, problems) = SavedWallets::open_default()?.list()?;
    for p in problems {
        let _ = tx.send(Event::Log(p));
    }
    let _ = tx.send(Event::Saved(wallets));
    Ok(())
}

/// The timelock of a wallet in words, also when there is none.
pub fn timelock_text(spec: &WalletSpec) -> String {
    spec.timelock.map_or_else(|| "no timelock".to_string(), |lock| lock.describe())
}

/// Why a transaction that spends these locked coins is not valid yet.
fn locked_text(coins: &[Coin]) -> Option<String> {
    let count = coins.len();
    let latest = coins
        .iter()
        .filter_map(|c| match c.status {
            CoinStatus::Locked { estimate, .. } => Some(estimate),
            _ => None,
        })
        .max();
    let when = if coins.iter().any(|c| c.status == CoinStatus::AwaitingConfirmation) {
        "when their locks have started and passed".to_string()
    } else {
        release_text(latest?, unix_now())
    };
    Some(format!("Not valid yet: it spends {count} locked coin(s). Estimated release: {when}."))
}

/// Commands on saved wallets and backups.
fn handle_saved(cmd: Command, st: &mut WorkerState, tx: &Sender<Event>) -> anyhow::Result<()> {
    let log = |s: String| {
        let _ = tx.send(Event::Log(s));
    };
    let notice = |s: String| {
        let _ = tx.send(Event::Notice(s));
    };
    let open_wallet = |st: &WorkerState, name: String| -> anyhow::Result<SavedWallet> {
        let w = st.wallet.as_ref().ok_or_else(|| anyhow::anyhow!("Open a wallet first."))?;
        Ok(SavedWallet { name, spec: w.spec.clone(), server_url: Some(w.server_url.clone()) })
    };
    match cmd {
        Command::SaveWallet { name } => {
            let wallet = open_wallet(st, name.trim().to_string())?;
            SavedWallets::open_default()?.save(&wallet)?;
            notice(format!(
                "Wallet saved as \"{}\". Fingerprint {}, {}.",
                wallet.name,
                wallet.spec.fingerprint,
                timelock_text(&wallet.spec)
            ));
        }
        Command::OpenSaved { name } => {
            if st.wallet.is_some() {
                anyhow::bail!("Close the open wallet first.");
            }
            let saved = SavedWallets::open_default()?.load(&name)?;
            let url = saved.server_url.unwrap_or_else(|| default_server(saved.spec.net).to_string());
            let w = AppWallet::load_or_create(saved.spec.clone(), &url)?;
            log(format!("Opened \"{name}\" without a Jade. Connect the Jade to verify addresses and sign."));
            let _ = tx.send(Event::Opened { spec: saved.spec, server_url: url });
            let _ = tx.send(wallet_snapshot(&w, st.address_count));
            st.wallet = Some(w);
            handle(Command::Sync, st, tx);
        }
        Command::RemoveSaved { name } => {
            SavedWallets::open_default()?.remove(&name)?;
            log(format!("Removed \"{name}\" from the saved wallets."));
        }
        Command::ExportBackup { path } => {
            let mut wallet = open_wallet(st, String::new())?;
            // Keep the user's name for the wallet, if it has one.
            let (saved, _) = SavedWallets::open_default()?.list()?;
            wallet.name = saved
                .into_iter()
                .find(|s| s.spec == wallet.spec)
                .map(|s| s.name)
                .unwrap_or_else(|| wallet.spec.default_name());
            let path = export_backup(&path, &wallet)?;
            log(format!("Descriptor backup written and checked: {}", path.display()));
            let _ = tx.send(Event::BackupWritten(path.display().to_string()));
        }
        Command::ImportBackup { input, net } => {
            let wallet = import_backup(&input, net)?;
            SavedWallets::open_default()?.save(&wallet)?;
            notice(format!("Restored \"{}\" on {}. First address: {}", wallet.name, wallet.spec.net.display(), wallet.spec.first_address()?));
            let _ = tx.send(Event::Imported);
        }
        _ => {}
    }
    send_saved(tx)
}

fn handle(cmd: Command, st: &mut WorkerState, tx: &Sender<Event>) {
    let log = |s: String| {
        let _ = tx.send(Event::Log(s));
    };
    let notice = |s: String| {
        let _ = tx.send(Event::Notice(s));
    };
    match cmd {
        Command::Shutdown => {
            // Normally intercepted by the worker loop before queueing;
            // handled here too so every path stops the same way.
            shutdown_worker(st, tx);
        }
        Command::Disconnect => {
            st.jade = None;
            st.wallet = None;
            st.pending_tx = None;
            log("Disconnected.".into());
        }
        Command::DiscardSigned => {
            st.pending_tx = None;
            log("Removed the signed transaction from the app.".into());
        }
        cmd @ (Command::ListSaved
        | Command::OpenSaved { .. }
        | Command::SaveWallet { .. }
        | Command::RemoveSaved { .. }
        | Command::ExportBackup { .. }
        | Command::ImportBackup { .. }) => {
            if let Err(e) = handle_saved(cmd, st, tx) {
                let _ = tx.send(Event::Error(format!("{e:#}")));
            }
        }
        Command::Connect { device, net, server_url, kind, account, timelock } => {
            let _ = tx.send(Event::Busy(true));
            let mut auto_sync = false;
            let result = match st.wallet.as_ref().map(|w| w.spec.clone()) {
                Some(open) => unlock_jade(device, open.net, open.kind, open.account, open.timelock, Some(&open), &log)
                    .map(|(client, _)| client),
                None => unlock_jade(device, net, kind, account, timelock, None, &log).and_then(|(client, spec)| {
                    let w = AppWallet::load_or_create(spec.clone(), &server_url)?;
                    if spec.timelock.is_some() {
                        // The seed alone cannot find these coins again, so
                        // never leave the lock unrecorded.
                        let saved = SavedWallets::open_default()?;
                        if !saved.list()?.0.iter().any(|s| s.spec == spec) {
                            let name = spec.default_name();
                            saved.save(&SavedWallet { name: name.clone(), spec: spec.clone(), server_url: Some(server_url.clone()) })?;
                            log(format!("Timelocked wallet saved as \"{name}\". Back up its descriptor too: the recovery phrase alone is not enough to find its coins."));
                        }
                        send_saved(tx)?;
                    }
                    let _ = tx.send(Event::Opened { spec, server_url: server_url.clone() });
                    let _ = tx.send(wallet_snapshot(&w, st.address_count));
                    st.wallet = Some(w);
                    auto_sync = true;
                    Ok(client)
                }),
            };
            match result {
                Ok(client) => {
                    let _ = tx.send(Event::Connected { state: client.jade_state(), info: client.device_info() });
                    st.jade = Some(client);
                }
                Err(e) => {
                    let _ = tx.send(Event::Error(format!("{e:#}")));
                }
            }
            let _ = tx.send(Event::Busy(false));
            if auto_sync {
                log("Connected — syncing wallet automatically…".into());
                handle(Command::Sync, st, tx);
            }
        }
        Command::Sync => {
            // Run the blocking sync on its own thread so the worker
            // can log heartbeats, queue commands, and shut down cleanly
            // instead of being stuck inside the network call.
            if st.sync_done.is_some() {
                log("Sync already running.".into());
            } else if let Some(mut w) = st.wallet.take() {
                let _ = tx.send(Event::Busy(true));
                let _ = tx.send(Event::SyncState(true));
                log("Sync started…".into());
                let cancel = std::sync::Arc::new(AtomicBool::new(false));
                st.sync_cancel = Some(cancel.clone());
                st.sync_started = Some(Instant::now());
                st.last_heartbeat = Instant::now();
                let (done_tx, done_rx) = channel::<SyncDone>();
                let ev_tx = tx.clone();
                std::thread::spawn(move || {
                    let result = w
                        .sync(&cancel, &mut |msg| {
                            let _ = ev_tx.send(Event::Log(msg));
                        })
                        .map_err(|e| format!("{e:#}"));
                    let _ = done_tx.send(SyncDone { wallet: w, result });
                });
                st.sync_done = Some(done_rx);
            } else {
                let _ = tx.send(Event::Error("Open a wallet first.".into()));
            }
        }
        Command::AbortSync => {
            if let Some(cancel) = &st.sync_cancel {
                cancel.store(true, Ordering::SeqCst);
                log("Aborting sync…".into());
            } else {
                log("No sync running to abort.".into());
            }
        }
        Command::SetServer { url } => {
            let outcome = (|| -> anyhow::Result<usize> {
                validate_server_url(&url)?;
                let w = st.wallet.as_mut().ok_or_else(|| anyhow::anyhow!("Open a wallet first."))?;
                let copies = SavedWallets::open_default()?.set_server(&w.spec, &url)?;
                w.server_url = url.clone();
                send_saved(tx)?;
                Ok(copies)
            })();
            match outcome {
                Ok(copies) => {
                    log(format!("Server changed to {url}{}.", if copies > 0 { " and saved" } else { "" }));
                    let _ = tx.send(Event::ServerSet(url));
                    handle(Command::Sync, st, tx);
                }
                Err(e) => {
                    let _ = tx.send(Event::Error(format!("Server not changed: {e:#}")));
                }
            }
        }
        Command::CheckServer { url, net } => {
            let _ = tx.send(Event::Busy(true));
            log(format!("Checking server {url} …"));
            match server_tip_height(&url, net) {
                Ok(height) => notice(format!("Server OK: {url} — tip height {height}")),
                Err(e) => {
                    let _ = tx.send(Event::Error(format!(
                        "Server check failed for {url}: {e:#}"
                    )));
                }
            }
            let _ = tx.send(Event::Busy(false));
        }
        Command::NewAddress => match st.wallet.as_mut() {
            Some(w) => match w.next_address() {
                Ok(addr) => {
                    log(format!("New receive address: {addr}"));
                    let snap = wallet_snapshot(w, st.address_count);
                    let _ = tx.send(snap);
                }
                Err(e) => {
                    let _ = tx.send(Event::Error(format!("{e:#}")));
                }
            },
            None => {
                let _ = tx.send(Event::Error("Open a wallet first.".into()));
            }
        },
        Command::MoreAddresses => {
            st.address_count = st.address_count.saturating_add(10).min(200);
            match st.wallet.as_ref() {
                Some(w) => {
                    let snap = wallet_snapshot(w, st.address_count);
                    let _ = tx.send(snap);
                }
                None => {
                    let _ = tx.send(Event::Error("Open a wallet first.".into()));
                }
            }
        }
        Command::VerifyAddress { index } => {
            let _ = tx.send(Event::Busy(true));
            let outcome = (|| -> anyhow::Result<String> {
                let w = st.wallet.as_ref().ok_or_else(|| anyhow::anyhow!("Open a wallet first."))?;
                let j = st.jade.as_mut().ok_or_else(|| anyhow::anyhow!("Jade not connected."))?;
                let network = w.spec.net.jade_name();
                let theirs = match w.spec.jade_registration() {
                    Some(reg) => j.get_descriptor_address(network, &reg.name, index)?,
                    None => {
                        let mut path = w.spec.path();
                        path.extend([0, index]);
                        j.get_receive_address(network, w.spec.kind.jade_variant(), &path)?
                    }
                };
                let ours = w.peek_address(index);
                if theirs != ours {
                    anyhow::bail!("address mismatch, do not use it: the Jade shows {theirs}, this app has {ours}");
                }
                Ok(theirs)
            })();
            match outcome {
                Ok(addr) => notice(format!("Jade confirmed address: {addr}")),
                Err(e) => {
                    let _ = tx.send(Event::Error(format!("{e:#}")));
                }
            }
            let _ = tx.send(Event::Busy(false));
        }
        Command::BuildAndSign { recipients, fee_sat_vb, choice } => {
            let _ = tx.send(Event::Busy(true));
            let outcome = (|| -> anyhow::Result<(String, String, String, Option<String>, bdk_wallet::bitcoin::Transaction)> {
                let w = st.wallet.as_mut().ok_or_else(|| anyhow::anyhow!("Open a wallet first."))?;
                let j = st.jade.as_mut().ok_or_else(|| anyhow::anyhow!("Jade not connected."))?;
                let psbt = w.build_psbt(&recipients, fee_sat_vb, &choice)?;
                let locked = locked_text(&w.locked_inputs(&psbt.unsigned_tx));
                // Show exactly what the Jade is about to sign, so a bad
                // server or a typo is visible before signing.
                let network = w.spec.net.bdk_network();
                let mut details = String::new();
                for (i, out) in psbt.unsigned_tx.output.iter().enumerate() {
                    let addr = bdk_wallet::bitcoin::Address::from_script(&out.script_pubkey, network)
                        .map(|a| a.to_string())
                        .unwrap_or_else(|_| "<unknown script>".to_string());
                    details.push_str(&format!("Output {i}: {} sat to {addr}{}\n", out.value.to_sat(), if w.wallet.is_mine(out.script_pubkey.clone()) { " (this wallet)" } else { "" }));
                }
                match psbt.fee_amount() {
                    Some(fee) => details.push_str(&format!("Fee: {} sat", fee.to_sat())),
                    None => details.push_str("Fee: unknown"),
                }
                if let Some(lock) = w.spec.timelock.filter(|l| l.is_relative()) {
                    if psbt.unsigned_tx.output.iter().any(|o| w.wallet.is_mine(o.script_pubkey.clone())) {
                        details.push_str(&format!("\nOutputs to this wallet are locked again: {}", lock.describe()));
                    }
                }
                if let Some(text) = &locked {
                    details.push_str(&format!("\n{text}"));
                }
                log(format!("Transaction to sign:\n{details}"));
                log(format!("PSBT created ({} input(s)). Confirm on the Jade …", psbt.inputs.len()));
                let signed_bytes = j.sign_psbt(w.spec.net.jade_name(), &psbt.serialize())?;
                let signed_psbt = bdk_wallet::bitcoin::Psbt::deserialize(&signed_bytes)
                    .map_err(|e| anyhow::anyhow!("Jade returned an invalid PSBT: {e}"))?;
                let final_tx = w.finalize(signed_psbt)?;
                let hex = bdk_wallet::bitcoin::consensus::encode::serialize_hex(&final_tx);
                Ok((final_tx.compute_txid().to_string(), hex, details, locked, final_tx))
            })();
            match outcome {
                Ok((txid, hex, details, locked, final_tx)) => {
                    st.pending_tx = Some(final_tx);
                    let _ = tx.send(Event::Signed { txid, hex, details, locked });
                }
                Err(e) => {
                    let _ = tx.send(Event::Error(format!("{e:#}")));
                }
            }
            let _ = tx.send(Event::Busy(false));
        }
        Command::BroadcastMempush => {
            let _ = tx.send(Event::Busy(true));
            let outcome = (|| -> anyhow::Result<String> {
                let w = st.wallet.as_ref().ok_or_else(|| anyhow::anyhow!("Open a wallet first."))?;
                let txv = st.pending_tx.as_ref().ok_or_else(|| anyhow::anyhow!("No signed transaction to broadcast."))?;
                mempush::submit(w.spec.net, txv)
            })();
            // Keep the transaction: it is not in the mempool yet, and the
            // user can still broadcast it through the wallet's server.
            let _ = tx.send(match outcome {
                Ok(txid) => Event::MempushAccepted(txid),
                Err(e) => Event::Error(format!("{e:#}")),
            });
            let _ = tx.send(Event::Busy(false));
        }
        Command::Broadcast => {
            let _ = tx.send(Event::Busy(true));
            let outcome = (|| -> anyhow::Result<String> {
                let w = st.wallet.as_mut().ok_or_else(|| anyhow::anyhow!("Open a wallet first."))?;
                let txv = st.pending_tx.as_ref().ok_or_else(|| anyhow::anyhow!("No signed transaction to broadcast."))?;
                w.broadcast(txv)
            })();
            match outcome {
                Ok(txid) => {
                    st.pending_tx = None;
                    let _ = tx.send(Event::Broadcasted(txid));
                    if let Some(w) = &st.wallet {
                        let _ = tx.send(wallet_snapshot(w, st.address_count));
                    }
                }
                Err(e) => {
                    let _ = tx.send(Event::Error(format!("{e:#}")));
                }
            }
            let _ = tx.send(Event::Busy(false));
        }
    }
}

/// Cancel any running sync, close the Jade port, drop the wallet, and
/// clear queued work. Called on app shutdown; the worker then exits.
fn shutdown_worker(st: &mut WorkerState, tx: &Sender<Event>) {
    if let Some(cancel) = &st.sync_cancel {
        cancel.store(true, Ordering::SeqCst);
    }
    st.jade = None;
    st.wallet = None;
    st.pending_tx = None;
    st.pending.clear();
    let _ = tx.send(Event::Log(
        "Shutting down: sync cancelled, Jade disconnected.".into(),
    ));
    let _ = tx.send(Event::Busy(false));
}

pub fn spawn_worker() -> (Sender<Command>, Receiver<Event>, std::thread::JoinHandle<()>) {
    let (cmd_tx, cmd_rx) = channel::<Command>();
    let (ev_tx, ev_rx) = channel::<Event>();
    let handle = std::thread::spawn(move || {
        let mut st = WorkerState {
            jade: None,
            wallet: None,
            address_count: 10,
            pending_tx: None,
            sync_done: None,
            sync_cancel: None,
            sync_started: None,
            last_heartbeat: Instant::now(),
            pending: VecDeque::new(),
        };
        loop {
            // 1) A finished sync hands its wallet back.
            if let Some(rx) = &st.sync_done {
                match rx.try_recv() {
                    Ok(done) => {
                        st.sync_done = None;
                        st.sync_cancel = None;
                        st.sync_started = None;
                        st.wallet = Some(done.wallet);
                        match done.result {
                            Ok(()) => {
                                let _ = ev_tx.send(Event::Log("Sync complete.".into()));
                                if let Some(w) = &st.wallet {
                                    let snap = wallet_snapshot(w, st.address_count);
                                    let _ = ev_tx.send(snap);
                                }
                            }
                            Err(e) if e.contains("cancelled") => {
                                let _ = ev_tx.send(Event::Log("Sync cancelled.".into()));
                            }
                            Err(e) => {
                                let _ = ev_tx.send(Event::Error(e));
                            }
                        }
                        let _ = ev_tx.send(Event::SyncState(false));
                        let _ = ev_tx.send(Event::Busy(false));
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => {
                        // 2) Heartbeat progress line while the sync runs.
                        if st.last_heartbeat.elapsed() >= Duration::from_secs(5) {
                            st.last_heartbeat = Instant::now();
                            let secs = st
                                .sync_started
                                .map(|s| s.elapsed().as_secs())
                                .unwrap_or(0);
                            let _ = ev_tx.send(Event::Log(format!(
                                "Sync still running… {secs}s elapsed (waiting for the server)"
                            )));
                        }
                    }
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        st.sync_done = None;
                        st.sync_cancel = None;
                        st.sync_started = None;
                        let _ = ev_tx.send(Event::SyncState(false));
                        let _ = ev_tx.send(Event::Busy(false));
                    }
                }
            }
            // 3) Queued commands run once no sync owns the wallet.
            if st.sync_done.is_none() {
                if let Some(cmd) = st.pending.pop_front() {
                    handle(cmd, &mut st, &ev_tx);
                    continue;
                }
            }
            // 4) Next command, with a timeout so sync completion and
            //    heartbeats are noticed. Shutdown bypasses the queue.
            match cmd_rx.recv_timeout(Duration::from_millis(100)) {
                Ok(Command::Shutdown) => {
                    shutdown_worker(&mut st, &ev_tx);
                    break;
                }
                Ok(Command::AbortSync) => {
                    // Bypass the queue: a queued abort would only run
                    // after the sync it is meant to stop has finished.
                    handle(Command::AbortSync, &mut st, &ev_tx);
                }
                Ok(cmd) => {
                    if st.sync_done.is_some() {
                        st.pending.push_back(cmd);
                    } else {
                        handle(cmd, &mut st, &ev_tx);
                    }
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                    // Loop back to poll the sync thread / heartbeat.
                    continue;
                }
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                    // The app dropped its sender without an explicit
                    // Shutdown; stop the same clean way.
                    shutdown_worker(&mut st, &ev_tx);
                    break;
                }
            }
        }
    });
    (cmd_tx, ev_rx, handle)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn join_within(handle: std::thread::JoinHandle<()>, secs: u64) {
        let deadline = Instant::now() + Duration::from_secs(secs);
        while !handle.is_finished() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(handle.is_finished(), "worker thread did not exit within {secs}s");
        handle.join().unwrap();
    }

    #[test]
    fn worker_exits_on_shutdown_command() {
        let (tx, _rx, handle) = spawn_worker();
        tx.send(Command::Shutdown).unwrap();
        join_within(handle, 5);
    }

    fn collect_events_until(rx: &Receiver<Event>, want: impl Fn(&Event) -> bool) -> bool {
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            match rx.recv_timeout(Duration::from_millis(50)) {
                Ok(ev) => {
                    if want(&ev) {
                        return true;
                    }
                }
                Err(_) => {}
            }
        }
        false
    }

    #[test]
    fn abort_sync_without_running_sync_logs() {
        let (tx, rx, handle) = spawn_worker();
        tx.send(Command::AbortSync).unwrap();
        let found = collect_events_until(&rx, |ev| {
            matches!(ev, Event::Log(s) if s.contains("No sync running"))
        });
        assert!(found, "expected a 'No sync running' log line");
        tx.send(Command::Shutdown).unwrap();
        join_within(handle, 5);
    }

    #[test]
    fn check_server_rejects_plain_connections_without_network() {
        let (tx, rx, handle) = spawn_worker();
        for url in ["http://mempool.space/api", "tcp://mempool.space:50001"] {
            tx.send(Command::CheckServer { url: url.to_string(), net: Net::Mainnet }).unwrap();
            let found = collect_events_until(&rx, |ev| {
                matches!(ev, Event::Error(s) if s.contains("Server check failed") && s.contains("localhost"))
            });
            assert!(found, "expected a server check failure for {url}");
        }
        tx.send(Command::Shutdown).unwrap();
        join_within(handle, 5);
    }

    #[test]
    fn worker_exits_when_sender_is_dropped() {
        let (tx, _rx, handle) = spawn_worker();
        drop(tx);
        join_within(handle, 5);
    }

    /// Create a timelocked wallet, back it up, restore it from the backup,
    /// open it without a Jade, then attach the Jade and verify an address.
    #[test]
    #[ignore = "needs a running Jade emulator"]
    fn timelocked_wallet_survives_backup_and_restore() {
        let home = std::env::temp_dir().join(format!("jadew-worker-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        std::env::set_var("HOME", &home);
        let address = std::env::var("JADE_TCP").unwrap_or_else(|_| jade::DEFAULT_TCP_ADDRESS.into());
        let device = format!("{}{address}", jade::TCP_PREFIX);
        let mnemonic = "abandon ".repeat(11) + "about";
        let params = serde_cbor::Value::Map(
            [(serde_cbor::Value::Text("mnemonic".into()), serde_cbor::Value::Text(mnemonic))].into(),
        );
        jade::JadeClient::connect(&device).unwrap().call("debug_set_mnemonic", Some(params)).unwrap();

        let (tx, rx, handle) = spawn_worker();
        // Everything up to the wanted event. No server runs here, so
        // sync errors are expected.
        let wait = |want: &dyn Fn(&Event) -> bool| {
            let deadline = Instant::now() + Duration::from_secs(40);
            let mut seen = Vec::new();
            while Instant::now() < deadline {
                match rx.recv_timeout(Duration::from_millis(100)) {
                    Ok(ev) if want(&ev) => return ev,
                    Ok(Event::Error(e)) | Ok(Event::Log(e)) => seen.push(e),
                    _ => {}
                }
            }
            panic!("event did not arrive: {seen:#?}");
        };
        let connect = |timelock| Command::Connect {
            device: Device::Name(device.clone()),
            net: Net::Signet,
            server_url: "tcp://127.0.0.1:1".into(),
            kind: AddrKind::NativeSegwit,
            account: 0,
            timelock,
        };
        let lock = Timelock::RelativeBlocks(144);
        tx.send(connect(Some(lock))).unwrap();
        // The lock is recorded without asking.
        wait(&|e| matches!(e, Event::Saved(s) if s.len() == 1 && s[0].spec.timelock == Some(lock)));
        let Event::Opened { spec, .. } = wait(&|e| matches!(e, Event::Opened { .. })) else { unreachable!() };
        wait(&|e| matches!(e, Event::Connected { .. }));

        let backup = home.join("backup.json").display().to_string();
        tx.send(Command::ExportBackup { path: backup.clone() }).unwrap();
        wait(&|e| matches!(e, Event::BackupWritten(_)));
        tx.send(Command::Disconnect).unwrap();
        let name = spec.default_name();
        tx.send(Command::RemoveSaved { name: name.clone() }).unwrap();
        wait(&|e| matches!(e, Event::Saved(s) if s.is_empty()));

        tx.send(Command::ImportBackup { input: backup, net: Net::Mainnet }).unwrap();
        wait(&|e| matches!(e, Event::Saved(s) if s.len() == 1 && s[0].spec == spec));
        tx.send(Command::OpenSaved { name }).unwrap();
        wait(&|e| matches!(e, Event::Opened { spec: s, .. } if *s == spec));
        // The settings differ, but an open wallet decides.
        tx.send(connect(None)).unwrap();
        wait(&|e| matches!(e, Event::Connected { .. }));
        tx.send(Command::VerifyAddress { index: 3 }).unwrap();
        wait(&|e| matches!(e, Event::Notice(s) if s.starts_with("Jade confirmed address: tb1q")));

        tx.send(Command::Shutdown).unwrap();
        join_within(handle, 5);
        std::fs::remove_dir_all(home).unwrap();
    }
}
