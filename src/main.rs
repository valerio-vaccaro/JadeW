// No console window next to the app on Windows.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use jade_wallet::ble::{self, BleDevice};
use jade_wallet::demo;
use jade_wallet::jade::{self, Device};

use eframe::egui::{self, Align, Color32, Layout, RichText, Rounding, Stroke, Vec2};
use std::collections::HashSet;
use std::sync::mpsc::{Receiver, Sender};
use std::time::Duration;
use bdk_wallet::bitcoin::OutPoint;
use egui_phosphor::regular as icon;
use jade_wallet::saved::SavedWallet;
use jade_wallet::timelock::{release_text, unix_now, CoinStatus, LockMode, Timelock};
use jade_wallet::mempush;
use jade_wallet::server::Backend;
use jade_wallet::wallet::{format_btc, format_unix_time, parse_btc_amount, wallet_path_string, AddrKind, Coin, CoinChoice, Net, WalletSpec};
use jade_wallet::worker::{spawn_worker, timelock_text, Command, Event};

// ---------- theme ----------

const JADE: Color32 = Color32::from_rgb(0, 199, 148);
const JADE_DIM: Color32 = Color32::from_rgb(0, 140, 105);
const BG: Color32 = Color32::from_rgb(13, 18, 16);
const PANEL: Color32 = Color32::from_rgb(22, 29, 26);
const CARD: Color32 = Color32::from_rgb(28, 38, 34);
const MUTED: Color32 = Color32::from_rgb(150, 165, 158);
const AMBER: Color32 = Color32::from_rgb(230, 170, 60);
const RED: Color32 = Color32::from_rgb(235, 100, 90);
const WHITE: Color32 = Color32::from_rgb(235, 242, 239);

fn setup_style(ctx: &egui::Context) {
    // Phosphor icon font, so buttons use real icons instead of glyph boxes.
    let mut fonts = egui::FontDefinitions::default();
    egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);
    ctx.set_fonts(fonts);
    let mut style = (*ctx.style()).clone();
    style.visuals.dark_mode = true;
    style.visuals.panel_fill = BG;
    style.visuals.window_fill = PANEL;
    style.visuals.extreme_bg_color = Color32::from_rgb(9, 12, 11);
    style.visuals.faint_bg_color = CARD;
    style.visuals.widgets.noninteractive.bg_fill = CARD;
    style.visuals.widgets.noninteractive.rounding = Rounding::same(8.0);
    style.visuals.widgets.inactive.bg_fill = Color32::from_rgb(38, 50, 45);
    style.visuals.widgets.inactive.rounding = Rounding::same(8.0);
    style.visuals.widgets.hovered.bg_fill = Color32::from_rgb(48, 64, 57);
    style.visuals.widgets.hovered.rounding = Rounding::same(8.0);
    style.visuals.widgets.active.bg_fill = JADE_DIM;
    style.visuals.widgets.active.rounding = Rounding::same(8.0);
    style.visuals.selection.bg_fill = JADE_DIM;
    style.visuals.selection.stroke = Stroke::new(1.0_f32, JADE);
    style.spacing.item_spacing = Vec2::new(8.0, 8.0);
    style.spacing.button_padding = Vec2::new(12.0, 6.0);
    style.spacing.window_margin = egui::Margin::same(12.0);
    ctx.set_style(style);
}

/// App version, from Cargo.toml.
const VERSION: &str = concat!("v", env!("CARGO_PKG_VERSION"));
/// Research/testing disclaimer shown in the interface.
const RESEARCH_NOTICE: &str = "Use this app only for research and testing. We are not responsible for any funds lost or locked.";

fn warning_banner(ui: &mut egui::Ui, title: &str, body: &str) {
    let inner_width = (ui.available_width() - 28.0).max(0.0);
    egui::Frame::none()
        .fill(AMBER.gamma_multiply(0.14))
        .rounding(Rounding::same(12.0))
        .inner_margin(egui::Margin::same(12.0))
        .stroke(Stroke::new(1.0_f32, AMBER.gamma_multiply(0.65)))
        .show(ui, |ui| {
            if inner_width.is_finite() {
                ui.set_min_width(inner_width);
            }
            ui.label(RichText::new(format!("{} {title}", icon::WARNING)).strong().color(AMBER).size(13.0));
            ui.add_space(2.0);
            ui.label(RichText::new(body).color(WHITE).size(12.5));
        });
    ui.add_space(10.0);
}

fn card(ui: &mut egui::Ui, title: &str, body: impl FnOnce(&mut egui::Ui)) {
    // Stretch over the full width the parent offers, at any window size,
    // instead of shrinking to the widest line inside the card.
    let inner_width = (ui.available_width() - 28.0).max(0.0);
    egui::Frame::none()
        .fill(CARD)
        .rounding(Rounding::same(12.0))
        .inner_margin(egui::Margin::same(14.0))
        .show(ui, |ui| {
            if inner_width.is_finite() {
                ui.set_min_width(inner_width);
            }
            if !title.is_empty() {
                ui.label(RichText::new(title).strong().color(MUTED).size(12.0));
                ui.add_space(6.0);
            }
            body(ui);
        });
    ui.add_space(10.0);
}

fn pill(ui: &mut egui::Ui, text: &str, color: Color32) {
    egui::Frame::none()
        .fill(color.gamma_multiply(0.25))
        .rounding(Rounding::same(20.0))
        .inner_margin(egui::Margin::symmetric(10.0, 3.0))
        .stroke(Stroke::new(1.0_f32, color))
        .show(ui, |ui| {
            ui.label(RichText::new(text).color(color).size(12.0).strong());
        });
}

/// One option of a pill-button group. Returns true when clicked.
fn choice_pill(ui: &mut egui::Ui, enabled: bool, selected: bool, text: &str) -> bool {
    let (color, fill) = if selected {
        (Color32::from_rgb(4, 24, 18), JADE)
    } else {
        (WHITE, Color32::from_rgb(38, 50, 45))
    };
    let btn = egui::Button::new(RichText::new(text).strong().color(color))
        .fill(fill)
        .rounding(Rounding::same(16.0));
    ui.add_enabled(enabled, btn).clicked()
}

fn primary_button(text: &str) -> egui::Button<'static> {
    egui::Button::new(RichText::new(text.to_string()).color(Color32::from_rgb(4, 24, 18)).strong())
        .fill(JADE)
        .rounding(Rounding::same(8.0))
}

/// Encode `addr` as a QR code texture (nearest-neighbour filtering so
/// the modules stay crisp), for display next to the receive address.
fn qr_texture(ctx: &egui::Context, addr: &str) -> Option<egui::TextureHandle> {
    let code = qrcode::QrCode::with_error_correction_level(addr.as_bytes(), qrcode::EcLevel::M).ok()?;
    let img = code
        .render::<image::Luma<u8>>()
        .module_dimensions(10, 10)
        .quiet_zone(true)
        .build();
    let (w, h) = (img.width() as usize, img.height() as usize);
    let pixels: Vec<Color32> = img
        .pixels()
        .map(|p| {
            let v = p.0[0];
            Color32::from_rgb(v, v, v)
        })
        .collect();
    let mut image = egui::ColorImage::new([w, h], Color32::WHITE);
    image.pixels = pixels;
    Some(ctx.load_texture("receive-address-qr", image, egui::TextureOptions::NEAREST))
}

fn short_txid(txid: &str) -> String {
    if txid.len() > 20 {
        format!("{}…{}", &txid[..10], &txid[txid.len() - 8..])
    } else {
        txid.to_string()
    }
}

/// The default URL per backend and network, by their `index`.
fn default_server_urls() -> [[String; 4]; 2] {
    Backend::ALL.map(|backend| Net::ALL.map(|net| backend.default_url(net).to_string()))
}

// ---------- animation helpers ----------

/// Seconds since an arbitrary origin, from egui's clock.
fn now(ctx: &egui::Context) -> f64 {
    ctx.input(|i| i.time)
}

/// A dot that pulses while busy/connecting and breathes slowly when connected.
fn animated_dot(ui: &mut egui::Ui, color: Color32, active: bool, busy: bool) {
    let t = now(ui.ctx());
    let (speed, amp) = if busy { (6.0, 0.45) } else { (1.6, 0.22) };
    let pulse = if active || busy {
        0.5 + 0.5 * (t * speed).sin() as f32
    } else {
        0.0
    };
    let radius = 5.0 + amp * 6.0 * pulse;
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(18.0), egui::Sense::hover());
    let painter = ui.painter_at(rect);
    if active || busy {
        painter.circle_filled(rect.center(), radius + 4.0, color.gamma_multiply(0.18 + 0.25 * pulse));
    }
    painter.circle_filled(rect.center(), radius, color);
    if active || busy {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(50));
    }
}

/// Rotating Jade gem logo drawn in the header.
fn animated_logo(ui: &mut egui::Ui) {
    let t = now(ui.ctx()) as f32;
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(30.0), egui::Sense::hover());
    let painter = ui.painter_at(rect);
    let c = rect.center();
    // Slow breathing scale plus a gentle rocking rotation.
    let scale = 1.0 + 0.06 * (t * 1.8).sin();
    let ang = 0.18 * (t * 0.9).sin();
    let (s, co) = (ang.sin(), ang.cos());
    let rot = |x: f32, y: f32| egui::Pos2::new(c.x + (x * co - y * s) * scale, c.y + (x * s + y * co) * scale);
    let diamond = vec![rot(0.0, -11.0), rot(8.0, 0.0), rot(0.0, 11.0), rot(-8.0, 0.0)];
    painter.add(egui::Shape::convex_polygon(diamond, JADE.gamma_multiply(0.30), Stroke::new(1.5_f32, JADE)));
    let inner = vec![rot(0.0, -5.5), rot(4.0, 0.0), rot(0.0, 5.5), rot(-4.0, 0.0)];
    painter.add(egui::Shape::convex_polygon(inner, JADE, Stroke::NONE));
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(50));
}

/// Indeterminate shimmering progress bar for busy work.
fn animated_progress(ui: &mut egui::Ui) {
    let t = now(ui.ctx()) as f32;
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 5.0), egui::Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, Rounding::same(3.0), Color32::from_rgb(38, 50, 45));
    let frac = 0.35;
    let cycle = (t * 0.7).fract();
    let x0 = rect.left() + (cycle * (1.0 + frac) - frac) * rect.width();
    let bar = egui::Rect::from_min_size(
        egui::Pos2::new(x0.max(rect.left()), rect.top()),
        Vec2::new((frac * rect.width()).min(rect.right() - x0.max(rect.left())), rect.height()),
    );
    if bar.width() > 0.0 {
        painter.rect_filled(bar, Rounding::same(3.0), JADE);
    }
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(30));
}

// ---------- app ----------

/// How the Jade is reached: USB serial, Bluetooth LE, or an emulator on TCP.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Link {
    Serial,
    Ble,
    Tcp,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Overview,
    Receive,
    Send,
    Coins,
    Transactions,
}

