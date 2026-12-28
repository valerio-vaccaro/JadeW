//! Bluetooth Low Energy (BLE) transport for Blockstream Jade on desktop
//! (Linux/BlueZ, macOS/CoreBluetooth, Windows/WinRT) via `btleplug`.
//!
//! Jade exposes its CBOR-RPC stream over the Nordic UART Service (NUS):
//!   - Service: `6e400001-b5a3-f393-e0a9-e50e24dcca9e`
//!   - RX (Host -> Jade, write): `6e400002-b5a3-f393-e0a9-e50e24dcca9e`
//!   - TX (Jade -> Host, indicate/notify): `6e400003-b5a3-f393-e0a9-e50e24dcca9e`

use anyhow::{anyhow, bail, Context, Result};
use btleplug::api::{
    Central, CentralEvent, CharPropFlags, Characteristic, Manager as _, Peripheral as _,
    ScanFilter, WriteType,
};
use btleplug::platform::{Adapter, Manager, Peripheral};
use futures::StreamExt;
use std::collections::VecDeque;
use std::io::{self, ErrorKind, Read, Write};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::OnceLock;
use std::time::Duration;
use tokio::sync::mpsc as async_mpsc;
use tokio::sync::{oneshot, Mutex};
use uuid::Uuid;

use crate::jade::{
    JADE_BLE_RX_CHAR_UUID, JADE_BLE_SERVICE_UUID, JADE_BLE_TX_CHAR_UUID, READ_POLL,
};

/// Default duration for a desktop BLE scan.
pub const DEFAULT_SCAN_DURATION: Duration = Duration::from_secs(4);
/// Conservative default BLE ATT payload chunk (23-byte ATT MTU minus 3-byte header).
/// Safe across all desktop OS stacks even when MTU cannot be queried directly.
pub const DEFAULT_BLE_CHUNK_SIZE: usize = 20;
/// Timeout waiting for a single BLE write batch to be acknowledged.
const BLE_WRITE_TIMEOUT: Duration = Duration::from_secs(15);
/// Timeout for connecting and discovering GATT services (allows time for an OS
/// passkey/pairing prompt).
const BLE_CONNECT_TIMEOUT: Duration = Duration::from_secs(60);

/// A Bluetooth Low Energy Jade discovered during scanning.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BleDevice {
    /// Platform-specific peripheral identifier passed back as `ble:<id>`.
    pub id: String,
    /// Advertised local name (e.g. `Jade 123456`), or the id if unnamed.
    pub name: String,
    /// Received signal strength in dBm, if reported by the OS.
    pub rssi: Option<i16>,
}

impl BleDevice {
    /// Human-readable label for dropdowns and logs.
    pub fn display_label(&self) -> String {
        match self.rssi {
            Some(rssi) => format!("{} ({rssi} dBm)", self.name),
            None => self.name.clone(),
        }
    }
}

fn nus_service_uuid() -> Uuid {
    Uuid::parse_str(JADE_BLE_SERVICE_UUID).expect("valid NUS service UUID")
}

fn nus_rx_uuid() -> Uuid {
    Uuid::parse_str(JADE_BLE_RX_CHAR_UUID).expect("valid NUS RX UUID")
}

fn nus_tx_uuid() -> Uuid {
    Uuid::parse_str(JADE_BLE_TX_CHAR_UUID).expect("valid NUS TX UUID")
}

/// True when a BLE peripheral looks like a Blockstream Jade (either advertises
/// the Nordic UART Service UUID or has a name starting with "Jade").
pub fn may_be_jade_ble(name: Option<&str>, services: &[Uuid]) -> bool {
    let nus = nus_service_uuid();
    if services.contains(&nus) {
        return true;
    }
    name.map(str::trim)
        .is_some_and(|n| n.len() >= 4 && n[..4].eq_ignore_ascii_case("jade"))
}

