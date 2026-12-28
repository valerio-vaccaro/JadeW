package io.github.valerio_vaccaro.jadewallet

import android.bluetooth.BluetoothAdapter
import android.content.Intent
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material.icons.filled.Warning
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.Checkbox
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import org.json.JSONObject

private const val RESEARCH_NOTICE =
    "Use this app only for research and testing. We are not responsible for any funds lost or locked."

@Composable
private fun ResearchNoticeCard() = Card(
    colors = CardDefaults.cardColors(containerColor = Amber.copy(alpha = 0.14f), contentColor = White),
    shape = RoundedCornerShape(14.dp),
    border = BorderStroke(1.dp, Amber.copy(alpha = 0.65f)),
    modifier = Modifier.fillMaxWidth(),
) {
    Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Icon(Icons.Default.Warning, null, Modifier.size(18.dp), tint = Amber)
            Text("Research & testing only", color = Amber, fontWeight = FontWeight.Bold, fontSize = 14.sp)
        }
        Note(RESEARCH_NOTICE, White)
    }
}

/** Saved wallets, and how to start. Shown while no wallet is open. */
@Composable
fun HomeScreen(store: Store) {
    ResearchNoticeCard()
    if (store.saved.isNotEmpty()) SavedWallets(store)
    Section(if (store.saved.isEmpty()) "Start here" else "") {
        if (store.saved.isEmpty()) Text("Add your first wallet. You need the Jade for this.")
        MainButton("Add new wallet", Icons.Default.Add, !store.busy) { store.startNewWallet() }
        Foldable("Restore from a backup") { Restore(store) }
    }
    Section("How this wallet works") {
        for ((title, text) in listOf(
            "The Jade keeps the keys" to "Private keys never leave the Jade. This app only gets public keys, so it can see your coins but cannot spend them.",
            "The app watches the coins" to "It asks an Electrum or Esplora server for your balance and transactions. A saved wallet works for this without the Jade.",
            "You approve on the Jade" to "To pay, the app prepares the transaction, you check and sign it on the Jade, and then the app broadcasts it.",
        )) {
            Column {
                Text(title, fontWeight = FontWeight.Bold)
                Note(text)
            }
        }
        SmallButton("Look around with sample data", enabled = !store.busy) { store.startDemo() }
    }
}

@Composable
private fun SavedWallets(store: Store) {
    var removing by remember { mutableStateOf<SavedWallet?>(null) }
    Section("Saved wallets") {
        store.saved.forEachIndexed { i, saved ->
            if (i > 0) HorizontalDivider()
            Row(verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Text(saved.name, fontWeight = FontWeight.Bold)
                    Note("${saved.wallet.netName} · ${saved.wallet.type}\nFingerprint ${saved.wallet.fingerprint}")
                    Note(saved.wallet.timelock, if (saved.wallet.locked) Amber else Muted)
                }
                SideButton("Open", enabled = !store.busy) { store.openSaved(saved.name) }
                IconButton({ removing = saved }, enabled = !store.busy) { Icon(Icons.Default.Delete, "Remove ${saved.name}", tint = Red) }
            }
        }
    }
    removing?.let { saved ->
        AlertDialog(
            onDismissRequest = { removing = null },
            title = { Text("Remove “${saved.name}”?") },
            text = {
                Text(
                    if (saved.wallet.locked) {
                        "A timelocked wallet cannot be found again without its descriptor, not even with the recovery phrase. Open it and back it up first."
                    } else {
                        "It goes from this list. Your coins stay where they are, and you can add the wallet again with the Jade."
                    },
                )
            },
            confirmButton = { TextButton({ store.removeSaved(saved.name); removing = null }) { Text("Remove", color = Red) } },
            dismissButton = { TextButton({ removing = null }) { Text("Cancel") } },
        )
    }
}

@Composable
private fun Restore(store: Store) {
    // Some file managers do not know the type of a JSON file.
    val pick = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri -> uri?.let(store::restore) }
    SideButton("Choose backup file", enabled = !store.busy) { pick.launch(arrayOf("*/*")) }
    Field(store.importText, { store.importText = it }, "Or paste a backup or a descriptor", lines = 4)
    Note("A backup names its network. For a bare descriptor, pick it here.")
    NetworkChoice(store)
    SideButton("Restore", enabled = !store.busy && store.importText.isNotBlank()) { store.restore(store.importText) }
}