struct App {
    cmd_tx: Option<Sender<Command>>,
    ev_rx: Receiver<Event>,
    worker: Option<std::thread::JoinHandle<()>>,
    shutting_down: bool,
    ports: Vec<String>,
    /// Also list serial ports that do not look like a Jade.
    all_ports: bool,
    selected_port: String,
    ble_devices: Vec<BleDevice>,
    selected_ble: String,
    /// Also list BLE peripherals that do not look like a Jade.
    all_ble: bool,
    ble_scanning: bool,
    ble_scan_rx: Option<Receiver<Result<Vec<BleDevice>, String>>>,
    link: Link,
    tcp_address: String,
    net: Net,
    addr_kind: AddrKind,
    subaccount: u32,
    /// Server form: the chosen backend, and a URL per backend and network.
    backend: Backend,
    server_urls: [[String; 4]; 2],
    /// The server that the open wallet uses.
    open_server: String,
    tab: Tab,
    tab_switch_time: f64,
    show_log: bool,
    busy: bool,
    syncing: bool,
    force_quit_armed_until: f64,
    /// A Jade is attached to the open wallet.
    connected: bool,
    /// The open wallet. Without a Jade it is watch-only.
    wallet: Option<WalletSpec>,
    /// The new wallet form is open.
    adding: bool,
    lock_mode: LockMode,
    lock_text: String,
    saved: Vec<SavedWallet>,
    save_name: String,
    /// Saved wallet whose remove button was clicked once, and until when a
    /// second click removes it.
    remove_armed: (String, f64),
    import_text: String,
    backup_path: String,
    backup_written: String,
    coins: Vec<Coin>,
    jade_state: String,
    jade_info: jade::JadeDeviceInfo,
    balance_sat: u64,
    displayed_balance: f32,
    address: String,
    address_index: u32,
    addresses: Vec<(u32, String, bool)>,
    txs: Vec<(String, i64, Option<u64>, Option<u64>, Option<u64>)>,
    address_qr: Option<egui::TextureHandle>,
    address_qr_for: String,
    outputs: Vec<(String, String)>,
    fee_sat_vb: String,
    signed_txid: String,
    signed_hex: String,
    signed_details: String,
    /// mempush.com accepted the signed transaction.
    mempush_accepted: bool,
    /// Why the signed transaction is not valid yet.
    signed_locked: Option<String>,
    /// Coin choice for the next payment.
    include_locked: bool,
    choose_coins: bool,
    chosen: HashSet<OutPoint>,
    demo: bool,
    log: Vec<String>,
}

impl App {
    fn new() -> Self {
        let (cmd_tx, ev_rx, worker) = spawn_worker();
        let ports = jade::available_ports(false);
        let selected_port = ports.first().cloned().unwrap_or_default();
        // Demo mode (for screenshots/UI preview without hardware):
        //   jade-wallet --demo [--tab=overview|receive|send|coins|transactions]
        let args: Vec<String> = std::env::args().collect();
        let demo = args.iter().any(|a| a == "--demo");
        let demo_tab = args
            .iter()
            .find_map(|a| a.strip_prefix("--tab="))
            .map(|t| match t {
                "receive" => Tab::Receive,
                "send" => Tab::Send,
                "coins" => Tab::Coins,
                "transactions" => Tab::Transactions,
                _ => Tab::Overview,
            })
            .unwrap_or(Tab::Overview);
        // Start with the emulator link selected: --tcp or --tcp=host:port
        let tcp_arg = args.iter().find_map(|a| match a.as_str() {
            "--tcp" => Some(jade::DEFAULT_TCP_ADDRESS.to_string()),
            _ => a.strip_prefix("--tcp=").map(str::to_string),
        });
        // Start with Bluetooth selected: --ble or --ble=<id-or-name>
        let ble_arg = args.iter().find_map(|a| match a.as_str() {
            "--ble" => Some(String::new()),
            _ => a.strip_prefix("--ble=").map(str::to_string),
        });
        let link = if tcp_arg.is_some() {
            Link::Tcp
        } else if ble_arg.is_some() {
            Link::Ble
        } else {
            Link::Serial
        };
        let initial_ble = ble_arg.unwrap_or_default();
        let mut app = Self {
            cmd_tx: Some(cmd_tx),
            ev_rx,
            worker: Some(worker),
            shutting_down: false,
            ports,
            all_ports: false,
            selected_port,
            ble_devices: if initial_ble.is_empty() {
                Vec::new()
            } else {
                vec![BleDevice {
                    id: initial_ble.clone(),
                    name: initial_ble.clone(),
                    rssi: None,
                }]
            },
            selected_ble: initial_ble,
            all_ble: false,
            ble_scanning: false,
            ble_scan_rx: None,
            link,
            tcp_address: tcp_arg.unwrap_or_else(|| jade::DEFAULT_TCP_ADDRESS.to_string()),
            net: Net::Mainnet,
            addr_kind: AddrKind::NativeSegwit,
            subaccount: 0,
            backend: Backend::ALL[0],
            server_urls: default_server_urls(),
            open_server: String::new(),
            tab: Tab::Overview,
            tab_switch_time: 0.0,
            show_log: true,
            busy: false,
            syncing: false,
            force_quit_armed_until: 0.0,
            connected: false,
            wallet: None,
            adding: false,
            lock_mode: LockMode::None,
            lock_text: String::new(),
            saved: Vec::new(),
            save_name: String::new(),
            remove_armed: (String::new(), 0.0),
            import_text: String::new(),
            backup_path: String::new(),
            backup_written: String::new(),
            coins: Vec::new(),
            jade_state: String::new(),
            jade_info: jade::JadeDeviceInfo::default(),
            balance_sat: 0,
            displayed_balance: 0.0,
            address: String::new(),
            address_index: 0,
            addresses: Vec::new(),
            txs: Vec::new(),
            address_qr: None,
            address_qr_for: String::new(),
            outputs: vec![(String::new(), String::new())],
            fee_sat_vb: "0.1".to_string(),
            signed_txid: String::new(),
            signed_hex: String::new(),
            signed_details: String::new(),
            mempush_accepted: false,
            signed_locked: None,
            include_locked: false,
            choose_coins: false,
            chosen: HashSet::new(),
            demo,
            log: vec![
                format!("NOTICE: {RESEARCH_NOTICE}"),
                "Ready. Open a saved wallet, or add a new one from a Jade over USB, Bluetooth, or an emulated Jade over TCP.".to_string(),
            ],
        };
        if !demo {
            app.send_cmd(Command::ListSaved);
            if app.link == Link::Ble && app.selected_ble.is_empty() {
                app.start_ble_scan();
            }
        } else {
            app.ports = vec!["/dev/ttyACM0".to_string()];
            app.selected_port = "/dev/ttyACM0".to_string();
            app.ble_devices = vec![BleDevice {
                id: "Jade 123456".to_string(),
                name: "Jade 123456".to_string(),
                rssi: Some(-52),
            }];
            app.selected_ble = "Jade 123456".to_string();
            app.log = vec!["Opening /dev/ttyACM0 on Signet …".to_string()];
            for event in demo::events() {
                app.apply(event);
            }
            app.tab = demo_tab;
            app.outputs = demo::OUTPUTS.map(|(address, amount)| (address.to_string(), amount.to_string())).to_vec();
        }
        // Demo of the new wallet form: --demo --new-wallet
        if demo && args.iter().any(|a| a == "--new-wallet") {
            app.wallet_closed();
            app.adding = true;
        }
        // Demo without an open wallet: --demo --no-wallet
        if demo && args.iter().any(|a| a == "--no-wallet") {
            app.wallet_closed();
        }
        app
    }

    /// Show `spec` as the open wallet and copy its settings to the form.
    fn wallet_opened(&mut self, spec: WalletSpec, server_url: String) {
        self.net = spec.net;
        self.addr_kind = spec.kind;
        self.subaccount = spec.account;
        self.show_server(spec.net, server_url);
        self.save_name = self
            .saved
            .iter()
            .find(|s| s.spec == spec)
            .map(|s| s.name.clone())
            .unwrap_or_else(|| spec.default_name());
        self.backup_path = format!("~/{}-backup.json", self.save_name.replace(' ', "-"));
        self.backup_written.clear();
        self.wallet = Some(spec);
        self.adding = false;
    }

    /// `url` is the server of the open wallet: also show it in the form.
    fn show_server(&mut self, net: Net, url: String) {
        if let Ok(backend) = Backend::of(&url) {
            self.backend = backend;
            self.server_urls[backend.index()][net.index()] = url.clone();
        }
        self.open_server = url;
    }

    /// Forget the open wallet and the Jade.
    fn wallet_closed(&mut self) {
        self.connected = false;
        self.wallet = None;
        self.balance_sat = 0;
        self.address.clear();
        self.addresses.clear();
        self.txs.clear();
        self.coins.clear();
        self.reset_coin_choice();
        // The next new wallet starts with the default server again.
        self.backend = Backend::ALL[0];
        self.server_urls = default_server_urls();
        self.open_server.clear();
        self.signed_txid.clear();
        self.signed_hex.clear();
        self.signed_details.clear();
        self.tab = Tab::Overview;
    }

    fn reset_coin_choice(&mut self) {
        self.include_locked = false;
        self.choose_coins = false;
        self.chosen.clear();
    }

    /// The coins that the payment in the Send tab may use.
    fn usable_coins(&self) -> impl Iterator<Item = &Coin> {
        self.coins
            .iter()
            .filter(|c| c.status.is_spendable() || self.include_locked)
            .filter(|c| !self.choose_coins || self.chosen.contains(&c.outpoint))
    }

    fn coin_choice(&self) -> CoinChoice {
        CoinChoice {
            coins: self.choose_coins.then(|| self.usable_coins().map(|c| c.outpoint).collect()),
            include_locked: self.include_locked,
        }
    }

    fn spendable_sat(&self) -> u64 {
        self.coins.iter().filter(|c| c.status.is_spendable()).map(|c| c.sat).sum()
    }

    /// Earliest estimated release among the locked coins.
    fn next_release(&self) -> Option<u64> {
        self.coins
            .iter()
            .filter_map(|c| match c.status {
                CoinStatus::Locked { estimate, .. } => Some(estimate),
                _ => None,
            })
            .min()
    }

    fn send_cmd(&self, cmd: Command) {
        if let Some(tx) = &self.cmd_tx {
            let _ = tx.send(cmd);
        }
    }

    /// Close the sync task with the app: cancel any running sync, take the
    /// command sender away (also a stop signal on its own), and let the
    /// worker thread drop the Jade port and wallet as it exits. The join
    /// runs on a detached thread so closing the window never blocks on a
    /// slow server reply; the worker stops as soon as its current
    /// network batch returns, and process exit ends anything still stuck.
    fn initiate_shutdown(&mut self) {
        if self.shutting_down {
            return;
        }
        self.shutting_down = true;
        if let Some(tx) = self.cmd_tx.take() {
            let _ = tx.send(Command::Shutdown);
            drop(tx);
        }
        if let Some(handle) = self.worker.take() {
            std::thread::spawn(move || {
                let _ = handle.join();
            });
        }
    }

    /// Device string for [`jade::JadeClient::connect`], or `None` while the
    /// chosen link has no usable port, Bluetooth device, or address.
    fn device(&self) -> Option<String> {
        match self.link {
            Link::Serial => (!self.selected_port.is_empty()).then(|| self.selected_port.clone()),
            Link::Ble => (!self.selected_ble.is_empty())
                .then(|| format!("{}{}", jade::BLE_PREFIX, self.selected_ble)),
            Link::Tcp => jade::parse_tcp_address(&self.tcp_address)
                .ok()
                .map(|a| format!("{}{a}", jade::TCP_PREFIX)),
        }
    }

