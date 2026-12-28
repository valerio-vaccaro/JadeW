package io.github.valerio_vaccaro.jadewallet

import android.app.Application
import android.content.Context
import android.hardware.usb.UsbDevice
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.provider.OpenableColumns
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.io.IOException
import java.util.UUID

class App : Application() {
    lateinit var store: Store
        private set

    override fun onCreate() {
        super.onCreate()
        store = Store(this)
    }
}

data class Network(val id: String, val name: String, val mainnet: Boolean, val servers: Map<String, String>)
data class Choice(val id: String, val name: String)
data class Output(val address: String = "", val amount: String = "")

enum class Tab { Overview, Receive, Send, Coins, Activity }

enum class LinkMode(val id: String, val label: String) {
    Usb("usb", "USB"),
    Ble("ble", "Bluetooth"),
    Tcp("tcp", "Emulator (TCP)"),
}

private const val MAX_BACKUP_BYTES = 64 * 1024

/**
 * All state of the app. It lives as long as the process, so turning the phone
 * does not lose a connection or a signed transaction. Main thread only.
 */
class Store(private val context: Context) {
    private val main = Handler(Looper.getMainLooper())

    // Choices of the forms.
    val nets: List<Network>
    val kinds: List<Choice>
    val lockHints: Map<String, String>
    val version: String
    private val jadeIds: Set<Pair<Int, Int>>

    // What the worker reports.
    val log = mutableStateListOf<String>()
    var busy by mutableStateOf(false)
        private set
    var syncing by mutableStateOf(false)
        private set
    /** The Jade on the open wallet. Without one the wallet is watch-only. */
    var jade by mutableStateOf<JadeInfo?>(null)
        private set
    var wallet by mutableStateOf<WalletInfo?>(null)
        private set
    var server by mutableStateOf("")
        private set
    var saved by mutableStateOf(emptyList<SavedWallet>())
        private set
    var data by mutableStateOf(Snapshot())
        private set
    var signed by mutableStateOf<Signed?>(null)
        private set
    var mempushAccepted by mutableStateOf(false)
        private set
    var error by mutableStateOf<String?>(null)
    var notice by mutableStateOf<String?>(null)
    var demo by mutableStateOf(false)
        private set

    // Navigation.
    var tab by mutableStateOf(Tab.Overview)
    var adding by mutableStateOf(false)
        private set

    // Jade connection.
    var linkMode by mutableStateOf(LinkMode.Usb)
    var tcpAddress by mutableStateOf("")
    var allUsb by mutableStateOf(false)
    var usbDevices by mutableStateOf(emptyList<UsbDevice>())
        private set
    var usbDevice by mutableStateOf<UsbDevice?>(null)
    var allBle by mutableStateOf(false)
    var bleScanning by mutableStateOf(false)
        private set
    var bleDevices by mutableStateOf(emptyList<BleDeviceInfo>())
        private set
    var bleDevice by mutableStateOf<BleDeviceInfo?>(null)
    private val usb: UsbJades
    private val ble: BleJades
    private var link: JadeLink? = null

    // New wallet, server and restore forms.
    var net by mutableStateOf("mainnet")
    var kind by mutableStateOf("wpkh")
    var account by mutableStateOf(0)
    var lockMode by mutableStateOf("none")
        private set
    var lockText by mutableStateOf("")
    var backend by mutableStateOf("electrum")
    /** Typed URLs by backend and network. The others are the defaults. */
    private val typedServers = mutableStateMapOf<Pair<String, String>, String>()
    var importText by mutableStateOf("")
    var saveName by mutableStateOf("")

    // Send form.
    val outputs = mutableStateListOf(Output())
    var fee by mutableStateOf("0.1")
    var chooseCoins by mutableStateOf(false)
    var includeLocked by mutableStateOf(false)
    var chosen by mutableStateOf(emptySet<String>())

    private var backupTarget: Uri? = null

