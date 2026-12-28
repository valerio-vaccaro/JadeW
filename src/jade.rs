//! Blockstream Jade client over USB serial, Bluetooth Low Energy (BLE), or
//! over TCP for an emulated Jade (the QEMU firmware build listens on port 30121).
//!
//! Protocol: CBOR RPC messages, roughly JSON-RPC shaped:
//!   request:  {"id": "1", "method": "...", "params": {...}}
//!   reply:    {"id": "1", "result": ...}  or  {"id": "1", "error": {...}}
//! Both links carry the same bytes. There is no length prefix: replies are decoded by trying to
//! parse one complete CBOR value from the accumulated byte buffer.
//! Reference: https://github.com/Blockstream/Jade/blob/master/docs/index.rst

use anyhow::{anyhow, bail, Context, Result};
use serde::Deserialize;
use serde_cbor::Value;
use std::io::{ErrorKind, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

pub const BAUD_RATE: u32 = 115_200;
/// Blockstream's blind PIN server, used when a Jade reply names no PIN URL.
pub const DEFAULT_PIN_SERVER_URL: &str = "https://jadepin.blockstream.com/get_pin";

/// Pick the clearnet PIN server URL from an `auth_user` http_request params
/// value. Falls back to [`DEFAULT_PIN_SERVER_URL`] when the Jade sends no
/// usable URL (missing/empty `urls`, onion-only entries, or a blank `url`).
fn pin_server_url(req_params: &Value) -> String {
    if let Some(Value::Array(urls)) = get(req_params, "urls") {
        for entry in urls {
            let candidate = match entry {
                // Newer Jade: "urls" is a plain list of URL strings.
                Value::Text(s) => Some(s.clone()),
                // Older Jade/docs form: a list of {"url": ..., "onion": ...}.
                other => match get(other, "url") {
                    Some(Value::Text(s)) => Some(s.clone()),
                    _ => None,
                },
            };
            if let Some(url) = candidate {
                let url = url.trim();
                // Skip Tor onion URLs (no Tor transport) and plain HTTP
                // (the PIN payload must only go over TLS). Both fall back
                // to the default HTTPS PIN server.
                let is_local_http = url.starts_with("http://localhost")
                    || url.starts_with("http://127.0.0.1");
                if !url.is_empty()
                    && !url.contains(".onion")
                    && (url.starts_with("https://") || is_local_http)
                {
                    return url.to_string();
                }
            }
        }
    }
    DEFAULT_PIN_SERVER_URL.to_string()
}

/// Convert a JSON value (a PIN server reply) into the CBOR value Jade expects.
fn json_to_cbor(v: &serde_json::Value) -> Value {
    match v {
        serde_json::Value::Null => Value::Null,
        serde_json::Value::Bool(b) => Value::Bool(*b),
        serde_json::Value::Number(n) => match n.as_i64() {
            Some(i) => Value::Integer(i as i128),
            None => Value::Float(n.as_f64().unwrap_or(0.0)),
        },
        serde_json::Value::String(s) => Value::Text(s.clone()),
        serde_json::Value::Array(a) => Value::Array(a.iter().map(json_to_cbor).collect()),
        serde_json::Value::Object(o) => Value::Map(
            o.iter()
                .map(|(k, val)| (Value::Text(k.clone()), json_to_cbor(val)))
                .collect(),
        ),
    }
}

/// Build the `pin` call params from a PIN server reply body.
///
/// The reference Jade client parses the reply as JSON and forwards that
/// object to Jade unchanged, so `{"data": "<opaque>"}` stays
/// `{"data": "<opaque>"}`. Forwarding the raw JSON text inside another
/// "data" field is what made Jade answer "data field invalid".
/// Plain-text replies are wrapped as `{"data": "<text>"}` as a fallback.
fn pin_params_from_response(body: &str) -> Value {
    let body = body.trim();
    if let Ok(json) = serde_json::from_str::<serde_json::Value>(body) {
        match json {
            serde_json::Value::Object(_) => return json_to_cbor(&json),
            serde_json::Value::String(s) => {
                return text_map(vec![("data", Value::Text(s))]);
            }
            _ => {}
        }
    }
    text_map(vec![("data", Value::Text(body.to_string()))])
}
/// Jade can wait a long time for the user to type the PIN / confirm a tx.
const REPLY_TIMEOUT: Duration = Duration::from_secs(180);
/// During the initial connection handshake (the first `get_version_info`
/// exchange): if the Jade sends no reply within this time, abort the
/// connection instead of hanging until [`REPLY_TIMEOUT`].
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// Device names with this prefix are TCP addresses.
pub const TCP_PREFIX: &str = "tcp:";
/// Device names with this prefix are Bluetooth Low Energy peripheral IDs.
pub const BLE_PREFIX: &str = "ble:";
/// TCP port the Jade QEMU emulator listens on.
pub const DEFAULT_TCP_PORT: u16 = 30121;
pub const DEFAULT_TCP_ADDRESS: &str = "localhost:30121";
/// How long one read blocks before the reply deadline is checked again.
pub(crate) const READ_POLL: Duration = Duration::from_millis(200);

/// Bluetooth Low Energy (Nordic UART Service) UUIDs exposed by Blockstream Jade.
pub const JADE_BLE_SERVICE_UUID: &str = "6e400001-b5a3-f393-e0a9-e50e24dcca9e";
/// Host-to-Jade write characteristic (NUS RX).
pub const JADE_BLE_RX_CHAR_UUID: &str = "6e400002-b5a3-f393-e0a9-e50e24dcca9e";
/// Jade-to-Host indicate/notify characteristic (NUS TX).
pub const JADE_BLE_TX_CHAR_UUID: &str = "6e400003-b5a3-f393-e0a9-e50e24dcca9e";

/// Where to find a Jade.
pub enum Device {
    /// A serial port name, `tcp:host:port` for an emulated Jade, or `ble:<id>`
    /// for a Bluetooth Jade.
    Name(String),
    /// A USB byte link that is already open. Android gives apps no serial port,
    /// so there the app drives the USB chip and passes the bytes through a socket.
    #[cfg(unix)]
    Stream(std::os::unix::net::UnixStream),
    /// A Bluetooth byte link that is already open (used by Android BLE GATT).
    #[cfg(unix)]
    BleStream(std::os::unix::net::UnixStream),
}

impl std::fmt::Display for Device {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Device::Name(name) => f.write_str(name),
            #[cfg(unix)]
            Device::Stream(_) => f.write_str("the USB Jade"),
            #[cfg(unix)]
            Device::BleStream(_) => f.write_str("the Bluetooth Jade"),
        }
    }
}