    fn link_picker(&mut self, ui: &mut egui::Ui) {
        let editable = !self.connected && !self.busy;
        ui.label(RichText::new("Jade connection").color(MUTED).size(12.0));
        ui.horizontal_wrapped(|ui| {
            for (link, label) in [
                (Link::Serial, format!("{} USB", icon::USB)),
                (Link::Ble, format!("{} Bluetooth", icon::BLUETOOTH)),
                (Link::Tcp, format!("{} Emulator (TCP)", icon::NETWORK)),
            ] {
                if choice_pill(ui, editable, self.link == link, &label) {
                    let switching_to_ble = self.link != Link::Ble && link == Link::Ble;
                    self.link = link;
                    if switching_to_ble && self.ble_devices.is_empty() && !self.ble_scanning && !self.demo {
                        self.start_ble_scan();
                    }
                }
            }
        });
        ui.add_space(4.0);
        match self.link {
            Link::Serial => self.serial_picker(ui),
            Link::Ble => self.ble_picker(ui, editable),
            Link::Tcp => self.tcp_picker(ui, editable),
        }
    }

    fn start_ble_scan(&mut self) {
        if self.ble_scanning || self.demo {
            return;
        }
        self.ble_scanning = true;
        let all = self.all_ble;
        self.log.push("Scanning for Bluetooth Jades …".to_string());
        let (tx, rx) = std::sync::mpsc::channel();
        self.ble_scan_rx = Some(rx);
        std::thread::spawn(move || {
            let res = ble::scan_devices(ble::DEFAULT_SCAN_DURATION, all).map_err(|e| format!("{e:#}"));
            let _ = tx.send(res);
        });
    }

    fn ble_picker(&mut self, ui: &mut egui::Ui, editable: bool) {
        ui.label(RichText::new("Bluetooth Jade").color(MUTED).size(12.0));
        let selected_label = self
            .ble_devices
            .iter()
            .find(|d| d.id == self.selected_ble)
            .map(BleDevice::display_label)
            .unwrap_or_else(|| {
                if self.selected_ble.is_empty() {
                    "(no device)".to_string()
                } else {
                    self.selected_ble.clone()
                }
            });
        ui.horizontal(|ui| {
            ui.add_enabled_ui(editable && !self.ble_scanning, |ui| {
                egui::ComboBox::from_id_salt("ble_device")
                    .width((ui.available_width() - 48.0).max(80.0))
                    .selected_text(selected_label)
                    .show_ui(ui, |ui| {
                        for d in &self.ble_devices {
                            ui.selectable_value(&mut self.selected_ble, d.id.clone(), d.display_label());
                        }
                    });
            });
            if self.ble_scanning {
                ui.spinner();
            } else if ui
                .add_enabled(editable, egui::Button::new(icon::ARROWS_CLOCKWISE))
                .on_hover_text("Scan for Bluetooth Jades")
                .clicked()
            {
                self.start_ble_scan();
            }
        });
        if ui
            .add_enabled(editable && !self.ble_scanning, egui::Checkbox::new(&mut self.all_ble, "Show all Bluetooth devices"))
            .on_hover_text("For a Jade with a custom Bluetooth name")
            .changed()
        {
            self.start_ble_scan();
        }
        if self.ble_scanning {
            ui.label(RichText::new("Scanning for nearby Bluetooth Jades…").color(MUTED).size(12.0));
        } else if self.ble_devices.is_empty() {
            ui.label(
                RichText::new(if self.all_ble {
                    "No Bluetooth device found. Turn on Bluetooth and scan again."
                } else {
                    "No Bluetooth Jade found. Enable Bluetooth on the Jade and scan again."
                })
                .color(AMBER)
                .size(12.0),
            );
        }
        ui.label(
            RichText::new("First connection: confirm the 6-digit pairing code if prompted, or pair the Jade in your system Bluetooth settings.")
                .color(MUTED)
                .size(11.5),
        );
    }

    /// List the ports again, and keep the selected one if it is still there.
    fn refresh_ports(&mut self) {
        self.ports = jade::available_ports(self.all_ports);
        if !self.ports.contains(&self.selected_port) {
            self.selected_port = self.ports.first().cloned().unwrap_or_default();
        }
    }

    fn serial_picker(&mut self, ui: &mut egui::Ui) {
        ui.label(RichText::new("Serial port").color(MUTED).size(12.0));
        ui.horizontal(|ui| {
            egui::ComboBox::from_id_salt("port")
                .width((ui.available_width() - 48.0).max(80.0))
                .selected_text(if self.selected_port.is_empty() { "(no port)" } else { self.selected_port.as_str() })
                .show_ui(ui, |ui| {
                    for p in &self.ports {
                        ui.selectable_value(&mut self.selected_port, p.clone(), p.as_str());
                    }
                });
            if ui.button(icon::ARROWS_CLOCKWISE).on_hover_text("Refresh serial ports").clicked() {
                self.refresh_ports();
            }
        });
        if ui
            .checkbox(&mut self.all_ports, "Show all serial ports")
            .on_hover_text("For a Jade that is not recognised by its USB id")
            .changed()
        {
            self.refresh_ports();
        }
        if self.ports.is_empty() {
            ui.label(RichText::new(if self.all_ports { "No serial ports found. Plug in the Jade." } else { "No Jade found. Plug it in, turn it on and refresh." }).color(AMBER).size(12.0));
        }
    }

    fn tcp_picker(&mut self, ui: &mut egui::Ui, editable: bool) {
        ui.label(RichText::new("Emulator address (host:port)").color(MUTED).size(12.0));
        let width = ui.available_width();
        ui.add_enabled(
            editable,
            egui::TextEdit::singleline(&mut self.tcp_address)
                .hint_text(jade::DEFAULT_TCP_ADDRESS)
                .desired_width(width),
        );
        match jade::parse_tcp_address(&self.tcp_address) {
            Err(e) => {
                ui.label(RichText::new(format!("{e:#}")).color(RED).size(11.5));
            }
            Ok(address) => {
                ui.label(RichText::new("For testing only: an emulator has no secure hardware. Do not use it for real funds.").color(AMBER).size(11.5));
                if !jade::is_loopback_address(&address) {
                    ui.label(RichText::new("Not on this computer: the TCP link is not encrypted or authenticated.").color(AMBER).size(11.5));
                }
            }
        }
    }

    /// The server in the form, completed and checked.
    fn server_url(&self) -> Result<String, String> {
        self.backend
            .parse_url(&self.server_urls[self.backend.index()][self.net.index()])
            .map_err(|e| format!("{e:#}"))
    }

    fn poll_events(&mut self) {
        while let Ok(ev) = self.ev_rx.try_recv() {
            self.apply(ev);
        }
        if let Some(rx) = &self.ble_scan_rx {
            match rx.try_recv() {
                Ok(Ok(devices)) => {
                    self.ble_scanning = false;
                    self.ble_scan_rx = None;
                    let count = devices.len();
                    self.ble_devices = devices;
                    if !self.ble_devices.iter().any(|d| d.id == self.selected_ble) {
                        self.selected_ble = self.ble_devices.first().map(|d| d.id.clone()).unwrap_or_default();
                    }
                    self.log.push(if count == 0 {
                        "Bluetooth scan finished: no Jade found.".to_string()
                    } else {
                        format!("Bluetooth scan finished: found {count} device(s).")
                    });
                }
                Ok(Err(e)) => {
                    self.ble_scanning = false;
                    self.ble_scan_rx = None;
                    self.log.push(format!("ERROR: {e}"));
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.ble_scanning = false;
                    self.ble_scan_rx = None;
                }
            }
        }
        if self.log.len() > 300 {
            self.log.drain(..100);
        }
    }

    fn apply(&mut self, ev: Event) {
        match ev {
            Event::Log(s) | Event::Notice(s) => self.log.push(s),
            Event::Busy(b) => self.busy = b,
            Event::SyncState(s) => self.syncing = s,
            Event::Connected { state, info } => {
                self.connected = true;
                self.jade_state = state;
                self.jade_info = info;
            }
            Event::Opened { spec, server_url } => self.wallet_opened(spec, server_url),
            Event::ServerSet(url) => self.show_server(self.net, url),
            Event::Saved(saved) => self.saved = saved,
            Event::BackupWritten(path) => self.backup_written = path,
            Event::Imported => self.import_text.clear(),
            Event::Wallet { balance_sat, coins, address, address_index, addresses, txs } => {
                self.coins = coins;
                self.balance_sat = balance_sat;
                self.address = address;
                self.address_index = address_index;
                self.addresses = addresses;
                self.txs = txs;
            }
            Event::Signed { txid, hex, details, locked } => {
                self.signed_locked = locked;
                self.signed_txid = txid;
                self.signed_hex = hex;
                self.mempush_accepted = false;
                self.signed_details = details;
                self.log.push("Transaction signed by Jade. Review it, then broadcast.".into());
            }
            Event::MempushAccepted(txid) => {
                self.mempush_accepted = true;
                self.log.push(format!("mempush.com accepted the transaction and will push it to the network: {}", mempush::transaction_url(self.net, &txid)));
            }
            Event::Broadcasted(txid) => {
                self.reset_coin_choice();
                self.log.push(format!("Broadcasted! txid: {txid}"));
                self.signed_txid.clear();
                self.signed_hex.clear();
                self.signed_details.clear();
            }
            Event::Error(e) => self.log.push(format!("ERROR: {e}")),
        }
    }

    fn switch_tab(&mut self, ctx: &egui::Context, tab: Tab) {
        if self.tab != tab {
            self.tab = tab;
            self.tab_switch_time = now(ctx);
        }
    }

    /// 0 = just switched, 1 = settled. Used to fade and slide tab content in.
    fn tab_anim(&self, ctx: &egui::Context) -> f32 {
        let elapsed = (now(ctx) - self.tab_switch_time) as f32;
        let t = (elapsed / 0.28).clamp(0.0, 1.0);
        if t < 1.0 {
            ctx.request_repaint_after(std::time::Duration::from_millis(16));
        }
        // ease-out cubic
        1.0 - (1.0 - t).powi(3)
    }
}

// ---------- screens ----------