    init {
        Native.start(context.filesDir.path)
        val options = JSONObject(Native.options())
        nets = options.getJSONArray("nets").map {
            val servers = listOf("electrum", "esplora").associateWith { key -> it.getString(key) }
            Network(it.getString("id"), it.getString("name"), it.getBoolean("mainnet"), servers)
        }
        kinds = options.getJSONArray("kinds").map { Choice(it.getString("id"), it.getString("name")) }
        val hints = options.getJSONObject("hints")
        lockHints = hints.keys().asSequence().associateWith { hints.getString(it) }
        version = options.getString("version")
        tcpAddress = options.getString("tcp")
        val ids = options.getJSONArray("usb")
        jadeIds = List(ids.length()) { ids.getJSONArray(it).run { getInt(0) to getInt(1) } }.toSet()
        val bleUuids = options.getJSONObject("ble")
        ble = BleJades(
            context,
            UUID.fromString(bleUuids.getString("service")),
            UUID.fromString(bleUuids.getString("rx")),
            UUID.fromString(bleUuids.getString("tx")),
        )
        usb = UsbJades(context, ::refreshUsb)
        refreshUsb()
        log.add("NOTICE: Use this app only for research and testing. We are not responsible for any funds lost or locked.")
        log.add("Ready. Open a saved wallet, or add a new one from a Jade.")
        // Left over if the app was stopped during a backup.
        backupFolder().deleteRecursively()
        send("listSaved")
        Thread({
            while (true) {
                val event = Native.poll(1_000) ?: continue
                main.post { apply(JSONObject(event)) }
            }
        }, "events").start()
    }

    // ---------- worker ----------

    private fun send(name: String, fd: Int = -1, fill: JSONObject.() -> Unit = {}) {
        // "Jade confirmed address" must not stay next to the result of a later check.
        error = null
        notice = null
        // The sample wallet has no worker behind it.
        if (demo) {
            notice = "This is sample data. Close it to use a real wallet."
            return
        }
        Native.send(JSONObject().put("c", name).apply(fill).toString(), fd)?.let(::fail)
    }

    private fun fail(message: String) {
        addLog("ERROR: $message")
        error = message
    }

    private fun addLog(line: String) {
        log.add(line)
        if (log.size > 300) log.removeRange(0, 100)
    }

    private fun apply(e: JSONObject) {
        when (e.getString("e")) {
            "log" -> addLog(e.getString("text"))
            "notice" -> {
                addLog(e.getString("text"))
                notice = e.getString("text")
            }
            "error" -> fail(e.getString("text"))
            "busy" -> busy = e.getBoolean("on")
            "sync" -> syncing = e.getBoolean("on")
            "connected" -> jade = readJade(e)
            "opened" -> opened(readWallet(e.getJSONObject("wallet")), e.getString("server"))
            "server" -> showServer(e.getString("url"))
            "saved" -> saved = e.getJSONArray("wallets").map { SavedWallet(it.getString("name"), readWallet(it.getJSONObject("wallet"))) }
            "backup" -> copyBackup(File(e.getString("path")))
            "imported" -> importText = ""
            "wallet" -> data = readSnapshot(e)
            "signed" -> {
                signed = Signed(e.getString("txid"), e.getString("hex"), e.getString("details"), e.text("locked"))
                mempushAccepted = false
                addLog("Transaction signed by Jade. Review it, then broadcast.")
            }
            "mempush" -> {
                mempushAccepted = true
                addLog("mempush.com accepted the transaction and will push it to the network: ${wallet?.mempushUrl(e.getString("txid"))}")
            }
            "broadcasted" -> {
                resetPayment()
                signed = null
                addLog("Broadcasted! txid: ${e.getString("txid")}")
                notice = "Broadcasted! txid: ${e.getString("txid")}"
                tab = Tab.Activity
            }
        }
    }

    // ---------- wallets ----------

    private fun opened(info: WalletInfo, url: String) {
        wallet = info
        net = info.net
        showServer(url)
        saveName = saved.find { it.wallet == info }?.name ?: info.defaultName
        adding = false
        tab = Tab.Overview
    }

    val isSaved get() = saved.any { it.wallet == wallet }

    fun openSaved(name: String) = send("openSaved") { put("name", name) }
    fun saveWallet() = send("saveWallet") { put("name", saveName.trim()) }
    fun removeSaved(name: String) = send("removeSaved") { put("name", name) }

    fun startNewWallet() {
        adding = true
        // Never start from settings left over from an earlier wallet.
        chooseLock("none")
        resetServers()
    }

    fun cancelNewWallet() {
        adding = false
    }

    fun closeWallet() {
        if (demo) {
            demo = false
            jade = null
            send("listSaved")
        } else {
            send("disconnect")
        }
        ble.stopScan()
        bleScanning = false
        link?.close()
        link = null
        jade = null
        wallet = null
        data = Snapshot()
        signed = null
        resetPayment()
        resetServers()
        server = ""
        tab = Tab.Overview
    }