/// Byte link to a Jade: a serial port or a socket.
trait Transport: Read + Write + Send {}
impl<T: Read + Write + Send + ?Sized> Transport for T {}

/// Normalise a user-typed TCP address to `host:port`. The `tcp:` prefix
/// is optional and a missing port means [`DEFAULT_TCP_PORT`]. IPv6
/// addresses need brackets, as in `[::1]:30121`.
pub fn parse_tcp_address(input: &str) -> Result<String> {
    let text = input.trim();
    let text = text.strip_prefix(TCP_PREFIX).unwrap_or(text).trim();
    // Only look for the port after the closing bracket of an IPv6 host.
    let host_end = text.rfind(']').map(|i| i + 1).unwrap_or(0);
    let (host, port) = match text[host_end..].find(':') {
        Some(i) => {
            let (host, port) = text.split_at(host_end + i);
            let port = port[1..]
                .parse::<u16>()
                .ok()
                .filter(|p| *p != 0)
                .ok_or_else(|| anyhow!("invalid TCP port in \"{text}\" (use host:port)"))?;
            (host, port)
        }
        None => (text, DEFAULT_TCP_PORT),
    };
    if host.is_empty() || host.contains(|c: char| c.is_whitespace() || c == '/') {
        bail!("invalid TCP address \"{text}\" (use host:port)");
    }
    Ok(format!("{host}:{port}"))
}

/// True when a `host:port` address stays on this computer.
pub fn is_loopback_address(address: &str) -> bool {
    let host = address.rsplit_once(':').map(|(h, _)| h).unwrap_or(address);
    let host = host.trim_start_matches('[').trim_end_matches(']');
    host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<std::net::IpAddr>()
            .map(|ip| ip.is_loopback())
            .unwrap_or(false)
}

/// Socket link. A read of 0 bytes means the peer closed it, so report that
/// as an error instead of waiting for the reply timeout.
struct SocketLink<T>(T, &'static str);

impl<T: Read> Read for SocketLink<T> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self.0.read(buf)? {
            0 if !buf.is_empty() => Err(std::io::Error::new(
                ErrorKind::UnexpectedEof,
                self.1,
            )),
            n => Ok(n),
        }
    }
}

impl<T: Write> Write for SocketLink<T> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.write(buf)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.0.flush()
    }
}

fn open_tcp(address: &str) -> Result<SocketLink<TcpStream>> {
    let address = parse_tcp_address(address)?;
    let mut last_error = None;
    // "localhost" can resolve to both ::1 and 127.0.0.1: try each one.
    for addr in address
        .to_socket_addrs()
        .with_context(|| format!("cannot resolve {address}"))?
    {
        match TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT) {
            Ok(stream) => {
                stream.set_nodelay(true).ok();
                stream.set_read_timeout(Some(READ_POLL))?;
                stream.set_write_timeout(Some(CONNECT_TIMEOUT))?;
                return Ok(SocketLink(stream, "the Jade closed the TCP connection"));
            }
            Err(e) => last_error = Some(e),
        }
    }
    match last_error {
        Some(e) => Err(e).with_context(|| {
            format!("failed to connect to {address} (is the Jade emulator running?)")
        }),
        None => bail!("{address} resolved to no address"),
    }
}

#[cfg(feature = "serial")]
fn open_serial(port_name: &str) -> Result<Box<dyn serialport::SerialPort>> {
    let port = serialport::new(port_name, BAUD_RATE)
        .timeout(READ_POLL)
        .data_bits(serialport::DataBits::Eight)
        .stop_bits(serialport::StopBits::One)
        .parity(serialport::Parity::None)
        .flow_control(serialport::FlowControl::None)
        .open()
        .with_context(|| format!("failed to open serial port {port_name}"))?;
    let _ = port.clear(serialport::ClearBuffer::All);
    Ok(port)
}