impl App {
    fn header(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("header")
            .frame(egui::Frame::none().fill(PANEL).inner_margin(egui::Margin::symmetric(16.0, 10.0)))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    animated_logo(ui);
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Jade Wallet").size(20.0).strong().color(WHITE));
                            ui.label(RichText::new(VERSION).size(12.0).strong().color(JADE));
                        });
                        ui.label(RichText::new("A simple Bitcoin wallet based on BDK and Jade").size(11.5).color(MUTED));
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        // Force quit: first click arms it for 3 seconds,
                        // second click exits the process immediately,
                        // without waiting for a stuck operation or sync.
                        let armed = now(ctx) < self.force_quit_armed_until;
                        let force_btn = egui::Button::new(
                            RichText::new(format!(
                                "{} {}",
                                icon::POWER,
                                if armed { "Confirm force quit" } else { "Force quit" }
                            ))
                            .strong()
                            .color(RED),
                        )
                        .fill(if armed {
                            RED.gamma_multiply(0.35)
                        } else {
                            Color32::TRANSPARENT
                        })
                        .stroke(Stroke::new(1.0_f32, RED))
                        .rounding(Rounding::same(18.0));
                        if ui
                            .add(force_btn)
                            .on_hover_text("Close Jade Wallet immediately, without waiting for the current operation. A running sync is cancelled without saving.")
                            .clicked()
                        {
                            if armed {
                                std::process::exit(0);
                            }
                            self.force_quit_armed_until = now(ctx) + 3.0;
                            ctx.request_repaint_after(Duration::from_secs(3));
                        }
                        if self.demo {
                            pill(ui, "DEMO · sample data", AMBER);
                        }
                        if self.busy {
                            pill(ui, "Working…", AMBER);
                        }
                        let (text, color) = if self.connected {
                            (format!("Connected · {}", self.net.display()), JADE)
                        } else if self.wallet.is_some() {
                            (format!("Watch-only · {}", self.net.display()), AMBER)
                        } else {
                            ("Disconnected".to_string(), RED)
                        };
                        pill(ui, &text, color);
                        animated_dot(ui, color, self.connected, self.busy);
                        if self.busy {
                            ui.spinner();
                        }
                    });
                });
                if self.busy {
                    ui.add_space(6.0);
                    animated_progress(ui);
                }
            });
    }

    /// Left column: choose a wallet.
    fn sidebar(&mut self, ctx: &egui::Context) {
        egui::SidePanel::left("sidebar")
            .resizable(false)
            .exact_width(302.0)
            .frame(egui::Frame::none().fill(PANEL).inner_margin(egui::Margin::same(14.0)))
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    self.saved_card(ui);
                    self.server_card(ui);
                });
            });
    }

    /// Right column: the Jade, its connection and its status.
    fn jade_panel(&mut self, ctx: &egui::Context) {
        egui::SidePanel::right("jade_panel")
            .resizable(false)
            .exact_width(290.0)
            .frame(egui::Frame::none().fill(PANEL).inner_margin(egui::Margin::same(14.0)))
            .show(ctx, |ui| {
                self.connect_bar(ui);
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    card(ui, "JADE STATUS", |ui| {
                        if !self.connected {
                            ui.label(RichText::new("Not connected").strong().color(RED));
                            ui.add_space(4.0);
                            ui.label(RichText::new("Connect it to:").strong().size(12.0));
                            for text in ["add a new wallet", "verify an address on its screen", "sign a payment"] {
                                ui.label(RichText::new(format!("{} {text}", icon::CHECK)).color(MUTED).size(12.0));
                            }
                            ui.add_space(4.0);
                            ui.label(RichText::new("Not needed to see the balance or get an address of a saved wallet.").color(MUTED).size(12.0));
                            return;
                        }
                        egui::Grid::new("jade_grid").num_columns(2).max_col_width(150.0).spacing([10.0, 5.0]).show(ui, |ui| {
                            ui.label(RichText::new("State").color(MUTED));
                            ui.label(RichText::new(&self.jade_state).strong().color(JADE));
                            ui.end_row();
                            ui.label(RichText::new("Fingerprint").color(MUTED));
                            ui.monospace(self.wallet.as_ref().map_or("", |w| w.fingerprint.as_str()));
                            ui.end_row();
                            ui.label(RichText::new("Network").color(MUTED));
                            ui.label(self.net.display());
                            ui.end_row();
                            ui.label(RichText::new("Firmware").color(MUTED));
                            match &self.jade_info.firmware {
                                Some(f) => {
                                    ui.monospace(f);
                                }
                                None => {
                                    ui.label(RichText::new("-").color(MUTED));
                                }
                            }
                            ui.end_row();
                            ui.label(RichText::new("Board").color(MUTED));
                            match &self.jade_info.board {
                                Some(b) => {
                                    ui.monospace(b);
                                }
                                None => {
                                    ui.label(RichText::new("-").color(MUTED));
                                }
                            }
                            ui.end_row();
                            ui.label(RichText::new("Bluetooth").color(MUTED));
                            match self.jade_info.bluetooth {
                                Some(true) => {
                                    ui.label(RichText::new(format!(
                                        "{} {}",
                                        icon::BLUETOOTH,
                                        self.jade_info.config.as_deref().unwrap_or("BLE")
                                    ))
                                    .color(JADE));
                                }
                                Some(false) => {
                                    ui.label(RichText::new(format!(
                                        "{} {}",
                                        icon::BLUETOOTH_SLASH,
                                        self.jade_info.config.as_deref().unwrap_or("NORADIO")
                                    ))
                                    .color(MUTED));
                                }
                                None => {
                                    ui.label(RichText::new("-").color(MUTED));
                                }
                            }
                            ui.end_row();
                            ui.label(RichText::new("Battery").color(MUTED));
                            match self.jade_info.battery_level {
                                Some(level) => {
                                    let charging = self.jade_info.charging == Some(true);
                                    let battery_icon = if charging {
                                        icon::BATTERY_CHARGING
                                    } else {
                                        match level {
                                            5 => icon::BATTERY_FULL,
                                            4 => icon::BATTERY_HIGH,
                                            3 => icon::BATTERY_MEDIUM,
                                            1 | 2 => icon::BATTERY_LOW,
                                            _ => icon::BATTERY_EMPTY,
                                        }
                                    };
                                    let mut text = format!("{} Level {}/5", battery_icon, level.min(5));
                                    if let Some(mv) = self.jade_info.battery_mv {
                                        text.push_str(&format!(" · {:.2} V", mv as f32 / 1000.0));
                                    }
                                    if charging {
                                        text.push_str(" · charging");
                                    }
                                    ui.label(RichText::new(text))
                                        .on_hover_text("Firmware battery level, 5 is full");
                                }
                                None => {
                                    ui.label(RichText::new("-").color(MUTED));
                                }
                            }
                            ui.end_row();
                        });
                        ui.add_space(6.0);
                        ui.label(RichText::new("Compare the fingerprint with your Jade and backup before trusting addresses from this app.").color(AMBER).size(11.5));
                    });
                    card(ui, "CONNECTION", |ui| self.link_picker(ui));
                });
            });
    }

    fn network_picker(&mut self, ui: &mut egui::Ui, editable: bool) {
        ui.horizontal_wrapped(|ui| {
            for net in Net::ALL {
                if choice_pill(ui, editable, self.net == net, net.display()) {
                    self.net = net;
                }
            }
        });
    }

    /// Settings of a new wallet, step by step in the central area.
    fn new_wallet_form(&mut self, ui: &mut egui::Ui) {
        let editable = !self.busy;
        let lock = self.chosen_timelock();
        ui.label(RichText::new("Add a new wallet").size(22.0).strong().color(WHITE));
        ui.label(RichText::new("Except for the server, these settings cannot change once the wallet exists. If unsure, keep the defaults.").color(MUTED));
        ui.add_space(8.0);
        warning_banner(ui, "Research & testing only", RESEARCH_NOTICE);
        card(ui, "1 · NETWORK", |ui| {
            self.network_picker(ui, editable);
            ui.label(RichText::new(if self.net.is_mainnet() {
                "Real bitcoin."
            } else {
                "Test coins without value. The Jade shows “testnet” and must allow test networks."
            }).color(MUTED).size(12.0));
        });
        card(ui, "2 · ADDRESS TYPE", |ui| self.kind_picker(ui, editable));
        card(ui, "3 · TIMELOCK (OPTIONAL)", |ui| self.timelock_picker(ui, editable, &lock));
        card(ui, "4 · CONNECT THE JADE", |ui| {
            ui.label("Choose its connection in the right panel, press Connect & unlock Jade, and enter the PIN on the Jade.");
            ui.label(RichText::new("The Jade sends its public key and the wallet opens. Then give it a name and save it.").color(MUTED).size(12.0));
        });
        card(ui, "", |ui| {
            ui.collapsing("Advanced: subaccount and server", |ui| {
                self.subaccount_picker(ui, editable, &lock);
                ui.add_space(8.0);
                self.server_picker(ui, editable);
            });
        });
    }

    fn kind_picker(&mut self, ui: &mut egui::Ui, editable: bool) {
        let timelocked = self.lock_mode != LockMode::None;
        ui.add_enabled_ui(editable && !timelocked, |ui| {
            egui::ComboBox::from_id_salt("addr_kind")
                .width(ui.available_width())
                .selected_text(if timelocked { "Timelocked SegWit (P2WSH)" } else { self.addr_kind.display() })
                .show_ui(ui, |ui| {
                    for kind in AddrKind::ALL {
                        ui.selectable_value(&mut self.addr_kind, kind, kind.display());
                    }
                });
        });
        ui.label(RichText::new(if timelocked {
            "Fixed, because the wallet has a timelock."
        } else {
            "Native SegWit suits most people. Choose another type only to match an existing wallet."
        }).color(MUTED).size(12.0));
        if self.addr_kind == AddrKind::Taproot && !timelocked {
            ui.label(RichText::new("Taproot signing needs recent Jade firmware.").color(AMBER).size(11.5));
        }
    }

    fn subaccount_picker(&mut self, ui: &mut egui::Ui, editable: bool, lock: &Result<Option<Timelock>, String>) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Subaccount (account')").color(MUTED).size(12.0));
            ui.add_enabled_ui(editable, |ui| {
                ui.add(egui::DragValue::new(&mut self.subaccount).range(0..=100).speed(1));
            });
        });
        ui.label(
            RichText::new(match lock {
                Ok(None) => format!(
                    "Path {} · Jade variant {}",
                    wallet_path_string(self.net, self.addr_kind, self.subaccount, None),
                    self.addr_kind.jade_variant()
                ),
                // Every timelock uses the same path.
                _ => format!(
                    "Path {}",
                    wallet_path_string(self.net, self.addr_kind, self.subaccount, Some(Timelock::RelativeBlocks(1)))
                ),
            })
            .color(MUTED)
            .size(11.5),
        );
    }

    fn server_picker(&mut self, ui: &mut egui::Ui, editable: bool) {
        ui.label(RichText::new("Server for sync and broadcast").color(MUTED).size(12.0));
        ui.horizontal(|ui| {
            for backend in Backend::ALL {
                if choice_pill(ui, editable, self.backend == backend, backend.display()) {
                    self.backend = backend;
                }
            }
        });
        ui.add_space(4.0);
        let default = self.backend.default_url(self.net);
        let url = self.server_url();
        let field = &mut self.server_urls[self.backend.index()][self.net.index()];
        let mut check = false;
        // The left panel is narrow: the URL gets a full row.
        ui.add_enabled(editable, egui::TextEdit::singleline(field).hint_text(default).desired_width(f32::INFINITY));
        ui.horizontal_wrapped(|ui| {
            check = ui.add_enabled(editable && url.is_ok(), egui::Button::new(format!("{} Check", icon::CHECK))).clicked();
            let reset = egui::Button::new(format!("{} Default", icon::ARROW_COUNTER_CLOCKWISE));
            if ui.add_enabled(editable && field != default, reset).on_hover_text("Reset to the default server").clicked() {
                *field = default.to_string();
            }
        });
        match url {
            Ok(url) if check => self.send_cmd(Command::CheckServer { url, net: self.net }),
            Ok(_) => {}
            Err(e) => {
                ui.label(RichText::new(e).color(RED).size(11.5));
            }
        }
    }

    fn tab_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            // Each tab takes an equal share of the full window width.
            let total = ui.available_width();
            let tab_width = ((total - 4.0 * ui.spacing().item_spacing.x) / 5.0).max(96.0);
            for (tab, label) in [
                (Tab::Overview, format!("{} Overview", icon::HOUSE)),
                (Tab::Receive, format!("{} Receive", icon::ARROW_DOWN)),
                (Tab::Send, format!("{} Send", icon::PAPER_PLANE_TILT)),
                (Tab::Coins, format!("{} Coins", icon::COINS)),
                (Tab::Transactions, format!("{} Transactions", icon::LIST_BULLETS)),
            ] {
                let selected = self.tab == tab;
                let btn = egui::Button::new(RichText::new(label.as_str()).strong().color(if selected { Color32::from_rgb(4, 24, 18) } else { MUTED }))
                    .fill(if selected { JADE } else { Color32::TRANSPARENT })
                    .rounding(Rounding::same(18.0))
                    .min_size(Vec2::new(tab_width, 30.0));
                if ui.add_enabled(self.wallet.is_some() || tab == Tab::Overview, btn).clicked() {
                    self.switch_tab(ui.ctx(), tab);
                }
            }
        });
        ui.add_space(10.0);
    }
}