@Composable
private fun NetworkChoice(store: Store) =
    Choices(store.nets.map { it.id to it.name }, store.net, !store.busy) { store.net = it }

/** Settings of a new wallet, step by step, with the connection at the end. */
@Composable
fun NewWalletScreen(store: Store) {
    val check = store.check()
    val editable = !store.busy
    val locked = store.lockMode != "none"
    Column(Modifier.padding(horizontal = 4.dp)) {
        Text("Add a new wallet", fontSize = 22.sp, fontWeight = FontWeight.Bold)
        Note("Except for the server, these settings cannot change once the wallet exists. If unsure, keep the defaults.")
    }
    ResearchNoticeCard()
    Section("1 · Network") {
        NetworkChoice(store)
        Note(if (store.network.mainnet) "Real bitcoin." else "Test coins without value. The Jade shows “testnet” and must allow test networks.")
    }
    Section("2 · Address type") {
        if (locked) {
            Text("Timelocked SegWit (P2WSH)")
            Note("Fixed, because the wallet has a timelock.")
        } else {
            Column {
                for (kind in store.kinds) {
                    Row(
                        Modifier.fillMaxWidth().selectable(store.kind == kind.id, editable, Role.RadioButton) { store.kind = kind.id }.padding(vertical = 8.dp),
                        Arrangement.spacedBy(12.dp),
                        Alignment.CenterVertically,
                    ) {
                        RadioButton(store.kind == kind.id, null, enabled = editable)
                        Text(kind.name)
                    }
                }
            }
            Note("Native SegWit suits most people. Choose another type only to match an existing wallet.")
            if (store.kind == "tr") Note("Taproot signing needs recent Jade firmware.", Amber)
        }
    }
    Section("3 · Timelock (optional)") { TimelockChoice(store, check, editable) }
    Section {
        Foldable("Advanced: subaccount and server") {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text("Subaccount", Modifier.weight(1f))
                SideButton("−", enabled = editable && store.account > 0) { store.account-- }
                Text("${store.account}", Modifier.padding(horizontal = 16.dp), fontWeight = FontWeight.Bold)
                SideButton("+", enabled = editable && store.account < 100) { store.account++ }
            }
            Note("Path ${check.optString("path")}")
            ServerChoice(store, check, editable)
        }
        check.text("serverError")?.let { Note("Correct the server: $it", Red) }
    }
    Section("4 · Connect the Jade") {
        Note("Press Connect & unlock Jade, and enter the PIN on the Jade. It sends its public key and the wallet opens. Then give it a name and save it.")
        Connection(store, check)
    }
    SmallButton("Cancel", enabled = editable, color = Red) { store.cancelNewWallet() }
}

@Composable
private fun TimelockChoice(store: Store, check: JSONObject, editable: Boolean) {
    val group = when (store.lockMode) {
        "none" -> "none"
        "height", "time" -> "height"
        else -> "blocks"
    }
    Choices(listOf("none" to "Off", "height" to "Absolute", "blocks" to "Relative"), group, editable) { if (it != group) store.chooseLock(it) }
    if (group == "none") return Note("A normal wallet: confirmed coins can be spent at any time.")
    val units = if (group == "height") {
        Note("All coins open at the same block or date.")
        listOf("height" to "Block height", "time" to "Date or epoch")
    } else {
        Note("Each coin opens some time after it confirms.")
        listOf("blocks" to "Blocks", "duration" to "Duration")
    }
    Choices(units, store.lockMode, editable, store::chooseLock)
    Field(
        store.lockText,
        { store.lockText = it },
        store.lockHints[store.lockMode].orEmpty(),
        problem = check.text("lockError").takeIf { store.lockText.isNotBlank() },
        enabled = editable,
    )
    val lock = check.text("lock") ?: return
    Note("Coins: $lock.", Amber)
    Note("Nobody can undo or shorten the lock of coins sent to this wallet. The Jade asks you to confirm its descriptor.", Amber)
}