/// USB vendor and product ids of Jade devices, as in Blockstream's `jadepy`.
/// They belong to the USB chip, so other boards with that chip match too.
pub const JADE_USB_IDS: [(u16, u16); 6] = [
    (0x10c4, 0xea60),
    (0x1a86, 0x55d4),
    (0x0403, 0x6001),
    (0x1a86, 0x7523),
    (0x303a, 0x4001),
    (0x303a, 0x1001),
];

#[cfg(feature = "serial")]
fn may_be_jade(port: &serialport::SerialPortType) -> bool {
    matches!(port, serialport::SerialPortType::UsbPort(usb) if JADE_USB_IDS.contains(&(usb.vid, usb.pid)))
}

/// Serial ports that may be a Jade, or with `all` every serial port.
#[cfg(feature = "serial")]
pub fn available_ports(all: bool) -> Vec<String> {
    serialport::available_ports()
        .unwrap_or_default()
        .into_iter()
        .filter(|p| all || may_be_jade(&p.port_type))
        .map(|p| p.port_name)
        .collect()
}

fn text_map(pairs: Vec<(&str, Value)>) -> Value {
    Value::Map(
        pairs
            .into_iter()
            .map(|(k, v)| (Value::Text(k.to_string()), v))
            .collect(),
    )
}

fn version_text(info: &serde_json::Value, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|k| {
        info.get(*k)
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    })
}

fn version_uint(info: &serde_json::Value, keys: &[&str]) -> Option<u64> {
    keys.iter()
        .find_map(|k| info.get(*k).and_then(|v| v.as_u64()))
}

fn version_bool(info: &serde_json::Value, keys: &[&str]) -> Option<bool> {
    keys.iter().find_map(|k| match info.get(*k) {
        Some(serde_json::Value::Bool(b)) => Some(*b),
        Some(serde_json::Value::Number(n)) => n.as_i64().map(|i| i != 0),
        Some(serde_json::Value::String(s)) => match s.trim().to_ascii_lowercase().as_str() {
            "true" | "1" | "yes" => Some(true),
            "false" | "0" | "no" => Some(false),
            _ => None,
        },
        _ => None,
    })
}

/// Device facts parsed from a `get_version_info` reply. Keys and
/// meanings follow the Jade firmware (`versioninfo.c`): `JADE_CONFIG`
/// is "BLE" when the build has a radio and "NORADIO" otherwise;
/// `BATTERY_STATUS` is a charge level from 0 (empty) to 5 (full),
/// derived from the measured battery voltage.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct JadeDeviceInfo {
    pub firmware: Option<String>,
    pub board: Option<String>,
    pub config: Option<String>,
    pub bluetooth: Option<bool>,
    pub battery_level: Option<u64>,
    pub battery_mv: Option<u64>,
    pub charging: Option<bool>,
}

impl JadeDeviceInfo {
    pub fn from_version_info(info: &serde_json::Value) -> Self {
        let config = version_text(info, &["JADE_CONFIG", "CONFIG"]);
        let bluetooth = config
            .as_ref()
            .map(|c| c.eq_ignore_ascii_case("BLE"))
            .or_else(|| version_bool(info, &["BLUETOOTH", "HAS_BLUETOOTH", "BLE"]));
        Self {
            firmware: version_text(info, &["JADE_VERSION", "VERSION", "FIRMWARE_VERSION"]),
            board: version_text(info, &["BOARD_TYPE", "BOARD", "BOARDTYPE"]),
            config,
            bluetooth,
            battery_level: version_uint(info, &["BATTERY_STATUS", "BATTERY_LEVEL"]),
            battery_mv: version_uint(info, &["BATTERY_MILLIVOLTS", "BATTERY_MV"]),
            charging: version_bool(info, &["BATTERY_CHARGING", "CHARGING"]),
        }
    }
}

fn state_from_version_info(version_info: &serde_json::Value) -> String {
    version_info
        .get("JADE_STATE")
        .and_then(|v| v.as_str())
        .unwrap_or("?")
        .to_string()
}

fn get<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    match value {
        Value::Map(m) => m.get(&Value::Text(key.to_string())),
        _ => None,
    }
}

/// Remove and return the first complete CBOR value in `buf`, or `None`
/// when more bytes are needed.
fn take_message(buf: &mut Vec<u8>) -> Option<Value> {
    if buf.is_empty() {
        return None;
    }
    let mut de = serde_cbor::Deserializer::from_slice(buf);
    let value = Value::deserialize(&mut de).ok()?;
    let used = de.byte_offset();
    buf.drain(..used);
    Some(value)
}

pub struct JadeClient {
    port: Box<dyn Transport>,
    /// Bytes received after the last decoded message.
    rx_buf: Vec<u8>,
    next_id: u64,
    pub version_info: serde_json::Value,
    reply_timeout: Duration,
}

impl JadeClient {
    /// Open `device` and run the `get_version_info` handshake. `device` is
    /// a serial port name, `ble:<id>` for a Bluetooth Jade, or `tcp:host:port`
    /// for an emulated Jade.
    pub fn connect(device: &str) -> Result<Self> {
        let transport: Box<dyn Transport> = if let Some(address) = device.strip_prefix(TCP_PREFIX) {
            Box::new(open_tcp(address)?)
        } else if let Some(ble_id) = device.strip_prefix(BLE_PREFIX) {
            #[cfg(feature = "ble")]
            {
                Box::new(crate::ble::open_ble(ble_id)?)
            }
            #[cfg(not(feature = "ble"))]
            {
                let _ = ble_id;
                bail!("this build cannot open the Bluetooth device {device}");
            }
        } else {
            #[cfg(feature = "serial")]
            {
                Box::new(open_serial(device)?)
            }
            #[cfg(not(feature = "serial"))]
            {
                bail!("this build cannot open the serial port {device}");
            }
        };
        Self::handshake(transport)
    }