impl App {
    /// What the app does and how to start, while no wallet is open.
    fn welcome(&mut self, ui: &mut egui::Ui) {
        warning_banner(ui, "Research & testing only", RESEARCH_NOTICE);
        ui.label(RichText::new("How this wallet works").size(22.0).strong().color(WHITE));
        ui.label(RichText::new("The Jade holds your keys. This app shows the wallet and prepares payments.").color(MUTED));
        ui.add_space(8.0);
        for (symbol, title, text) in [
            (icon::KEY, "The Jade keeps the keys", "Private keys never leave the Jade. This app only gets public keys, so it can see your coins but cannot spend them."),
            (icon::EYE, "The app watches the coins", "It asks an Electrum or Esplora server for your balance and transactions. A saved wallet works for this without the Jade."),
            (icon::PAPER_PLANE_TILT, "You approve on the Jade", "To pay, the app prepares the transaction, you check and sign it on the Jade, and then the app broadcasts it."),
        ] {
            card(ui, "", |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(symbol).size(28.0).color(JADE));
                    ui.add_space(6.0);
                    ui.vertical(|ui| {
                        ui.label(RichText::new(title).size(16.0).strong().color(WHITE));
                        ui.label(RichText::new(text).color(MUTED));
                    });
                });
            });
        }
        card(ui, "START HERE", |ui| {
            ui.label(if self.saved.is_empty() {
                "Add your first wallet. You need the Jade for this."
            } else {
                "Open a saved wallet in the left panel, or add a new one with the Jade."
            });
            ui.add_space(4.0);
            if ui.add_enabled(!self.busy, primary_button(&format!("{} Add new wallet", icon::PLUS))).clicked() {
                self.toggle_new_wallet();
            }
        });
    }

    /// Settings and public key of the open wallet.
    fn details_card(&mut self, ui: &mut egui::Ui) {
        let Some(spec) = self.wallet.clone() else { return };
        card(ui, "WALLET DETAILS", |ui| {
            egui::Grid::new("wallet_grid").num_columns(2).spacing([16.0, 6.0]).show(ui, |ui| {
                let mut row = |name: &str, value: RichText| {
                    ui.label(RichText::new(name).color(MUTED));
                    ui.label(value);
                    ui.end_row();
                };
                row("Network", RichText::new(spec.net.display()));
                row("Address type", RichText::new(spec.type_label()));
                let lock_color = if spec.timelock.is_some() { AMBER } else { WHITE };
                row("Timelock", RichText::new(timelock_text(&spec)).color(lock_color));
                row("Fingerprint", RichText::new(&spec.fingerprint).monospace());
                row("Path", RichText::new(wallet_path_string(spec.net, spec.kind, spec.account, spec.timelock)).monospace());
                row("Server", RichText::new(&self.open_server));
            });
            ui.add_space(6.0);
            // Stored with the wallet, so it needs no Jade.
            ui.label(RichText::new("Account xpub").color(MUTED));
            ui.monospace(RichText::new(&spec.xpub).size(11.0));
            if ui.button(format!("{} Copy xpub", icon::COPY)).clicked() {
                ui.ctx().copy_text(spec.xpub.clone());
            }
            // An unsaved wallet has this in the left panel instead.
            if self.is_saved() {
                ui.add_space(6.0);
                self.save_row(ui);
            }
        });
    }

    fn overview_tab(&mut self, ui: &mut egui::Ui) {
        let Some(spec) = self.wallet.clone() else {
            if self.adding {
                self.new_wallet_form(ui);
            } else {
                self.welcome(ui);
            }
            return;
        };
        card(ui, "BALANCE", |ui| {
            // Animated balance counter.
            self.displayed_balance = ui.ctx().animate_value_with_time(egui::Id::new("balance_anim"), self.balance_sat as f32, 0.7);
            // f32 is not exact for large amounts: end on the real balance.
            let shown = if self.displayed_balance == self.balance_sat as f32 { self.balance_sat } else { self.displayed_balance.round().max(0.0) as u64 };
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(RichText::new(format!("{} BTC", format_btc(shown))).size(32.0).strong().color(WHITE));
                    ui.label(RichText::new(format!("{} sat · {}", self.balance_sat, self.net.display())).color(MUTED));
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if self.syncing {
                        if ui.add(egui::Button::new(RichText::new(format!("{} Abort sync", icon::STOP)).color(RED))).clicked() {
                            let _ = self.send_cmd(Command::AbortSync);
                        }
                    } else if ui.add_enabled(!self.busy, primary_button(&format!("{} Sync", icon::ARROWS_CLOCKWISE))).clicked() {
                        let _ = self.send_cmd(Command::Sync);
                    }
                });
            });
            self.spendable_summary(ui);
            self.mempool_summary(ui);
            if !self.connected {
                ui.label(RichText::new("Watch-only: connect the Jade in the right panel to verify addresses and sign.").color(AMBER).size(12.0));
            }
        });
        // The recovery phrase alone cannot restore a timelocked wallet.
        if spec.timelock.is_some() {
            self.backup_card(ui);
        }
        card(ui, "LATEST ACTIVITY", |ui| {
            if self.txs.is_empty() {
                ui.label(RichText::new("No transactions yet. Sync the wallet.").color(MUTED));
            } else {
                let net = self.net;
                for (txid, net_sat, height, fee, time) in self.txs.iter().take(5) {
                    ui.horizontal(|ui| {
                        ui.monospace(short_txid(txid));
                        ui.hyperlink_to(
                            format!("{} Explorer", icon::ARROW_UP_RIGHT),
                            net.explorer_tx_url(txid),
                        )
                        .on_hover_text("Open in mempool.space explorer");
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(RichText::new(height.map(|h| format!("block {h}")).unwrap_or_else(|| "in mempool".into())).color(if height.is_some() { MUTED } else { AMBER }).size(12.0));
                            if let Some(t) = time {
                                ui.label(RichText::new(format_unix_time(*t)).color(MUTED).size(12.0));
                            }
                            if let Some(f) = fee {
                                ui.label(RichText::new(format!("fee {f} sat")).color(MUTED).size(12.0));
                            }
                            let (txt, col) = if *net_sat >= 0 { (format!("+{net_sat} sat"), JADE) } else { (format!("{net_sat} sat"), RED) };
                            ui.label(RichText::new(txt).color(col));
                        });
                    });
                }
            }
        });
        self.details_card(ui);
        if spec.timelock.is_none() {
            self.backup_card(ui);
        }
    }

    fn receive_tab(&mut self, ui: &mut egui::Ui) {
        card(ui, "RECEIVE ADDRESS", |ui| {
            if let Some(lock) = self.wallet.as_ref().and_then(|w| w.timelock) {
                ui.label(RichText::new(format!("{} Timelocked wallet: {}. Nobody can spend them earlier.", icon::LOCK_KEY, match lock {
                    Timelock::AbsoluteHeight(h) => format!("coins sent here are locked until block {h}"),
                    Timelock::AbsoluteTime(t) => format!("coins sent here are locked until {}", format_unix_time(t as u64)),
                    _ => lock.describe(),
                })).color(AMBER));
                ui.add_space(6.0);
            }
            if self.address.is_empty() {
                ui.label(RichText::new("No address yet.").color(MUTED));
            } else {
                // `self.address` is the first unused address (peeked, not
                // revealed). Show its QR code next to a reduced address
                // field; clicking the address opens it in the explorer.
                if self.address_qr_for != self.address {
                    let ctx = ui.ctx().clone();
                    if let Some(tex) = qr_texture(&ctx, &self.address) {
                        self.address_qr = Some(tex);
                        self.address_qr_for = self.address.clone();
                    }
                }
                let qr = self.address_qr.clone();
                let explorer_url = self
                    .net
                    .explorer_addr_url(&self.address);
                ui.horizontal(|ui| {
                    if let Some(tex) = qr {
                        ui.add(egui::Image::new(&tex).fit_to_exact_size(Vec2::splat(148.0)));
                        ui.add_space(10.0);
                    }
                    ui.vertical(|ui| {
                        egui::Frame::none().fill(Color32::from_rgb(18, 26, 23)).rounding(Rounding::same(10.0)).inner_margin(egui::Margin::same(12.0)).show(ui, |ui| {
                            ui.set_min_width(260.0);
                            ui.hyperlink_to(
                                RichText::new(&self.address).size(15.0).color(WHITE).monospace(),
                                explorer_url.clone(),
                            )
                            .on_hover_text("Open in mempool.space explorer");
                        });
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(format!(
                                "Derivation: {}/0/{} · {}",
                                self.wallet.as_ref().map(|w| w.path_string()).unwrap_or_default(),
                                self.address_index,
                                self.wallet.as_ref().map_or("", |w| w.type_label())
                            ))
                            .color(MUTED)
                            .size(12.0),
                        );
                        ui.label(RichText::new("First unused address. Click it to open it in the explorer.").color(MUTED).size(11.5));
                    });
                });
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button(format!("{} Copy address", icon::COPY)).clicked() {
                    ui.ctx().copy_text(self.address.clone());
                }
                if ui.add_enabled(!self.busy, egui::Button::new(format!("{} New address", icon::PLUS))).clicked() {
                    let _ = self.send_cmd(Command::NewAddress);
                }
                if ui.add_enabled(self.connected && !self.busy, primary_button(&format!("{} Verify on Jade", icon::SHIELD_CHECK))).clicked() {
                    let _ = self.send_cmd(Command::VerifyAddress { index: self.address_index });
                }
            });
            ui.label(RichText::new("Always verify on the Jade screen before sharing this address.").color(MUTED).size(12.0));
        });

        card(ui, "DERIVED ADDRESSES", |ui| {
            ui.label(
                RichText::new(format!(
                    "{} external addresses from {} · {}",
                    self.addresses.len(),
                    self.wallet.as_ref().map(|w| w.path_string()).unwrap_or_default(),
                    self.wallet.as_ref().map(|w| w.script_slug()).unwrap_or_default()
                ))
                .color(MUTED)
                .size(12.0),
            );
            ui.add_space(6.0);
            egui::ScrollArea::vertical().max_height(320.0).auto_shrink([false, false]).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("#").strong().color(MUTED).size(12.0));
                    ui.label(RichText::new("Address").strong().color(MUTED).size(12.0));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(RichText::new("Actions").strong().color(MUTED).size(12.0));
                        ui.label(RichText::new("State").strong().color(MUTED).size(12.0));
                    });
                });
                ui.separator();
                // Collect clicks first: self is borrowed by the row closures.
                let mut copy: Option<String> = None;
                let mut verify: Option<u32> = None;
                for (index, addr, revealed) in &self.addresses {
                    ui.horizontal(|ui| {
                        ui.monospace(index.to_string());
                        let short_addr = if addr.len() > 34 {
                            format!("{}…{}", &addr[..20], &addr[addr.len() - 10..])
                        } else {
                            addr.clone()
                        };
                        let addr_url = self
                            .net
                            .explorer_addr_url(addr);
                        ui.hyperlink_to(RichText::new(short_addr).size(11.0).monospace(), addr_url)
                            .on_hover_text(addr.clone());
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.add_enabled(self.connected && !self.busy, egui::Button::new(format!("{} Verify", icon::SHIELD_CHECK))).clicked() {
                                verify = Some(*index);
                            }
                            if ui.small_button(format!("{} Copy", icon::COPY)).clicked() {
                                copy = Some(addr.clone());
                            }
                            if *revealed {
                                pill(ui, "revealed", JADE);
                            } else {
                                pill(ui, "new", AMBER);
                            }
                        });
                    });
                    ui.separator();
                }
                if let Some(a) = copy {
                    ui.ctx().copy_text(a);
                }
                if let Some(i) = verify {
                    let _ = self.send_cmd(Command::VerifyAddress { index: i });
                }
            });
            ui.add_space(8.0);
            if ui.add_enabled(!self.busy, egui::Button::new(format!("{} Derive 10 more addresses", icon::PLUS_CIRCLE))).clicked() {
                let _ = self.send_cmd(Command::MoreAddresses);
            }
        });
    }

    fn send_tab(&mut self, ui: &mut egui::Ui) {
        let parsed: Vec<Option<u64>> = self
            .outputs
            .iter()
            .map(|(_, amt)| parse_btc_amount(amt))
            .collect();
        let total_sat = parsed.iter().flatten().fold(0u64, |sum, sat| sum.saturating_add(*sat));
        let available: u64 = self.usable_coins().map(|c| c.sat).sum();
        let fee_ok = self.fee_sat_vb.trim().parse::<f32>().map(|f| f >= 0.1 && f <= 1000.0).unwrap_or(false);
        let outputs_ok = !self.outputs.is_empty()
            && self
                .outputs
                .iter()
                .zip(&parsed)
                .all(|((addr, _), sat)| !addr.trim().is_empty() && sat.map(|s| s > 0).unwrap_or(false))
            && total_sat > 0
            && total_sat <= available;
        let any_output_touched = self
            .outputs
            .iter()
            .any(|(addr, amt)| !addr.trim().is_empty() || !amt.trim().is_empty());
        card(ui, "SEND BITCOIN", |ui| {
            ui.label("Outputs");
            let mut remove_idx: Option<usize> = None;
            let mut max_idx: Option<usize> = None;
            for i in 0..self.outputs.len() {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("{}.", i + 1)).color(MUTED));
                    let addr_width = (ui.available_width() - 250.0).max(120.0);
                    ui.add(
                        egui::TextEdit::singleline(&mut self.outputs[i].0)
                            .desired_width(addr_width)
                            .hint_text("To address"),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut self.outputs[i].1)
                            .desired_width(104.0)
                            .hint_text("Amount (BTC)"),
                    );
                    if ui
                        .small_button("Max")
                        .on_hover_text("Set this output to 95% of the remaining coins for this payment")
                        .clicked()
                    {
                        max_idx = Some(i);
                    }
                    if self.outputs.len() > 1
                        && ui
                            .small_button(format!("{}", icon::X))
                            .on_hover_text("Remove output")
                            .clicked()
                    {
                        remove_idx = Some(i);
                    }
                });
                ui.add_space(4.0);
            }
            if let Some(i) = remove_idx {
                if i < self.outputs.len() {
                    self.outputs.remove(i);
                }
            }
            if let Some(i) = max_idx {
                if i < self.outputs.len() {
                    let others: u64 = parsed
                        .iter()
                        .enumerate()
                        .filter(|(j, _)| *j != i)
                        .filter_map(|(_, s)| *s)
                        .sum();
                    let remaining = available.saturating_sub(others);
                    // Leave room for fees: worker/BDK will reject if too much, so use 95% as a hint.
                    self.outputs[i].1 = format_btc(remaining.saturating_mul(95) / 100);
                }
            }
            if ui.small_button(format!("{} Add output", icon::PLUS)).clicked() {
                self.outputs.push((String::new(), String::new()));
            }
            ui.add_space(8.0);
            self.coin_picker(ui, available);
            ui.add_space(8.0);
            ui.label("Fee (sat/vB)");
            ui.horizontal(|ui| {
                let field_width = (ui.available_width() - 120.0).max(80.0);
                ui.add(egui::TextEdit::singleline(&mut self.fee_sat_vb).desired_width(field_width));
                if ui.small_button("0.1").on_hover_text("Set fee to 0.1 sat/vB").clicked() {
                    self.fee_sat_vb = "0.1".to_string();
                }
                if ui.small_button("1").on_hover_text("Set fee to 1 sat/vB").clicked() {
                    self.fee_sat_vb = "1".to_string();
                }
            });
            ui.add_space(4.0);
            if total_sat > 0 {
                ui.label(RichText::new(format!("= {total_sat} sat total")).color(MUTED).size(12.0));
            }
            self.spendable_summary(ui);
            if self.wallet.as_ref().and_then(|w| w.timelock).is_some_and(|l| l.is_relative()) {
                ui.label(RichText::new("Change goes back to this wallet, where its lock starts again.").color(AMBER).size(12.0));
            }
            if any_output_touched && !outputs_ok {
                ui.label(RichText::new("Each output needs an address and an amount above 0, and the total must not exceed the coins for this payment.").color(RED).size(12.0));
            }
            if !fee_ok && !self.fee_sat_vb.trim().is_empty() {
                ui.label(RichText::new("Fee must be between 0.1 and 1000 sat/vB.").color(RED).size(12.0));
            }
            ui.add_space(8.0);
            let can_sign = self.connected && !self.busy && outputs_ok && fee_ok && self.signed_txid.is_empty();
            if ui.add_enabled(can_sign, primary_button(&format!("{} Build PSBT & sign with Jade", icon::PEN_NIB))).clicked() {
                if let Ok(fee) = self.fee_sat_vb.trim().parse::<f32>() {
                    let recipients: Vec<(String, u64)> = self
                        .outputs
                        .iter()
                        .zip(&parsed)
                        .filter_map(|((addr, _), sat)| sat.map(|sat| (addr.trim().to_string(), sat)))
                        .collect();
                    if !recipients.is_empty() {
                        let _ = self.send_cmd(Command::BuildAndSign { recipients, fee_sat_vb: fee, choice: self.coin_choice() });
                    }
                }
            }
            if !self.connected {
                ui.label(RichText::new("Watch-only: connect the Jade to sign.").color(AMBER).size(12.0));
            } else if self.busy && !self.syncing {
                ui.horizontal(|ui| { ui.spinner(); ui.label(RichText::new("Check the Jade screen and confirm…").color(AMBER)); });
            }
        });

        if !self.signed_txid.is_empty() {
            card(ui, "SIGNED — REVIEW BEFORE BROADCAST", |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Txid").color(MUTED));
                    ui.monospace(&self.signed_txid);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.small_button(format!("{} Copy", icon::COPY)).clicked() { ui.ctx().copy_text(self.signed_txid.clone()); }
                    });
                });
                if !self.signed_details.is_empty() {
                    ui.monospace(RichText::new(&self.signed_details).size(12.0));
                }
                ui.collapsing("Signed transaction (hex)", |ui| {
                    ui.monospace(RichText::new(&self.signed_hex).size(10.5));
                    if ui.small_button(format!("{} Copy hex", icon::COPY)).clicked() { ui.ctx().copy_text(self.signed_hex.clone()); }
                });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.add_enabled(!self.busy, primary_button(&format!("{} Broadcast transaction", icon::BROADCAST))).clicked() {
                        let _ = self.send_cmd(Command::Broadcast);
                    }
                    if ui
                        .add_enabled(!self.busy && !self.mempush_accepted, egui::Button::new(format!("{} Broadcast with mempush.com", icon::PAPER_PLANE_TILT)))
                        .on_hover_text(format!("Sends the signed transaction to {}", mempush::network_url(self.net)))
                        .clicked()
                    {
                        self.send_cmd(Command::BroadcastMempush);
                    }
                    let (symbol, label) = if self.mempush_accepted { (icon::CHECK, "Done") } else { (icon::TRASH, "Discard") };
                    if ui.add_enabled(!self.busy, egui::Button::new(RichText::new(format!("{symbol} {label}")).color(if self.mempush_accepted { JADE } else { RED }))).clicked() {
                        let _ = self.send_cmd(Command::DiscardSigned);
                        self.signed_txid.clear();
                        self.signed_hex.clear();
                        self.signed_details.clear();
                    }
                });
                if let Some(text) = &self.signed_locked {
                    ui.add_space(4.0);
                    ui.label(RichText::new(format!("{} {text} Your server refuses it until then. This app forgets it when you close it: copy the hex, or give it to mempush.com, which keeps trying.", icon::CLOCK)).color(AMBER).size(12.0));
                }
                if self.mempush_accepted {
                    ui.add_space(4.0);
                    ui.label(RichText::new("mempush.com has the transaction and will push it to the network. Sync later to see it here. Do not spend the same coins again before that.").color(AMBER).size(12.0));
                    ui.hyperlink_to(
                        format!("{} Follow it on mempush.com", icon::ARROW_UP_RIGHT),
                        mempush::transaction_url(self.net, &self.signed_txid),
                    );
                }
            });
        }
    }

    /// Which coins the payment spends: automatic or chosen one by one, and
    /// whether coins that are still locked count.
    fn coin_picker(&mut self, ui: &mut egui::Ui, available: u64) {
        let editable = !self.busy;
        ui.label("Coins to spend");
        ui.horizontal(|ui| {
            for (choose, label) in [(false, "Automatic"), (true, "Choose coins")] {
                if choice_pill(ui, editable, self.choose_coins == choose, label) {
                    self.choose_coins = choose;
                }
            }
        });
        if self.include_locked || self.coins.iter().any(|c| !c.status.is_spendable()) {
            ui.add_enabled(editable, egui::Checkbox::new(&mut self.include_locked, "Also spend coins that are still locked"));
            if self.include_locked {
                ui.label(RichText::new("You can sign now, but the network accepts the transaction only after the locks have passed.").color(AMBER).size(12.0));
            }
        }
        if self.choose_coins {
            if self.coins.is_empty() {
                ui.label(RichText::new("No coins. Sync the wallet after you receive some.").color(MUTED));
            }
            let (coins, chosen, include_locked) = (&self.coins, &mut self.chosen, self.include_locked);
            egui::ScrollArea::vertical().id_salt("coin_picker").max_height(180.0).auto_shrink([false, true]).show(ui, |ui| {
                for coin in coins {
                    let usable = coin.status.is_spendable() || include_locked;
                    let mut on = usable && chosen.contains(&coin.outpoint);
                    let state = match &coin.status {
                        CoinStatus::Spendable if coin.height.is_none() => "in mempool".to_string(),
                        CoinStatus::Spendable => format!("{} confirmations", coin.confirmations),
                        CoinStatus::Locked { estimate, .. } => format!("locked, release {}", release_text(*estimate, unix_now())),
                        CoinStatus::AwaitingConfirmation => "lock not started".to_string(),
                    };
                    let text = format!("{} BTC · {}:{} · {state}", format_btc(coin.sat), short_txid(&coin.outpoint.txid.to_string()), coin.outpoint.vout);
                    let changed = ui
                        .add_enabled(editable && usable, egui::Checkbox::new(&mut on, RichText::new(text).size(12.5)))
                        .on_hover_text(&coin.address)
                        .changed();
                    if changed {
                        if on {
                            chosen.insert(coin.outpoint);
                        } else {
                            chosen.remove(&coin.outpoint);
                        }
                    }
                }
            });
        }
        ui.label(RichText::new(format!("{available} sat for this payment and its fee")).color(MUTED).size(12.0));
    }

    /// Spendable and locked totals, with the next release.
    fn spendable_summary(&self, ui: &mut egui::Ui) {
        let spendable = self.spendable_sat();
        let locked: u64 = self.coins.iter().map(|c| c.sat).sum::<u64>() - spendable;
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(format!("{} Spendable now: {spendable} sat", icon::LOCK_KEY_OPEN)).color(JADE).size(12.0));
            if locked > 0 {
                ui.label(RichText::new(format!("{} Locked: {locked} sat", icon::LOCK_KEY)).color(AMBER).size(12.0));
                if let Some(at) = self.next_release() {
                    ui.label(RichText::new(format!("next release {}", release_text(at, unix_now()))).color(MUTED).size(12.0));
                }
            }
        });
    }

    /// Transactions that wait for a block. The balance includes them.
    fn mempool_summary(&self, ui: &mut egui::Ui) {
        let waiting: Vec<i64> = self.txs.iter().filter(|tx| tx.2.is_none()).map(|tx| tx.1).collect();
        if waiting.is_empty() {
            return;
        }
        ui.label(
            RichText::new(format!("{} In mempool: {} unconfirmed, {:+} sat (included in the balance)", icon::CLOCK, waiting.len(), waiting.iter().sum::<i64>()))
                .color(AMBER)
                .size(12.0),
        );
    }

    fn coins_tab(&mut self, ui: &mut egui::Ui) {
        card(ui, "COINS (UTXOS)", |ui| {
            if self.syncing {
                if ui.add(egui::Button::new(RichText::new(format!("{} Abort sync", icon::STOP)).color(RED))).clicked() {
                    self.send_cmd(Command::AbortSync);
                }
            } else if ui.add_enabled(!self.busy, egui::Button::new(format!("{} Sync", icon::ARROWS_CLOCKWISE))).clicked() {
                self.send_cmd(Command::Sync);
            }
            ui.add_space(4.0);
            if let Some(lock) = self.wallet.as_ref().and_then(|w| w.timelock) {
                ui.label(RichText::new(format!("{} Timelock: {}", icon::LOCK_KEY, lock.describe())).color(AMBER));
            }
            self.spendable_summary(ui);
            ui.separator();
            if self.coins.is_empty() {
                ui.label(RichText::new("No coins. Sync the wallet after you receive some.").color(MUTED));
                return;
            }
            let now = unix_now();
            for coin in &self.coins {
                let txid = coin.outpoint.txid.to_string();
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("{} BTC", format_btc(coin.sat))).strong().color(WHITE));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.hyperlink_to(format!("{} Explorer", icon::ARROW_UP_RIGHT), self.net.explorer_tx_url(&txid))
                            .on_hover_text("Open in mempool.space explorer");
                        if ui.small_button(format!("{} Copy", icon::COPY)).on_hover_text("Copy txid:output").clicked() {
                            ui.ctx().copy_text(coin.outpoint.to_string());
                        }
                        match &coin.status {
                            CoinStatus::Spendable => pill(ui, "spendable", JADE),
                            CoinStatus::Locked { .. } => pill(ui, "locked", AMBER),
                            CoinStatus::AwaitingConfirmation => pill(ui, "lock not started", AMBER),
                        }
                    });
                });
                ui.label(
                    RichText::new(format!(
                        "{}:{} · {} · {}",
                        short_txid(&txid),
                        coin.outpoint.vout,
                        coin.address,
                        match coin.height {
                            Some(h) => format!("block {h}, {} confirmations", coin.confirmations),
                            None => "in mempool".to_string(),
                        }
                    ))
                    .color(MUTED)
                    .size(11.5),
                );
                match &coin.status {
                    CoinStatus::Spendable => {}
                    CoinStatus::Locked { reason, estimate } => {
                        ui.label(RichText::new(format!("{} Release {} · {reason}", icon::CLOCK, release_text(*estimate, now))).color(AMBER).size(12.0));
                    }
                    CoinStatus::AwaitingConfirmation => {
                        ui.label(RichText::new(format!("{} The lock starts when this coin confirms.", icon::CLOCK)).color(AMBER).size(12.0));
                    }
                }
                ui.separator();
            }
            ui.label(RichText::new("Release times are estimates (10 minutes per block, as of the last sync). Time locks follow the chain's median time, about 1 hour behind the clock.").color(MUTED).size(11.5));
        });
    }

    /// The timelock chosen in the new wallet form.
    fn chosen_timelock(&self) -> Result<Option<Timelock>, String> {
        self.lock_mode.parse(&self.lock_text).map_err(|e| format!("{e:#}"))
    }

    fn close_wallet(&mut self) {
        self.send_cmd(Command::Disconnect);
        self.wallet_closed();
    }

    /// Open or close the new wallet form.
    fn toggle_new_wallet(&mut self) {
        self.adding = !self.adding;
        // Never start from a timelock left over from an earlier wallet.
        self.lock_mode = LockMode::None;
        self.lock_text.clear();
    }

    /// Whether the open wallet is in the saved list, under any name.
    fn is_saved(&self) -> bool {
        self.wallet.as_ref().is_some_and(|w| self.saved.iter().any(|s| s.spec == *w))
    }

    /// Name field and save button of the open wallet.
    fn save_row(&mut self, ui: &mut egui::Ui) {
        ui.label(RichText::new("Name").color(MUTED).size(12.0));
        ui.add(egui::TextEdit::singleline(&mut self.save_name).desired_width(f32::INFINITY));
        let same = self.saved.iter().any(|s| Some(&s.spec) == self.wallet.as_ref() && s.name == self.save_name.trim());
        ui.horizontal(|ui| {
            if ui.add_enabled(!self.busy && !same && !self.demo, egui::Button::new(format!("{} Save wallet", icon::FLOPPY_DISK))).clicked() {
                self.send_cmd(Command::SaveWallet { name: self.save_name.clone() });
            }
            if same {
                pill(ui, "saved", JADE);
            }
        });
    }

    /// Connect to the chosen device: with the open wallet, or to create one
    /// from the settings in the form.
    fn connect(&self, timelock: Option<Timelock>) {
        let Some(device) = self.device() else { return };
        // An open wallet keeps its server.
        let server_url = if self.wallet.is_some() { Ok(self.open_server.clone()) } else { self.server_url() };
        let Ok(server_url) = server_url else { return };
        // The Jade only accepts native SegWit scripts with a timelock.
        let kind = if timelock.is_some() { AddrKind::NativeSegwit } else { self.addr_kind };
        self.send_cmd(Command::Connect {
            device: Device::Name(device),
            net: self.net,
            server_url,
            kind,
            account: self.subaccount,
            timelock,
        });
    }

    /// Connect, disconnect or close. Stays visible below the scrolling cards.
    fn connect_bar(&mut self, ui: &mut egui::Ui) {
        egui::TopBottomPanel::bottom("connect_bar")
            .frame(egui::Frame::none().fill(PANEL).inner_margin(egui::Margin { top: 10.0, ..Default::default() }))
            .show_inside(ui, |ui| {
                if self.wallet.is_none() && !self.adding {
                    // Never create a wallet from settings that are not shown.
                    ui.label(RichText::new("Open a saved wallet or add a new one to connect the Jade.").color(MUTED).size(12.0));
                    return;
                }
                if !self.connected {
                    let lock = match &self.wallet {
                        Some(w) => Ok(w.timelock),
                        None => self.chosen_timelock(),
                    };
                    if lock.is_err() {
                        ui.label(RichText::new("Complete the timelock, or turn it off.").color(AMBER).size(11.5));
                    }
                    let server_ok = self.wallet.is_some() || self.server_url().is_ok();
                    if !server_ok {
                        ui.label(RichText::new("Correct the server under Advanced.").color(AMBER).size(11.5));
                    }
                    let can = !self.busy
                        && !(self.link == Link::Ble && self.ble_scanning)
                        && self.device().is_some()
                        && lock.is_ok()
                        && server_ok;
                    let connect_icon = if self.link == Link::Ble { icon::BLUETOOTH } else { icon::PLUG };
                    if ui.add_enabled(can, primary_button(&format!("{connect_icon} Connect & unlock Jade"))).clicked() {
                        if let Ok(timelock) = lock {
                            self.connect(timelock);
                        }
                    }
                }
                if self.connected
                    && ui
                        .add_enabled(!self.busy, egui::Button::new(RichText::new(format!("{} Disconnect", icon::SIGN_OUT)).color(RED)))
                        .on_hover_text("Also closes the wallet")
                        .clicked()
                {
                    self.close_wallet();
                }
            });
    }

    /// Timelock choice for a new wallet.
    fn timelock_picker(&mut self, ui: &mut egui::Ui, editable: bool, lock: &Result<Option<Timelock>, String>) {
        let before = self.lock_mode;
        ui.horizontal(|ui| {
            if choice_pill(ui, editable, before == LockMode::None, "Off") {
                self.lock_mode = LockMode::None;
            }
            if choice_pill(ui, editable, before.is_absolute(), "Absolute") && !before.is_absolute() {
                self.lock_mode = LockMode::AbsoluteHeight;
            }
            if choice_pill(ui, editable, before.is_relative(), "Relative") && !before.is_relative() {
                self.lock_mode = LockMode::RelativeBlocks;
            }
        });
        ui.add_space(4.0);
        let (about, units) = match self.lock_mode {
            LockMode::None => {
                ui.label(RichText::new("A normal wallet: confirmed coins can be spent at any time.").color(MUTED).size(12.0));
                return;
            }
            LockMode::AbsoluteHeight | LockMode::AbsoluteTime => (
                "All coins open at the same block or date.",
                [(LockMode::AbsoluteHeight, "Block height"), (LockMode::AbsoluteTime, "Date or epoch")],
            ),
            LockMode::RelativeBlocks | LockMode::RelativeTime => (
                "Each coin opens some time after it confirms.",
                [(LockMode::RelativeBlocks, "Blocks"), (LockMode::RelativeTime, "Duration")],
            ),
        };
        ui.label(RichText::new(about).color(MUTED).size(12.0));
        ui.add_space(4.0);
        ui.add_enabled_ui(editable, |ui| {
            ui.horizontal(|ui| {
                for (mode, label) in units {
                    ui.radio_value(&mut self.lock_mode, mode, label);
                }
            });
            if self.lock_mode != before {
                self.lock_text.clear();
            }
            ui.add(egui::TextEdit::singleline(&mut self.lock_text).hint_text(self.lock_mode.hint()).desired_width(f32::INFINITY));
        });
        match lock {
            Ok(Some(lock)) => {
                ui.label(RichText::new(format!("{} Coins: {}.", icon::LOCK_KEY, lock.describe())).color(AMBER).size(12.0));
                ui.label(RichText::new("Nobody can undo or shorten the lock of coins sent to this wallet. The Jade asks you to confirm its descriptor.").color(AMBER).size(11.5));
            }
            Err(e) if !self.lock_text.trim().is_empty() => {
                ui.label(RichText::new(e).color(RED).size(11.5));
            }
            _ => {}
        }
    }

    fn saved_card(&mut self, ui: &mut egui::Ui) {
        if self.wallet.is_some() && !self.is_saved() {
            card(ui, "OPEN WALLET · NOT SAVED", |ui| {
                ui.label(RichText::new("Save it to open it later without the Jade.").color(AMBER).size(12.0));
                self.save_row(ui);
            });
        }
        card(ui, "SAVED WALLETS", |ui| {
            if self.saved.is_empty() {
                ui.label(RichText::new("None yet. Add a new wallet, then save it.").color(MUTED).size(12.0));
            }
            let can_open = self.wallet.is_none() && !self.busy;
            let time = now(ui.ctx());
            let mut command = None;
            for saved in &self.saved {
                let open = self.wallet.as_ref() == Some(&saved.spec);
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let armed = self.remove_armed.0 == saved.name && time < self.remove_armed.1;
                        let label = if armed { "Remove?" } else { icon::TRASH };
                        if ui
                            .add_enabled(!self.busy && !self.demo, egui::Button::new(RichText::new(label).color(RED)).small())
                            .on_hover_text("Remove from this list. A timelocked wallet cannot be found again without its descriptor: back it up first.")
                            .clicked()
                        {
                            if armed {
                                command = Some(Command::RemoveSaved { name: saved.name.clone() });
                            } else {
                                self.remove_armed = (saved.name.clone(), time + 3.0);
                                ui.ctx().request_repaint_after(Duration::from_secs(3));
                            }
                        }
                        if open {
                            pill(ui, "open", JADE);
                        } else if ui.add_enabled(can_open, egui::Button::new("Open").small()).clicked() {
                            command = Some(Command::OpenSaved { name: saved.name.clone() });
                        }
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            ui.add(egui::Label::new(RichText::new(&saved.name).strong()).truncate())
                                .on_hover_text(&saved.name);
                        });
                    });
                });
                let lock_icon = if saved.spec.timelock.is_some() { icon::LOCK_KEY } else { icon::LOCK_KEY_OPEN };
                let info = format!(
                    "{} · {}\n{} {}\n{lock_icon} {}",
                    saved.spec.net.display(),
                    saved.spec.type_label(),
                    icon::FINGERPRINT,
                    saved.spec.fingerprint,
                    timelock_text(&saved.spec)
                );
                ui.label(RichText::new(info).color(MUTED).size(11.5));
            }
            ui.add_space(6.0);
            if self.wallet.is_some() {
                if ui
                    .add_enabled(!self.busy, egui::Button::new(RichText::new(format!("{} Close wallet", icon::SIGN_OUT)).color(RED)))
                    .on_hover_text("Close it to open or add another one. Also disconnects the Jade.")
                    .clicked()
                {
                    self.close_wallet();
                }
            } else {
                let label = if self.adding { format!("{} Cancel new wallet", icon::X) } else { format!("{} Add new wallet", icon::PLUS) };
                if ui.add_enabled(!self.busy, egui::Button::new(label)).clicked() {
                    self.toggle_new_wallet();
                }
            }
            ui.collapsing("Restore from a backup", |ui| {
                ui.add(
                    egui::TextEdit::multiline(&mut self.import_text)
                        .hint_text("Path of a backup file, or a descriptor")
                        .desired_rows(2)
                        .desired_width(f32::INFINITY),
                );
                ui.label(RichText::new("A backup file names its network. For a bare descriptor, pick it here.").color(MUTED).size(11.5));
                self.network_picker(ui, can_open);
                let can = !self.busy && !self.demo && !self.import_text.trim().is_empty();
                if ui.add_enabled(can, egui::Button::new(format!("{} Restore", icon::DOWNLOAD_SIMPLE))).clicked() {
                    command = Some(Command::ImportBackup { input: self.import_text.clone(), net: self.net });
                }
            });
            if let Some(cmd) = command {
                self.send_cmd(cmd);
            }
        });
    }

    /// Server of the open wallet. A new wallet has it in its form.
    fn server_card(&mut self, ui: &mut egui::Ui) {
        if self.wallet.is_none() {
            return;
        }
        card(ui, "SERVER", |ui| {
            ui.add(egui::Label::new(RichText::new(&self.open_server).size(12.0)).wrap());
            ui.collapsing("Change server", |ui| {
                self.server_picker(ui, !self.busy);
                let url = self.server_url().ok().filter(|url| *url != self.open_server);
                if ui.add_enabled(!self.busy && !self.demo && url.is_some(), egui::Button::new(format!("{} Use this server", icon::CHECK))).clicked() {
                    if let Some(url) = url {
                        self.send_cmd(Command::SetServer { url });
                    }
                }
            });
        });
    }

    fn backup_card(&mut self, ui: &mut egui::Ui) {
        let Some(spec) = self.wallet.clone() else { return };
        card(ui, "DESCRIPTOR BACKUP", |ui| {
            if spec.timelock.is_some() {
                ui.label(RichText::new("Back this up with your recovery phrase. The phrase alone is not enough: without the descriptor, the coins of a timelocked wallet cannot be found.").color(AMBER));
            } else {
                ui.label(RichText::new("Rebuilds this watch-only wallet, here or in other software. It has no private keys, but anyone who has it can see your addresses and balance.").color(MUTED).size(12.0));
            }
            let descriptor = spec.descriptor();
            ui.monospace(RichText::new(&descriptor).size(11.0));
            ui.horizontal(|ui| {
                if ui.button(format!("{} Copy descriptor", icon::COPY)).clicked() {
                    ui.ctx().copy_text(descriptor);
                }
                let can = !self.busy && !self.demo && !self.backup_path.trim().is_empty();
                if ui.add_enabled(can, primary_button(&format!("{} Save backup file", icon::FLOPPY_DISK))).clicked() {
                    self.send_cmd(Command::ExportBackup { path: self.backup_path.clone() });
                }
                ui.add(egui::TextEdit::singleline(&mut self.backup_path).desired_width(f32::INFINITY));
            });
            if !self.backup_written.is_empty() {
                ui.label(RichText::new(format!("{} Backup written to {}. Keep a copy away from this computer.", icon::CHECK, self.backup_written)).color(JADE).size(12.0));
            }
        });
    }

    fn transactions_tab(&mut self, ui: &mut egui::Ui) {
        card(ui, "TRANSACTIONS", |ui| {
            if self.syncing {
                if ui.add(egui::Button::new(RichText::new(format!("{} Abort sync", icon::STOP)).color(RED))).clicked() {
                    let _ = self.send_cmd(Command::AbortSync);
                }
            } else if ui.add_enabled(!self.busy, egui::Button::new(format!("{} Sync", icon::ARROWS_CLOCKWISE))).clicked() {
                let _ = self.send_cmd(Command::Sync);
            }
            ui.add_space(6.0);
            if self.txs.is_empty() {
                ui.label(RichText::new("No transactions yet.").color(MUTED));
                return;
            }
            self.mempool_summary(ui);
            egui::ScrollArea::vertical().max_height(420.0).auto_shrink([false, false]).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Txid").strong().color(MUTED).size(12.0));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(RichText::new("").strong().color(MUTED).size(12.0));
                        ui.label(RichText::new("Status").strong().color(MUTED).size(12.0));
                        ui.label(RichText::new("Amount").strong().color(MUTED).size(12.0));
                    });
                });
                ui.separator();
                let net = self.net;
                for (txid, net_sat, height, fee, time) in &self.txs {
                    ui.horizontal(|ui| {
                        ui.monospace(short_txid(txid));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.hyperlink_to(
                                format!("{} Explorer", icon::ARROW_UP_RIGHT),
                                net.explorer_tx_url(txid),
                            )
                            .on_hover_text("Open in mempool.space explorer");
                            if ui.small_button(format!("{} Copy", icon::COPY)).clicked() {
                                ui.ctx().copy_text(txid.clone());
                            }
                            match height {
                                Some(h) => pill(ui, &format!("block {h}"), JADE),
                                None => pill(ui, "in mempool", AMBER),
                            }
                            let (txt, col) = if *net_sat >= 0 { (format!("+{net_sat} sat"), JADE) } else { (format!("{net_sat} sat"), RED) };
                            ui.label(RichText::new(txt).color(col));
                        });
                    });
                    let mut details: Vec<String> = Vec::new();
                    if let Some(f) = fee {
                        details.push(format!("fee {f} sat"));
                    }
                    if let Some(t) = time {
                        if height.is_some() {
                            details.push(format_unix_time(*t));
                        } else {
                            details.push(format!("last seen {}", format_unix_time(*t)));
                        }
                    }
                    if !details.is_empty() {
                        ui.label(RichText::new(details.join(" · ")).color(MUTED).size(11.5));
                    }
                    ui.separator();
                }
            });
        });
    }

    fn log_panel(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::bottom("log")
            .frame(egui::Frame::none().fill(PANEL).inner_margin(egui::Margin::same(12.0)))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Log").strong().color(MUTED));
                    if ui.small_button(if self.show_log { "Hide" } else { "Show" }).clicked() {
                        self.show_log = !self.show_log;
                    }
                    if ui.small_button("Clear").clicked() {
                        self.log.clear();
                    }
                    if self.busy {
                        ui.spinner();
                        ui.label(RichText::new("Working — check the Jade screen").color(AMBER).size(12.0));
                    }
                });
                if self.show_log {
                    egui::ScrollArea::vertical().max_height(130.0).auto_shrink([false, false]).stick_to_bottom(true).show(ui, |ui| {
                        for line in &self.log {
                            let color = if line.starts_with("ERROR") { RED } else { MUTED };
                            ui.monospace(RichText::new(line).color(color).size(11.5));
                        }
                    });
                }
            });
    }
}