/// Split `data` into non-empty chunks of at most `chunk_size` bytes.
pub(crate) fn chunk_payload(data: &[u8], chunk_size: usize) -> impl Iterator<Item = &[u8]> {
    data.chunks(chunk_size.max(1))
}

struct BleRuntime {
    rt: tokio::runtime::Runtime,
    adapter: Mutex<Option<(Manager, Adapter)>>,
}

static BLE: OnceLock<std::result::Result<BleRuntime, String>> = OnceLock::new();

fn runtime() -> Result<&'static BleRuntime> {
    let res = BLE.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .thread_name("jade-ble")
            .build()
            .map(|rt| BleRuntime {
                rt,
                adapter: Mutex::new(None),
            })
            .map_err(|e| format!("failed to start Bluetooth runtime: {e}"))
    });
    match res {
        Ok(ble) => Ok(ble),
        Err(msg) => bail!("{msg}"),
    }
}

async fn get_adapter(ble: &BleRuntime) -> Result<Adapter> {
    let mut guard = ble.adapter.lock().await;
    if let Some((_, adapter)) = guard.as_ref() {
        return Ok(adapter.clone());
    }
    let manager = Manager::new()
        .await
        .context("failed to initialize Bluetooth adapter manager")?;
    let adapters = manager
        .adapters()
        .await
        .context("failed to list Bluetooth adapters")?;
    let adapter = adapters
        .into_iter()
        .next()
        .ok_or_else(|| anyhow!("no Bluetooth adapter found on this computer"))?;
    *guard = Some((manager, adapter.clone()));
    Ok(adapter)
}

/// Scan for nearby Bluetooth Jade devices for `duration`.
/// With `all`, include any named BLE peripheral (useful for DIY Jade builds
/// with custom names).
pub fn scan_devices(duration: Duration, all: bool) -> Result<Vec<BleDevice>> {
    let ble = runtime()?;
    ble.rt.block_on(scan_devices_async(ble, duration, all))
}

async fn scan_devices_async(
    ble: &BleRuntime,
    duration: Duration,
    all: bool,
) -> Result<Vec<BleDevice>> {
    let adapter = get_adapter(ble).await?;
    // Use an empty ScanFilter and filter in software: some OS stacks omit the
    // 128-bit NUS UUID from primary advertising packets (putting it in scan
    // responses) or hide already-bonded Jades when filtered by service UUID.
    adapter
        .start_scan(ScanFilter::default())
        .await
        .context("failed to start Bluetooth scan (is Bluetooth turned on?)")?;
    tokio::time::sleep(duration).await;
    let _ = adapter.stop_scan().await;

    let peripherals = adapter
        .peripherals()
        .await
        .context("failed to read discovered Bluetooth devices")?;
    let mut found = Vec::new();
    for peripheral in peripherals {
        let Ok(Some(props)) = peripheral.properties().await else {
            continue;
        };
        let name = props
            .local_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if !all && !may_be_jade_ble(name, &props.services) {
            continue;
        }
        if all && name.is_none() && !props.services.contains(&nus_service_uuid()) {
            continue;
        }
        let id = peripheral.id().to_string();
        let display_name = name.map(str::to_string).unwrap_or_else(|| id.clone());
        found.push(BleDevice {
            id,
            name: display_name,
            rssi: props.rssi,
        });
    }
    // Strongest signal first, then by name for stable ordering.
    found.sort_by(|a, b| {
        b.rssi
            .unwrap_or(i16::MIN)
            .cmp(&a.rssi.unwrap_or(i16::MIN))
            .then_with(|| a.name.cmp(&b.name))
    });
    Ok(found)
}