    /// Like [`JadeClient::connect`], for any kind of device.
    pub fn open(device: Device) -> Result<Self> {
        match device {
            Device::Name(name) => Self::connect(&name),
            #[cfg(unix)]
            Device::Stream(stream) => {
                stream.set_read_timeout(Some(READ_POLL))?;
                stream.set_write_timeout(Some(CONNECT_TIMEOUT))?;
                Self::handshake(Box::new(SocketLink(stream, "the USB connection to the Jade was lost")))
            }
            #[cfg(unix)]
            Device::BleStream(stream) => {
                stream.set_read_timeout(Some(READ_POLL))?;
                stream.set_write_timeout(Some(CONNECT_TIMEOUT))?;
                Self::handshake(Box::new(SocketLink(stream, "the Bluetooth connection to the Jade was lost")))
            }
        }
    }

    fn handshake(port: Box<dyn Transport>) -> Result<Self> {
        let mut client = Self {
            port,
            rx_buf: Vec::new(),
            next_id: 1,
            version_info: serde_json::Value::Null,
            // Only the connection handshake is time-boxed: no reply
            // within CONNECT_TIMEOUT aborts the connection.
            reply_timeout: CONNECT_TIMEOUT,
        };
        let info = client.call("get_version_info", None)?;
        client.version_info = cbor_to_json(&info);
        client.reply_timeout = REPLY_TIMEOUT;
        Ok(client)
    }

    pub fn jade_state(&self) -> String {
        state_from_version_info(&self.version_info)
    }

    /// Device facts (firmware, board, Bluetooth config, battery) from
    /// the most recently fetched version info.
    pub fn device_info(&self) -> JadeDeviceInfo {
        JadeDeviceInfo::from_version_info(&self.version_info)
    }

    /// Re-fetch `get_version_info` and refresh the cached state. The
    /// version info from connect time predates the unlock, so without
    /// this `jade_state()` keeps reporting the locked state forever.
    pub fn refresh_state(&mut self) -> Result<String> {
        let info = self.call("get_version_info", None)?;
        self.version_info = cbor_to_json(&info);
        Ok(self.jade_state())
    }

    /// One RPC round-trip. Returns the `result` value.
    pub fn call(&mut self, method: &str, params: Option<Value>) -> Result<Value> {
        let id = self.next_id.to_string();
        self.next_id += 1;

        let mut pairs = vec![
            ("id", Value::Text(id.clone())),
            ("method", Value::Text(method.to_string())),
        ];
        if let Some(p) = params {
            pairs.push(("params", p));
        }
        let bytes = serde_cbor::to_vec(&text_map(pairs))?;
        self.port.write_all(&bytes).context("writing to the Jade failed")?;
        self.port.flush().ok();

        let reply = self.read_reply(&id)?;
        if let Some(err) = get(&reply, "error") {
            bail!("Jade error calling {method}: {}", cbor_to_json(err));
        }
        match get(&reply, "result") {
            Some(r) => Ok(r.clone()),
            None => bail!("Jade reply to {method} has no result: {}", cbor_to_json(&reply)),
        }
    }

    fn read_reply(&mut self, expected_id: &str) -> Result<Value> {
        let deadline = Instant::now() + self.reply_timeout;
        let mut chunk = [0u8; 1024];
        loop {
            // Decode every complete CBOR value received so far. One read
            // can hold several messages, so keep what follows each one.
            while let Some(message) = take_message(&mut self.rx_buf) {
                match get(&message, "id") {
                    // Out-of-order reply, e.g. to a call that timed out.
                    Some(Value::Text(got)) if got != expected_id => {}
                    // Debug firmware sends log lines between replies.
                    None if get(&message, "log").is_some() => {}
                    _ => return Ok(message),
                }
            }
            if Instant::now() > deadline {
                bail!(
                    "timed out waiting for Jade reply after {}s (check the device screen)",
                    self.reply_timeout.as_secs()
                );
            }
            match self.port.read(&mut chunk) {
                Ok(0) => {}
                Ok(n) => self.rx_buf.extend_from_slice(&chunk[..n]),
                // A socket read timeout is WouldBlock on Unix.
                Err(e)
                    if matches!(
                        e.kind(),
                        ErrorKind::TimedOut | ErrorKind::WouldBlock | ErrorKind::Interrupted
                    ) => {}
                Err(e) => return Err(e).context("reading from the Jade failed"),
            }
        }
    }