impl eframe::App for App {
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.initiate_shutdown();
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_events();
        // Any close of the window (X button, Alt-F4) also closes the
        // worker/sync task, instead of leaving it running behind.
        if ctx.input(|i| i.viewport().close_requested()) && !self.shutting_down {
            self.initiate_shutdown();
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        if self.busy || self.ble_scanning {
            ctx.request_repaint_after(std::time::Duration::from_millis(120));
        }
        self.header(ctx);
        self.sidebar(ctx);
        self.jade_panel(ctx);
        self.log_panel(ctx);
        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(BG).inner_margin(egui::Margin::same(16.0)))
            .show(ctx, |ui| {
                self.tab_bar(ui);
                // Fade + slight rise on every tab switch.
                let anim = self.tab_anim(ctx);
                let offset = (1.0 - anim) * 10.0;
                ui.add_space(offset);
                let alpha = (anim * 255.0) as u8;
                ui.style_mut().visuals.override_text_color = Some(Color32::from_rgba_unmultiplied(235, 242, 239, alpha));
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| match self.tab {
                    Tab::Overview => self.overview_tab(ui),
                    Tab::Receive => self.receive_tab(ui),
                    Tab::Send => self.send_tab(ui),
                    Tab::Coins => self.coins_tab(ui),
                    Tab::Transactions => self.transactions_tab(ui),
                });
                ui.style_mut().visuals.override_text_color = None;
            });
    }
}

impl Drop for App {
    fn drop(&mut self) {
        self.initiate_shutdown();
    }
}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1360.0, 800.0])
            .with_min_inner_size([1190.0, 620.0])
            .with_title(format!("Jade Wallet {VERSION}")),
        ..Default::default()
    };
    eframe::run_native(
        "Jade Wallet",
        options,
        Box::new(|cc| {
            setup_style(&cc.egui_ctx);
            Ok(Box::new(App::new()))
        }),
    )
}