async fn find_peripheral(adapter: &Adapter, target: &str) -> Result<Peripheral> {
    let target = target.trim();
    if target.is_empty() {
        bail!("empty Bluetooth device identifier");
    }
    let lookup = |peripherals: Vec<Peripheral>| async move {
        for p in peripherals {
            if p.id().to_string() == target {
                return Some(p);
            }
            if let Ok(Some(props)) = p.properties().await {
                if props.address.to_string().eq_ignore_ascii_case(target) {
                    return Some(p);
                }
                if props
                    .local_name
                    .as_deref()
                    .is_some_and(|n| n.eq_ignore_ascii_case(target))
                {
                    return Some(p);
                }
            }
        }
        None
    };

    if let Ok(peripherals) = adapter.peripherals().await {
        if let Some(p) = lookup(peripherals).await {
            return Ok(p);
        }
    }

    // Not cached yet (e.g. direct connect without a prior scan): do a short scan.
    adapter
        .start_scan(ScanFilter::default())
        .await
        .context("failed to start Bluetooth scan (is Bluetooth turned on?)")?;
    tokio::time::sleep(DEFAULT_SCAN_DURATION).await;
    let _ = adapter.stop_scan().await;

    let peripherals = adapter
        .peripherals()
        .await
        .context("failed to list Bluetooth devices")?;
    lookup(peripherals).await.ok_or_else(|| {
        anyhow!(
            "Bluetooth Jade \"{target}\" not found (turn on Bluetooth on the Jade and scan again)"
        )
    })
}

fn find_nus_chars(peripheral: &Peripheral) -> Result<(Characteristic, Characteristic)> {
    let rx_uuid = nus_rx_uuid();
    let tx_uuid = nus_tx_uuid();
    let chars = peripheral.characteristics();
    let rx = chars
        .iter()
        .find(|c| c.uuid == rx_uuid)
        .cloned()
        .ok_or_else(|| anyhow!("Bluetooth device does not expose the Jade RX characteristic"))?;
    let tx = chars
        .iter()
        .find(|c| c.uuid == tx_uuid)
        .cloned()
        .ok_or_else(|| anyhow!("Bluetooth device does not expose the Jade TX characteristic"))?;
    Ok((rx, tx))
}

struct WriteRequest {
    data: Vec<u8>,
    done: mpsc::SyncSender<io::Result<()>>,
}

/// Synchronous `Read + Write` byte stream backed by a BLE GATT NUS connection.
pub struct BleTransport {
    rx_packets: Receiver<io::Result<Vec<u8>>>,
    rx_pending: VecDeque<u8>,
    tx_writes: Option<async_mpsc::UnboundedSender<WriteRequest>>,
    shutdown: Option<oneshot::Sender<()>>,
}

/// Connect to the BLE Jade identified by `device_id` (peripheral id, MAC
/// address, or advertised name), discover NUS characteristics, and subscribe
/// to incoming replies.
pub fn open_ble(device_id: &str) -> Result<BleTransport> {
    let ble = runtime()?;
    ble.rt.block_on(open_ble_async(ble, device_id))
}