    /// Unlock the Jade. If the device asks for the blind PIN server dance,
    /// forward the opaque payload to the PIN server and pass its reply back
    /// via the `pin` method. PIN entry itself happens on the Jade screen.
    pub fn auth_user(&mut self, network: &str) -> Result<()> {
        let epoch = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let params = text_map(vec![
            ("network", Value::Text(network.to_string())),
            ("epoch", Value::Integer(epoch as i128)),
        ]);
        let mut result = self.call("auth_user", Some(params))?;
        // Usually `true`. Otherwise an http_request to the blind PIN server.
        for _ in 0..4 {
            match result {
                Value::Bool(true) => {
                    // Refresh the cached version info so the reported
                    // state is the unlocked one, not the pre-auth one.
                    self.refresh_state()?;
                    return Ok(());
                }
                Value::Bool(false) => bail!("Jade authentication failed (wrong PIN?)"),
                ref other => {
                    let http = get(other, "http_request")
                        .ok_or_else(|| anyhow!("unexpected auth_user reply: {}", cbor_to_json(other)))?;
                    let on_reply = get(http, "on-reply")
                        .and_then(|v| match v {
                            Value::Text(s) => Some(s.clone()),
                            _ => None,
                        })
                        .unwrap_or_else(|| "pin".to_string());
                    let req_params = get(http, "params")
                        .ok_or_else(|| anyhow!("http_request without params"))?;
                    // No PIN URL from the Jade means the default server.
                    let url = pin_server_url(req_params);
                    let data = get(req_params, "data").cloned().unwrap_or(Value::Null);
                    let data_json = cbor_to_json(&data);

                    let resp = ureq::post(&url)
                        .set("Accept", "application/json")
                        .send_json(data_json)
                        .map_err(|e| anyhow!("PIN server request to {url} failed: {e}"))?;
                    let reply_text = resp
                        .into_string()
                        .context("reading PIN server reply")?;

                    // Forward the parsed JSON object to Jade, as the
                    // reference client does. Never wrap raw JSON in "data".
                    let pin_params = pin_params_from_response(&reply_text);
                    if get(&pin_params, "data").is_none() {
                        // Do not log the reply itself: even opaque PIN
                        // payloads do not belong in logs or error text.
                        bail!(
                            "PIN server at {url} returned no 'data' field ({} bytes). \
                             Check that this is a Jade PIN server.",
                            reply_text.len()
                        );
                    }
                    result = self.call(&on_reply, Some(pin_params))?;
                }
            }
        }
        bail!("too many PIN server round-trips")
    }

    pub fn get_xpub(&mut self, network: &str, path: &[u32]) -> Result<String> {
        let params = text_map(vec![
            ("network", Value::Text(network.to_string())),
            (
                "path",
                Value::Array(path.iter().map(|&p| Value::Integer(p as i128)).collect()),
            ),
        ]);
        match self.call("get_xpub", Some(params))? {
            Value::Text(xpub) => Ok(xpub),
            other => bail!("unexpected get_xpub reply: {}", cbor_to_json(&other)),
        }
    }

    /// Single-sig address shown/confirmed on the Jade screen.
    pub fn get_receive_address(
        &mut self,
        network: &str,
        variant: &str,
        path: &[u32],
    ) -> Result<String> {
        let params = text_map(vec![
            ("network", Value::Text(network.to_string())),
            ("variant", Value::Text(variant.to_string())),
            (
                "path",
                Value::Array(path.iter().map(|&p| Value::Integer(p as i128)).collect()),
            ),
        ]);
        match self.call("get_receive_address", Some(params))? {
            Value::Text(addr) => Ok(addr),
            other => bail!("unexpected get_receive_address reply: {}", cbor_to_json(&other)),
        }
    }

    /// Register a one-key descriptor wallet, which the user confirms on the
    /// Jade. The Jade answers at once if it already has the same record.
    /// Needs firmware with miniscript support (1.0.30 or later).
    pub fn register_descriptor(
        &mut self,
        network: &str,
        name: &str,
        template: &str,
        key: &str,
    ) -> Result<()> {
        let params = text_map(vec![
            ("network", Value::Text(network.to_string())),
            ("descriptor_name", Value::Text(name.to_string())),
            ("descriptor", Value::Text(template.to_string())),
            ("datavalues", text_map(vec![("@0", Value::Text(key.to_string()))])),
        ]);
        match self.call("register_descriptor", Some(params))? {
            Value::Bool(true) => Ok(()),
            other => bail!("unexpected register_descriptor reply: {}", cbor_to_json(&other)),
        }
    }

    /// Receive address of a registered descriptor, confirmed on the Jade screen.
    pub fn get_descriptor_address(&mut self, network: &str, name: &str, index: u32) -> Result<String> {
        let params = text_map(vec![
            ("network", Value::Text(network.to_string())),
            ("descriptor_name", Value::Text(name.to_string())),
            ("branch", Value::Integer(0)),
            ("pointer", Value::Integer(index as i128)),
        ]);
        match self.call("get_receive_address", Some(params))? {
            Value::Text(addr) => Ok(addr),
            other => bail!("unexpected get_receive_address reply: {}", cbor_to_json(&other)),
        }
    }