@Composable
private fun ServerChoice(store: Store, check: JSONObject, editable: Boolean) {
    Text("Server for sync and broadcast")
    Choices(listOf("electrum" to "Electrum", "esplora" to "Esplora"), store.backend, editable) { store.backend = it }
    Field(store.serverText, { store.serverText = it }, "Server URL", hint = store.defaultServer, problem = check.text("serverError"), enabled = editable)
    val url = check.text("server")
    Buttons {
        SideButton("Check", enabled = editable && url != null) { url?.let(store::checkServer) }
        SideButton("Default", enabled = editable && store.serverText != store.defaultServer) { store.serverText = store.defaultServer }
    }
}

/** Link choice and the connect button, for a new wallet and for the open one. */
@Composable
private fun Connection(store: Store, check: JSONObject, started: () -> Unit = {}) {
    val editable = !store.busy
    Choices(LinkMode.entries.map { it.id to it.label }, store.linkMode.id, editable) { id ->
        val next = LinkMode.entries.first { it.id == id }
        if (next != LinkMode.Ble) store.stopBleScan()
        store.linkMode = next
    }
    when (store.linkMode) {
        LinkMode.Tcp -> {
            Field(store.tcpAddress, { store.tcpAddress = it }, "Emulator address (host:port)", problem = check.text("tcpError"), enabled = editable)
            if (check.has("tcp")) {
                Note("For testing only: an emulator has no secure hardware. Do not use it for real funds.", Amber)
                if (!check.getBoolean("tcpLocal")) Note("Not on this phone: the TCP link is not encrypted or authenticated.", Amber)
            }
        }
        LinkMode.Usb -> UsbChoice(store, editable)
        LinkMode.Ble -> BleChoice(store, editable)
    }
    val creating = store.wallet == null
    if (creating && check.has("lockError")) Note("Complete the timelock, or turn it off.", Amber)
    val ready = when (store.linkMode) {
        LinkMode.Tcp -> check.has("tcp")
        LinkMode.Usb -> store.usbDevice != null
        LinkMode.Ble -> store.bleDevice != null && !store.bleScanning
    }
    val valid = !creating || (check.has("lock") && check.has("server"))
    val iconRes = if (store.linkMode == LinkMode.Ble) R.drawable.ic_bluetooth else R.drawable.ic_usb
    MainButton("Connect & unlock Jade", drawable(iconRes), editable && ready && valid) {
        store.connect()
        started()
    }
}