async fn open_ble_async(ble: &BleRuntime, device_id: &str) -> Result<BleTransport> {
    let adapter = get_adapter(ble).await?;
    let peripheral = find_peripheral(&adapter, device_id).await?;
    let peripheral_id = peripheral.id();

    tokio::time::timeout(BLE_CONNECT_TIMEOUT, async {
        if !peripheral.is_connected().await.unwrap_or(false) {
            peripheral
                .connect()
                .await
                .with_context(|| {
                    format!(
                        "failed to connect to Bluetooth Jade \"{device_id}\" \
                         (if this is the first time, pair the Jade in your system Bluetooth settings)"
                    )
                })?;
        }
        peripheral
            .discover_services()
            .await
            .context("failed to discover Bluetooth GATT services on the Jade")?;
        Ok::<(), anyhow::Error>(())
    })
    .await
    .map_err(|_| {
        anyhow!(
            "timed out connecting to Bluetooth Jade \"{device_id}\" \
             (check for a 6-digit pairing prompt on your computer and Jade)"
        )
    })??;

    let (rx_char, tx_char) = match find_nus_chars(&peripheral) {
        Ok(pair) => pair,
        Err(e) => {
            let _ = peripheral.disconnect().await;
            return Err(e);
        }
    };

    // Prefer WriteWithResponse for backpressure; fall back only if the
    // characteristic does not advertise WRITE.
    let write_type = if rx_char.properties.contains(CharPropFlags::WRITE) {
        WriteType::WithResponse
    } else {
        WriteType::WithoutResponse
    };

    // Open the notification stream BEFORE subscribing so no initial bytes are missed.
    let mut notifications = peripheral
        .notifications()
        .await
        .context("failed to open Bluetooth notification stream")?;
    if let Err(e) = peripheral.subscribe(&tx_char).await {
        let _ = peripheral.disconnect().await;
        return Err(e).context(
            "failed to subscribe to Jade Bluetooth replies \
             (confirm the 6-digit pairing code or pair the Jade in system Bluetooth settings)",
        );
    }

    let mut events = adapter.events().await.ok();
    let (rx_tx, rx_rx) = mpsc::channel::<io::Result<Vec<u8>>>();
    let (write_tx, mut write_rx) = async_mpsc::unbounded_channel::<WriteRequest>();
    let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();

    let tx_uuid = tx_char.uuid;
    let p_write = peripheral.clone();
    let rx_char_write = rx_char.clone();

    // Writer task: chunks payloads to ATT-safe size and writes sequentially.
    ble.rt.spawn(async move {
        while let Some(req) = write_rx.recv().await {
            let mut outcome = Ok(());
            for chunk in chunk_payload(&req.data, DEFAULT_BLE_CHUNK_SIZE) {
                if let Err(e) = p_write.write(&rx_char_write, chunk, write_type).await {
                    outcome = Err(io::Error::new(
                        ErrorKind::BrokenPipe,
                        format!("Bluetooth write to the Jade failed: {e}"),
                    ));
                    break;
                }
            }
            let _ = req.done.send(outcome);
        }
    });

    // Reader & lifecycle task: forwards TX notifications and cleans up on drop/disconnect.
    let p_life = peripheral.clone();
    let tx_char_life = tx_char.clone();
    let reader_task = ble.rt.spawn(async move {
        let mut notif_fut = notifications.next();
        loop {
            match events.as_mut() {
                Some(ev_stream) => {
                    let ev_fut = ev_stream.next();
                    match futures::future::select(notif_fut, ev_fut).await {
                        futures::future::Either::Left((item, _)) => {
                            match item {
                                Some(notif) if notif.uuid == tx_uuid => {
                                    if !notif.value.is_empty()
                                        && rx_tx.send(Ok(notif.value)).is_err()
                                    {
                                        break;
                                    }
                                }
                                Some(_) => {}
                                None => break,
                            }
                            notif_fut = notifications.next();
                        }
                        futures::future::Either::Right((ev, pending_notif)) => {
                            if let Some(CentralEvent::DeviceDisconnected(id)) = ev {
                                if id == peripheral_id {
                                    break;
                                }
                            }
                            notif_fut = pending_notif;
                        }
                    }
                }
                None => match notif_fut.await {
                    Some(notif) if notif.uuid == tx_uuid => {
                        if !notif.value.is_empty() && rx_tx.send(Ok(notif.value)).is_err() {
                            break;
                        }
                        notif_fut = notifications.next();
                    }
                    Some(_) => {
                        notif_fut = notifications.next();
                    }
                    None => break,
                },
            }
        }
        // Dropping `rx_tx` signals EOF to `BleTransport::read`.
    });
    ble.rt.spawn(async move {
        let _ = shutdown_rx.await;
        reader_task.abort();
        let _ = p_life.unsubscribe(&tx_char_life).await;
        let _ = p_life.disconnect().await;
    });

    Ok(BleTransport {
        rx_packets: rx_rx,
        rx_pending: VecDeque::new(),
        tx_writes: Some(write_tx),
        shutdown: Some(shutdown_tx),
    })
}