    /// Sign a PSBT (raw bytes in, raw signed PSBT bytes out).
    /// Handles replies fragmented via seqnum/seqlen + get_extended_data.
    pub fn sign_psbt(&mut self, network: &str, psbt_bytes: &[u8]) -> Result<Vec<u8>> {
        let id = self.next_id.to_string();
        let params = text_map(vec![
            ("network", Value::Text(network.to_string())),
            ("psbt", Value::Bytes(psbt_bytes.to_vec())),
        ]);
        // Custom first round-trip: we need seqnum/seqlen from the raw reply.
        let mut pairs = vec![
            ("id", Value::Text(id.clone())),
            ("method", Value::Text("sign_psbt".to_string())),
            ("params", params),
        ];
        let bytes = serde_cbor::to_vec(&text_map(std::mem::take(&mut pairs)))?;
        self.next_id += 1;
        self.port.write_all(&bytes).context("writing to the Jade failed")?;
        self.port.flush().ok();
        let reply = self.read_reply(&id)?;
        if let Some(err) = get(&reply, "error") {
            bail!("Jade error calling sign_psbt: {}", cbor_to_json(err));
        }
        let first = match get(&reply, "result") {
            Some(Value::Bytes(b)) => b.clone(),
            Some(other) => bail!("unexpected sign_psbt reply: {}", cbor_to_json(other)),
            None => bail!("sign_psbt reply has no result"),
        };
        let seqlen = match get(&reply, "seqlen") {
            Some(Value::Integer(n)) => *n as u64,
            _ => 1,
        };
        let mut signed = first;
        let mut seqnum: u64 = match get(&reply, "seqnum") {
            Some(Value::Integer(n)) => *n as u64,
            _ => 1,
        };
        while seqnum < seqlen {
            seqnum += 1;
            let ext_params = text_map(vec![
                ("origid", Value::Text(id.clone())),
                ("orig", Value::Text("sign_psbt".to_string())),
                ("seqnum", Value::Integer(seqnum as i128)),
                ("seqlen", Value::Integer(seqlen as i128)),
            ]);
            match self.call("get_extended_data", Some(ext_params))? {
                Value::Bytes(b) => signed.extend_from_slice(&b),
                other => bail!("unexpected get_extended_data reply: {}", cbor_to_json(&other)),
            }
        }
        Ok(signed)
    }
}

fn cbor_to_json(v: &Value) -> serde_json::Value {
    match v {
        Value::Null => serde_json::Value::Null,
        Value::Bool(b) => serde_json::Value::Bool(*b),
        Value::Integer(i) => serde_json::json!(*i as i64),
        Value::Float(f) => serde_json::json!(f),
        Value::Bytes(b) => serde_json::Value::String(hex_encode(b)),
        Value::Text(s) => serde_json::Value::String(s.clone()),
        Value::Array(a) => {
            serde_json::Value::Array(a.iter().map(cbor_to_json).collect())
        }
        Value::Map(m) => {
            let mut obj = serde_json::Map::new();
            for (k, val) in m {
                let key = match k {
                    Value::Text(s) => s.clone(),
                    other => cbor_to_json(other).to_string(),
                };
                obj.insert(key, cbor_to_json(val));
            }
            serde_json::Value::Object(obj)
        }
        Value::Tag(_, inner) => cbor_to_json(inner),
        _ => serde_json::Value::Null,
    }
}