    fun startDemo() {
        val sample = JSONObject(Native.demo())
        sample.getJSONArray("events").map(::apply)
        outputs.clear()
        outputs.addAll(sample.getJSONArray("outputs").map { Output(it.getString("address"), it.getString("amount")) })
        demo = true
    }

    fun restore(input: String) = send("importBackup") { put("input", input).put("net", net) }

    /** Restores from a file that the user picked. */
    fun restore(uri: Uri) = inBackground({
        val bytes = context.contentResolver.openInputStream(uri)?.use { stream ->
            val buffer = ByteArray(MAX_BACKUP_BYTES + 1)
            var size = 0
            while (size < buffer.size) {
                val n = stream.read(buffer, size, buffer.size - size)
                if (n < 0) break
                size += n
            }
            buffer.copyOf(size)
        } ?: throw IOException("cannot open the file")
        if (bytes.size > MAX_BACKUP_BYTES) throw IOException("this file is too large for a wallet backup")
        bytes.decodeToString()
    }) { restore(it) }

    val backupName get() = "${saveName.trim().ifEmpty { "jade-wallet" }.replace(' ', '-')}-backup.json"

    private fun backupFolder() = File(context.cacheDir, "backup")

    /** The library writes and checks the backup in private storage, then it goes to [target]. */
    fun backUp(target: Uri) {
        val folder = backupFolder()
        folder.deleteRecursively()
        folder.mkdirs()
        backupTarget = target
        send("exportBackup") { put("path", File(folder, "backup.json").path) }
    }

    private fun copyBackup(file: File) {
        val target = backupTarget ?: return
        backupTarget = null
        inBackground({
            val bytes = file.readBytes()
            file.delete()
            val resolver = context.contentResolver
            // "wt" also shortens a longer file that was there before.
            resolver.openOutputStream(target, "wt")?.use { it.write(bytes) } ?: throw IOException("cannot write the file")
            val copy = resolver.openInputStream(target)?.use { it.readBytes() }
            if (!bytes.contentEquals(copy)) throw IOException("the backup file is damaged, save it again")
            resolver.query(target, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)
                ?.use { if (it.moveToFirst()) it.getString(0) else null } ?: "the chosen file"
        }) { name ->
            val text = "Backup written to $name and checked. Keep a copy away from this phone."
            addLog(text)
            notice = text
        }
    }

    private fun <T> inBackground(work: () -> T, done: (T) -> Unit) {
        Thread {
            val result = runCatching(work)
            main.post { result.fold(done) { fail(it.message ?: it.toString()) } }
        }.start()
    }

    // ---------- server and timelock forms ----------

    val network get() = nets.first { it.id == net }
    val defaultServer get() = network.servers.getValue(backend)

    var serverText: String
        get() = typedServers[backend to net] ?: defaultServer
        set(value) {
            typedServers[backend to net] = value
        }

    private fun resetServers() {
        backend = "electrum"
        typedServers.clear()
    }

    private fun showServer(url: String) {
        server = url
        backend = if (url.startsWith("http")) "esplora" else "electrum"
        serverText = url
    }

    fun checkServer(url: String) = send("checkServer") { put("url", url).put("net", net) }
    fun changeServer(url: String) = send("setServer") { put("url", url) }

    fun chooseLock(mode: String) {
        if (lockMode != mode) lockText = ""
        lockMode = mode
        if (mode == "none") lockText = ""
    }

    /** Every problem of the forms at once: `lockError`, `serverError`, `tcpError`. */
    fun check() = JSONObject(
        Native.check(
            JSONObject()
                .put("net", net).put("kind", kind).put("account", account)
                .put("lockMode", lockMode).put("lockText", lockText)
                .put("backend", backend).put("server", serverText)
                .put("tcp", tcpAddress)
                .toString(),
        ),
    )

    // ---------- Jade ----------

    fun refreshUsb() {
        usbDevices = usb.list(jadeIds, allUsb)
        usbDevice = usbDevices.find { it.deviceName == usbDevice?.deviceName } ?: usbDevices.firstOrNull()
    }

    fun blePermissions(): Array<String> = ble.requiredPermissions()
    fun hasBlePermissions(): Boolean = ble.hasPermissions()
    fun isBluetoothAvailable(): Boolean = ble.isAvailable()
    fun isBluetoothEnabled(): Boolean = ble.isEnabled()