impl Read for BleTransport {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        while self.rx_pending.is_empty() {
            match self.rx_packets.recv_timeout(READ_POLL) {
                Ok(Ok(bytes)) => self.rx_pending.extend(bytes),
                Ok(Err(e)) => return Err(e),
                Err(RecvTimeoutError::Timeout) => {
                    return Err(io::Error::new(ErrorKind::TimedOut, "Bluetooth read timed out"));
                }
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(io::Error::new(
                        ErrorKind::UnexpectedEof,
                        "the Bluetooth connection to the Jade was lost",
                    ));
                }
            }
        }
        let n = buf.len().min(self.rx_pending.len());
        for slot in &mut buf[..n] {
            *slot = self.rx_pending.pop_front().unwrap();
        }
        Ok(n)
    }
}

impl Write for BleTransport {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let tx = self.tx_writes.as_ref().ok_or_else(|| {
            io::Error::new(ErrorKind::BrokenPipe, "Bluetooth connection is closed")
        })?;
        let (done_tx, done_rx) = mpsc::sync_channel(1);
        tx.send(WriteRequest {
            data: buf.to_vec(),
            done: done_tx,
        })
        .map_err(|_| {
            io::Error::new(
                ErrorKind::BrokenPipe,
                "the Bluetooth connection to the Jade was lost",
            )
        })?;
        match done_rx.recv_timeout(BLE_WRITE_TIMEOUT) {
            Ok(Ok(())) => Ok(buf.len()),
            Ok(Err(e)) => Err(e),
            Err(RecvTimeoutError::Timeout) => Err(io::Error::new(
                ErrorKind::TimedOut,
                "timed out writing to the Bluetooth Jade",
            )),
            Err(RecvTimeoutError::Disconnected) => Err(io::Error::new(
                ErrorKind::BrokenPipe,
                "the Bluetooth connection to the Jade was lost",
            )),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Drop for BleTransport {
    fn drop(&mut self) {
        self.tx_writes.take();
        if let Some(tx) = self.shutdown.take() {
            let _ = tx.send(());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_jade_ble_advertisements() {
        let nus = nus_service_uuid();
        assert!(may_be_jade_ble(None, &[nus]));
        assert!(may_be_jade_ble(Some("Jade 123456"), &[]));
        assert!(may_be_jade_ble(Some("jade-diy"), &[]));
        assert!(!may_be_jade_ble(Some("Keyboard"), &[]));
        assert!(!may_be_jade_ble(None, &[]));
    }

    #[test]
    fn chunks_large_payloads_to_mtu_limit() {
        let data: Vec<u8> = (0..55).collect();
        let chunks: Vec<&[u8]> = chunk_payload(&data, DEFAULT_BLE_CHUNK_SIZE).collect();
        assert_eq!(chunks.len(), 3);
        assert_eq!(chunks[0].len(), 20);
        assert_eq!(chunks[1].len(), 20);
        assert_eq!(chunks[2].len(), 15);
        let reassembled: Vec<u8> = chunks.into_iter().flatten().copied().collect();
        assert_eq!(reassembled, data);
    }

    #[test]
    fn ble_transport_buffers_partial_reads_and_reports_eof() {
        let (tx, rx) = mpsc::channel();
        let mut transport = BleTransport {
            rx_packets: rx,
            rx_pending: VecDeque::new(),
            tx_writes: None,
            shutdown: None,
        };
        tx.send(Ok(b"hello world".to_vec())).unwrap();
        let mut a = [0u8; 5];
        let mut b = [0u8; 6];
        assert_eq!(transport.read(&mut a).unwrap(), 5);
        assert_eq!(&a, b"hello");
        assert_eq!(transport.read(&mut b).unwrap(), 6);
        assert_eq!(&b, b" world");
        drop(tx);
        let err = transport.read(&mut a).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::UnexpectedEof);
    }
}