fn hex_encode(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "serial")]
    #[test]
    fn only_jade_usb_ids_are_listed() {
        use serialport::{SerialPortType, UsbPortInfo};
        let usb = |vid, pid| {
            SerialPortType::UsbPort(UsbPortInfo { vid, pid, serial_number: None, manufacturer: None, product: None })
        };
        assert!(may_be_jade(&usb(0x10c4, 0xea60)));
        assert!(may_be_jade(&usb(0x1a86, 0x55d4)));
        assert!(!may_be_jade(&usb(0x1a86, 0xea60)), "ids count as a pair");
        assert!(!may_be_jade(&usb(0x2341, 0x0043)), "an Arduino");
        assert!(!may_be_jade(&SerialPortType::PciPort));
        assert!(!may_be_jade(&SerialPortType::Unknown));
    }

    #[test]
    fn cbor_request_roundtrip() {
        let req = text_map(vec![
            ("id", Value::Text("1".into())),
            ("method", Value::Text("get_xpub".into())),
            (
                "params",
                text_map(vec![("path", Value::Array(vec![Value::Integer(42)]))]),
            ),
        ]);
        let bytes = serde_cbor::to_vec(&req).unwrap();
        let mut de = serde_cbor::Deserializer::from_slice(&bytes);
        let back = Value::deserialize(&mut de).unwrap();
        assert_eq!(get(&back, "method"), Some(&Value::Text("get_xpub".into())));
    }

    #[test]
    fn pin_url_falls_back_to_default() {
        // No "urls" at all.
        let params = text_map(vec![("data", Value::Text("x".into()))]);
        assert_eq!(pin_server_url(&params), DEFAULT_PIN_SERVER_URL);
        // Empty "urls" list.
        let params = text_map(vec![("urls", Value::Array(vec![]))]);
        assert_eq!(pin_server_url(&params), DEFAULT_PIN_SERVER_URL);
        // Only an onion entry, no clearnet "url".
        let params = text_map(vec![(
            "urls",
            Value::Array(vec![text_map(vec![(
                "onion",
                Value::Text("http://example.onion/get_pin".into()),
            )])]),
        )]);
        assert_eq!(pin_server_url(&params), DEFAULT_PIN_SERVER_URL);
        // Empty "url" string.
        let params = text_map(vec![(
            "urls",
            Value::Array(vec![text_map(vec![("url", Value::Text("  ".into()))])]),
        )]);
        assert_eq!(pin_server_url(&params), DEFAULT_PIN_SERVER_URL);
    }

    #[test]
    fn pin_params_from_json_object_reply() {
        // The PIN server answers with JSON like {"data": "<opaque>"}.
        // Jade expects those params as-is: {"data": "<opaque>"}.
        // Wrapping the whole JSON text in "data" makes Jade reject it
        // with "data field invalid".
        let params = pin_params_from_response(r#"{"data":"abc123"}"#);
        assert_eq!(
            get(&params, "data"),
            Some(&Value::Text("abc123".to_string()))
        );
    }

    #[test]
    fn pin_params_from_plain_text_reply() {
        let params = pin_params_from_response("abc123");
        assert_eq!(
            get(&params, "data"),
            Some(&Value::Text("abc123".to_string()))
        );
        let params = pin_params_from_response("\"abc123\"");
        assert_eq!(
            get(&params, "data"),
            Some(&Value::Text("abc123".to_string()))
        );
    }

    #[test]
    fn pin_url_skips_onion_string_urls() {
        let params = text_map(vec![(
            "urls",
            Value::Array(vec![
                Value::Text("http://example.onion/get_pin".into()),
                Value::Text("https://example.com/get_pin".into()),
            ]),
        )]);
        assert_eq!(pin_server_url(&params), "https://example.com/get_pin");
        let onion_only = text_map(vec![(
            "urls",
            Value::Array(vec![Value::Text("http://example.onion/get_pin".into())]),
        )]);
        assert_eq!(pin_server_url(&onion_only), DEFAULT_PIN_SERVER_URL);
    }

    #[test]
    fn jade_state_comes_from_version_info() {
        // The pre-auth info reports the locked state; the refreshed
        // info after unlock must report the new one.
        let locked = serde_json::json!({"JADE_STATE": "LOCKED"});
        assert_eq!(state_from_version_info(&locked), "LOCKED");
        let unlocked = serde_json::json!({"JADE_STATE": "READY"});
        assert_eq!(state_from_version_info(&unlocked), "READY");
        assert_eq!(state_from_version_info(&serde_json::Value::Null), "?");
        assert_eq!(state_from_version_info(&serde_json::json!({})), "?");
    }

    #[test]
    fn device_info_parses_real_reply_shape() {
        // Shape of a real reply (Jade firmware 1.0.x).
        let info = serde_json::json!({
            "JADE_VERSION": "1.0.32-24-g5a6bff1",
            "JADE_CONFIG": "BLE",
            "BOARD_TYPE": "M5STICKCPLUS2",
            "BATTERY_STATUS": 5,
            "BATTERY_MILLIVOLTS": 4105,
            "BATTERY_CHARGING": true,
            "JADE_STATE": "LOCKED",
        });
        let d = JadeDeviceInfo::from_version_info(&info);
        assert_eq!(d.firmware.as_deref(), Some("1.0.32-24-g5a6bff1"));
        assert_eq!(d.board.as_deref(), Some("M5STICKCPLUS2"));
        assert_eq!(d.config.as_deref(), Some("BLE"));
        assert_eq!(d.bluetooth, Some(true));
        assert_eq!(d.battery_level, Some(5));
        assert_eq!(d.battery_mv, Some(4105));
        assert_eq!(d.charging, Some(true));

        let noradio = serde_json::json!({"JADE_CONFIG": "NORADIO", "BATTERY_STATUS": 3});
        let d = JadeDeviceInfo::from_version_info(&noradio);
        assert_eq!(d.bluetooth, Some(false));
        assert_eq!(d.battery_level, Some(3));
        assert_eq!(d.firmware, None);
        assert_eq!(d.charging, None);

        let empty = JadeDeviceInfo::from_version_info(&serde_json::Value::Null);
        assert_eq!(empty, JadeDeviceInfo::default());
    }

    #[test]
    fn connect_handshake_timeout_is_ten_seconds() {
        assert_eq!(CONNECT_TIMEOUT, Duration::from_secs(10));
    }

    #[test]
    fn pin_url_rejects_plain_http() {
        let params = text_map(vec![(
            "urls",
            Value::Array(vec![Value::Text("http://example.com/get_pin".into())]),
        )]);
        assert_eq!(pin_server_url(&params), DEFAULT_PIN_SERVER_URL);
    }

    #[test]
    fn pin_url_uses_url_from_jade_when_present() {
        let params = text_map(vec![(
            "urls",
            Value::Array(vec![text_map(vec![
                ("url", Value::Text("https://example.com/get_pin".into())),
                ("onion", Value::Text("http://example.onion/get_pin".into())),
            ])]),
        )]);
        assert_eq!(pin_server_url(&params), "https://example.com/get_pin");
    }

    #[test]
    fn incomplete_cbor_fails_to_decode() {
        // Truncated CBOR must not decode: the read loop relies on this to
        // wait for more serial bytes.
        let req = text_map(vec![("id", Value::Text("hello-world".into()))]);
        let bytes = serde_cbor::to_vec(&req).unwrap();
        let truncated = &bytes[..bytes.len() - 3];
        let mut de = serde_cbor::Deserializer::from_slice(truncated);
        assert!(Value::deserialize(&mut de).is_err());
    }

    #[test]
    fn tcp_addresses_are_normalised() {
        let ok = |s: &str| parse_tcp_address(s).unwrap();
        assert_eq!(ok("localhost:30121"), "localhost:30121");
        assert_eq!(ok(" tcp:127.0.0.1:4000 "), "127.0.0.1:4000");
        assert_eq!(ok("jade.lan"), "jade.lan:30121");
        assert_eq!(ok("[::1]"), "[::1]:30121");
        assert_eq!(ok("[::1]:5000"), "[::1]:5000");
        for bad in ["", "tcp:", ":30121", "host:", "host:0", "host:99999", "::1", "http://host:1"] {
            assert!(parse_tcp_address(bad).is_err(), "{bad:?} must be rejected");
        }
    }

    #[test]
    fn loopback_addresses_are_recognised() {
        for a in ["localhost:30121", "127.0.0.1:30121", "[::1]:30121"] {
            assert!(is_loopback_address(a), "{a}");
        }
        for a in ["192.168.1.5:30121", "localhost.example.com:30121"] {
            assert!(!is_loopback_address(a), "{a}");
        }
    }

    /// Fake emulator: answers one request with `reply(id)`, sent in two
    /// parts, then closes the socket.
    fn fake_jade(reply: fn(Value) -> Vec<Value>) -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let device = format!("{TCP_PREFIX}{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let mut buf = Vec::new();
            let mut chunk = [0u8; 256];
            let request = loop {
                let n = sock.read(&mut chunk).unwrap();
                buf.extend_from_slice(&chunk[..n]);
                if let Some(v) = take_message(&mut buf) {
                    break v;
                }
            };
            let id = get(&request, "id").unwrap().clone();
            let bytes: Vec<u8> = reply(id)
                .iter()
                .flat_map(|v| serde_cbor::to_vec(v).unwrap())
                .collect();
            let (a, b) = bytes.split_at(bytes.len() / 2);
            sock.write_all(a).unwrap();
            // Longer than READ_POLL, so the client sees a read timeout.
            std::thread::sleep(READ_POLL + Duration::from_millis(100));
            sock.write_all(b).unwrap();
        });
        device
    }

    #[test]
    fn connects_over_tcp_and_skips_other_messages() {
        let device = fake_jade(|id| {
            vec![
                text_map(vec![("log", Value::Bytes(b"I (12) boot".to_vec()))]),
                text_map(vec![("id", Value::Text("stale".into())), ("result", Value::Null)]),
                text_map(vec![
                    ("id", id),
                    ("result", text_map(vec![("JADE_STATE", Value::Text("READY".into()))])),
                ]),
            ]
        });
        let mut client = JadeClient::connect(&device).unwrap();
        assert_eq!(client.jade_state(), "READY");
        // The fake closed the socket: fail at once, not after the timeout.
        let start = Instant::now();
        assert!(client.refresh_state().is_err());
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    #[cfg(unix)]
    #[test]
    fn talks_over_an_open_stream() {
        let (ours, mut theirs) = std::os::unix::net::UnixStream::pair().unwrap();
        let jade = std::thread::spawn(move || {
            let (mut buf, mut chunk) = (Vec::new(), [0u8; 256]);
            let request = loop {
                let n = theirs.read(&mut chunk).unwrap();
                buf.extend_from_slice(&chunk[..n]);
                if let Some(request) = take_message(&mut buf) {
                    break request;
                }
            };
            let state = text_map(vec![("JADE_STATE", Value::Text("LOCKED".into()))]);
            let reply = text_map(vec![("id", get(&request, "id").unwrap().clone()), ("result", state)]);
            theirs.write_all(&serde_cbor::to_vec(&reply).unwrap()).unwrap();
        });
        let mut client = JadeClient::open(Device::Stream(ours)).unwrap();
        assert_eq!(client.jade_state(), "LOCKED");
        jade.join().unwrap();
        // The cable is out: fail at once, not after the timeout.
        let start = Instant::now();
        assert!(client.refresh_state().is_err());
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    #[cfg(unix)]
    #[test]
    fn talks_over_a_ble_stream() {
        let (ours, mut theirs) = std::os::unix::net::UnixStream::pair().unwrap();
        let jade = std::thread::spawn(move || {
            let (mut buf, mut chunk) = (Vec::new(), [0u8; 256]);
            let request = loop {
                let n = theirs.read(&mut chunk).unwrap();
                buf.extend_from_slice(&chunk[..n]);
                if let Some(request) = take_message(&mut buf) {
                    break request;
                }
            };
            let state = text_map(vec![("JADE_STATE", Value::Text("READY".into()))]);
            let reply = text_map(vec![("id", get(&request, "id").unwrap().clone()), ("result", state)]);
            // Send in 20-byte BLE-sized chunks, then read the next request and drop.
            let encoded = serde_cbor::to_vec(&reply).unwrap();
            for part in encoded.chunks(20) {
                theirs.write_all(part).unwrap();
            }
            let _ = theirs.read(&mut chunk);
        });
        let device = Device::BleStream(ours);
        assert_eq!(device.to_string(), "the Bluetooth Jade");
        let mut client = JadeClient::open(device).unwrap();
        assert_eq!(client.jade_state(), "READY");
        let err = client.refresh_state().unwrap_err();
        jade.join().unwrap();
        assert!(format!("{err:#}").contains("Bluetooth connection"), "{err:#}");
    }

    #[test]
    fn tcp_connection_refused_is_reported() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        drop(listener);
        let err = JadeClient::connect(&format!("tcp:{address}")).err().unwrap();
        assert!(format!("{err:#}").contains("emulator running"), "{err:#}");
    }
}