    fun startBleScan() {
        if (demo) {
            notice = "This is sample data. Close it to use a real wallet."
            return
        }
        error = null
        bleScanning = true
        addLog("Scanning for Bluetooth Jades …")
        ble.startScan(
            all = allBle,
            onUpdate = { devices ->
                bleDevices = devices
                bleDevice = devices.find { it.address == bleDevice?.address } ?: devices.firstOrNull()
            },
            onDone = { err ->
                bleScanning = false
                if (err != null) {
                    fail(err)
                } else {
                    addLog(
                        if (bleDevices.isEmpty()) "Bluetooth scan finished: no Jade found."
                        else "Bluetooth scan finished: found ${bleDevices.size} device(s).",
                    )
                }
            },
        )
    }

    fun stopBleScan() {
        ble.stopScan()
        bleScanning = false
    }

    /** Connects to the chosen Jade, for the open wallet or to create the one in the form. */
    fun connect() {
        val server = if (wallet != null) server else check().text("server") ?: return
        val command: JSONObject.() -> Unit = {
            put("net", net).put("kind", kind).put("account", account).put("server", server)
            // An open wallet keeps its own settings, so the library ignores these.
            put("lockMode", if (wallet != null) "none" else lockMode).put("lockText", lockText)
            put("tcp", tcpAddress)
        }
        when (linkMode) {
            LinkMode.Tcp -> send("connect", fill = command)
            LinkMode.Usb -> {
                val device = usbDevice ?: return
                usb.withPermission(device) { granted ->
                    if (!granted) return@withPermission fail("Android needs your permission to use the USB Jade.")
                    if (busy) return@withPermission
                    busy = true
                    Thread {
                        val opened = runCatching { usb.open(device) { main.post { linkLost(it) } } }
                        main.post {
                            opened.onSuccess {
                                link?.close()
                                link = it
                                send("connect", it.detachFd()) {
                                    command()
                                    put("transport", "usb")
                                }
                            }.onFailure {
                                busy = false
                                fail("cannot open the USB Jade: ${it.message}")
                            }
                        }
                    }.start()
                }
            }
            LinkMode.Ble -> {
                val device = bleDevice?.device ?: return
                if (busy) return
                stopBleScan()
                error = null
                notice = null
                busy = true
                addLog("Connecting to Bluetooth Jade ${bleDevice?.name.orEmpty()} …")
                ble.open(
                    device = device,
                    onReady = { opened ->
                        opened.onSuccess {
                            link?.close()
                            link = it
                            send("connect", it.detachFd()) {
                                command()
                                put("transport", "ble")
                            }
                        }.onFailure {
                            busy = false
                            fail("cannot open the Bluetooth Jade: ${it.message}")
                        }
                    },
                    onLost = { main.post { linkLost(it) } },
                )
            }
        }
    }

    /** The cable is out or Bluetooth dropped. The wallet stays open as watch-only. */
    private fun linkLost(lost: JadeLink) {
        if (link !== lost) return
        link = null
        if (jade != null) {
            jade = null
            fail(
                if (lost is BleLink) "The Bluetooth Jade disconnected. Connect it again to verify addresses and sign."
                else "The Jade was unplugged. Connect it again to verify addresses and sign.",
            )
        }
    }

    // ---------- wallet actions ----------

    fun sync() = send("sync")
    fun abortSync() = send("abortSync")
    fun newAddress() = send("newAddress")
    fun moreAddresses() = send("moreAddresses")
    fun verify(index: Int) = send("verifyAddress") { put("index", index) }
    fun broadcast() = send("broadcast")
    fun broadcastMempush() = send("broadcastMempush")

    fun discardSigned() {
        send("discardSigned")
        signed = null
    }

    private fun resetPayment() {
        outputs.clear()
        outputs.add(Output())
        chooseCoins = false
        includeLocked = false
        chosen = emptySet()
    }

    /** The coins that the payment may use. */
    val usableCoins
        get() = data.coins
            .filter { it.spendable || includeLocked }
            .filter { !chooseCoins || it.outpoint in chosen }

    fun sign() {
        val amounts = outputs.map { Native.parseBtc(it.amount) }
        if (amounts.any { it <= 0 }) return
        send("sign") {
            put("outputs", JSONArray(outputs.mapIndexed { i, o -> JSONObject().put("address", o.address.trim()).put("sat", amounts[i]) }))
            put("fee", fee)
            put("coins", if (chooseCoins) JSONArray(usableCoins.map { it.outpoint }) else JSONObject.NULL)
            put("includeLocked", includeLocked)
        }
    }
}