@Composable
private fun BleChoice(store: Store, editable: Boolean) {
    val requestEnable = rememberLauncherForActivityResult(ActivityResultContracts.StartActivityForResult()) {
        if (store.isBluetoothEnabled()) store.startBleScan()
    }
    val requestPermissions = rememberLauncherForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) { results ->
        if (results.values.all { it }) {
            if (store.isBluetoothEnabled()) {
                store.startBleScan()
            } else {
                requestEnable.launch(Intent(BluetoothAdapter.ACTION_REQUEST_ENABLE))
            }
        } else {
            store.error = "Android needs Bluetooth permission to scan for and connect to the Jade."
        }
    }
    fun scan() {
        if (!store.hasBlePermissions()) {
            requestPermissions.launch(store.blePermissions())
        } else if (!store.isBluetoothEnabled()) {
            requestEnable.launch(Intent(BluetoothAdapter.ACTION_REQUEST_ENABLE))
        } else {
            store.startBleScan()
        }
    }

    if (!store.isBluetoothAvailable()) {
        Note("This phone does not support Bluetooth.", Amber)
        return
    }
    if (store.bleDevices.isEmpty() && !store.bleScanning) {
        Note(
            if (store.allBle) "No Bluetooth device found. Turn on Bluetooth and scan again."
            else "No Bluetooth Jade found. Enable Bluetooth on the Jade and press Scan.",
            Amber,
        )
    }
    for (device in store.bleDevices) {
        Row(
            Modifier.fillMaxWidth().selectable(store.bleDevice?.address == device.address, editable, Role.RadioButton) { store.bleDevice = device }.padding(vertical = 6.dp),
            Arrangement.spacedBy(12.dp),
            Alignment.CenterVertically,
        ) {
            RadioButton(store.bleDevice?.address == device.address, null, enabled = editable)
            Column {
                Text(device.name)
                Note(listOfNotNull(device.address, device.rssi?.let { "$it dBm" }).joinToString(" · "))
            }
        }
    }
    Row(verticalAlignment = Alignment.CenterVertically) {
        Row(
            Modifier.weight(1f).toggleable(store.allBle, editable && !store.bleScanning, Role.Checkbox) {
                store.allBle = it
                if (store.hasBlePermissions() && store.isBluetoothEnabled()) store.startBleScan()
            }.padding(vertical = 8.dp),
            Arrangement.spacedBy(8.dp),
            Alignment.CenterVertically,
        ) {
            Checkbox(store.allBle, null, enabled = editable && !store.bleScanning)
            Note("Show all Bluetooth devices")
        }
        if (store.bleScanning) {
            CircularProgressIndicator(Modifier.padding(end = 8.dp).size(20.dp), color = Jade, strokeWidth = 2.dp)
            SmallButton("Stop", enabled = editable) { store.stopBleScan() }
        } else {
            SideButton("Scan", Icons.Default.Refresh, enabled = editable) { scan() }
        }
    }
    Note("First connection: confirm the 6-digit pairing code on the phone and on the Jade.")
}

@Composable
private fun UsbChoice(store: Store, editable: Boolean) {
    if (store.usbDevices.isEmpty()) {
        Note(
            if (store.allUsb) "No USB serial device found. Plug in the Jade." else "No Jade found. Plug it in with a USB-C data cable and turn it on. Some phones also need OTG turned on in their settings.",
            Amber,
        )
    }
    for (device in store.usbDevices) {
        Row(
            Modifier.fillMaxWidth().selectable(store.usbDevice == device, editable, Role.RadioButton) { store.usbDevice = device }.padding(vertical = 6.dp),
            Arrangement.spacedBy(12.dp),
            Alignment.CenterVertically,
        ) {
            RadioButton(store.usbDevice == device, null, enabled = editable)
            Column {
                Text(device.productName ?: "USB device")
                Note("%04x:%04x".format(device.vendorId, device.productId))
            }
        }
    }
    Row(verticalAlignment = Alignment.CenterVertically) {
        Row(
            Modifier.weight(1f).toggleable(store.allUsb, editable, Role.Checkbox) { store.allUsb = it; store.refreshUsb() }.padding(vertical = 8.dp),
            Arrangement.spacedBy(8.dp),
            Alignment.CenterVertically,
        ) {
            Checkbox(store.allUsb, null, enabled = editable)
            Note("Show all USB serial devices")
        }
        IconButton(store::refreshUsb) { Icon(Icons.Default.Refresh, "Look for USB devices again") }
    }
}

/** Status and connection of the Jade, for the open wallet. */
@Composable
fun JadeSheet(store: Store, close: () -> Unit) = Column(
    Modifier.verticalScroll(rememberScrollState()).padding(bottom = 16.dp),
    verticalArrangement = Arrangement.spacedBy(10.dp),
) {
    val jade = store.jade
    if (jade == null) {
        Text("Jade not connected", fontWeight = FontWeight.Bold, fontSize = 18.sp)
        Note("Connect it to verify an address on its screen or to sign a payment. You do not need it to see the balance or get an address.")
        // Progress and errors show on the page below.
        Connection(store, store.check(), close)
        return@Column
    }
    Text("Jade connected", fontWeight = FontWeight.Bold, fontSize = 18.sp, color = Jade)
    Fact("State", jade.state, Jade)
    Fact("Fingerprint", store.wallet?.fingerprint.orEmpty(), mono = true)
    Fact("Network", store.wallet?.netName.orEmpty())
    Fact("Firmware", jade.firmware ?: "-", mono = true)
    Fact("Board", jade.board ?: "-", mono = true)
    Fact("Bluetooth", when (jade.bluetooth) {
        true -> jade.config ?: "BLE"
        false -> jade.config ?: "NORADIO"
        null -> "-"
    })
    Fact("Battery", jade.battery?.let {
        listOfNotNull(
            "Level ${it.coerceAtMost(5)}/5",
            jade.batteryMv?.let { mv -> "%.2f V".format(mv / 1000f) },
            "charging".takeIf { jade.charging },
        ).joinToString(" · ")
    } ?: "-")
    Note("Compare the fingerprint with your Jade and backup before trusting addresses from this app.", Amber)
    SideButton("Disconnect and close the wallet", enabled = !store.busy, color = Red) {
        store.closeWallet()
        close()
    }
}

@Composable
fun OverviewScreen(store: Store, wallet: WalletInfo, connect: () -> Unit) {
    val data = store.data
    Section("Balance") {
        Text("${Native.formatBtc(data.balance)} BTC", fontSize = 30.sp, fontWeight = FontWeight.Bold)
        Note("${data.balance} sat · ${wallet.netName}")
        Spendable(data)
        Mempool(data)
        SyncButton(store)
        if (store.jade == null) {
            Note("Watch-only: connect the Jade to verify addresses and sign.", Amber)
            SideButton("Connect the Jade", drawable(R.drawable.ic_usb), onClick = connect)
        }
    }
    if (!store.isSaved) {
        Section("Wallet not saved") {
            Note("Save it to open it later without the Jade.", Amber)
            SaveRow(store)
        }
    }
    // The recovery phrase alone cannot restore a timelocked wallet.
    if (wallet.locked) Backup(store, wallet)
    Section("Latest activity") {
        if (data.txs.isEmpty()) Note("No transactions yet. Sync the wallet.")
        data.txs.take(5).forEachIndexed { i, tx ->
            if (i > 0) HorizontalDivider()
            TxRow(tx, wallet)
        }
        if (data.txs.size > 5) SmallButton("All transactions") { store.tab = Tab.Activity }
    }
    Section("Wallet details") {
        Fact("Network", wallet.netName)
        Fact("Address type", wallet.type)
        Fact("Timelock", wallet.timelock, if (wallet.locked) Amber else White)
        Fact("Fingerprint", wallet.fingerprint, mono = true)
        Fact("Path", wallet.path, mono = true)
        Fact("Server", store.server)
        Foldable("Change server") {
            val check = store.check()
            ServerChoice(store, check, !store.busy)
            val url = check.text("server")
            SideButton("Use this server", enabled = !store.busy && url != null && url != store.server) { url?.let(store::changeServer) }
        }
        Text("Account xpub", color = Muted, fontSize = 14.sp)
        SelectionContainer { Mono(wallet.xpub) }
        CopyButton(wallet.xpub, "Copy xpub")
        if (store.isSaved) SaveRow(store)
    }
    if (!wallet.locked) Backup(store, wallet)
}

@Composable
private fun SaveRow(store: Store) {
    val name = store.saveName.trim()
    val same = store.saved.any { it.wallet == store.wallet && it.name == name }
    Field(store.saveName, { store.saveName = it }, "Name")
    Buttons {
        SideButton("Save wallet", enabled = !store.busy && !same && name.isNotEmpty()) { store.saveWallet() }
        if (same) Pill("saved", Jade)
    }
}

@Composable
private fun Backup(store: Store, wallet: WalletInfo) = Section("Descriptor backup") {
    val create = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/json")) { uri -> uri?.let(store::backUp) }
    if (wallet.locked) {
        Note("Back this up with your recovery phrase. The phrase alone is not enough: without the descriptor, the coins of a timelocked wallet cannot be found.", Amber)
    } else {
        Note("Rebuilds this watch-only wallet, here or in other software. It has no private keys, but anyone who has it can see your addresses and balance.")
    }
    SelectionContainer { Mono(wallet.descriptor) }
    CopyButton(wallet.descriptor, "Copy descriptor")
    MainButton("Save backup file", enabled = !store.busy && !store.demo) { create.launch(store.backupName) }
}
