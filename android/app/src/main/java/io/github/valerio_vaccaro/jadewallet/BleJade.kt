package io.github.valerio_vaccaro.jadewallet

import android.Manifest
import android.annotation.SuppressLint
import android.bluetooth.BluetoothAdapter
import android.bluetooth.BluetoothDevice
import android.bluetooth.BluetoothGatt
import android.bluetooth.BluetoothGattCallback
import android.bluetooth.BluetoothGattCharacteristic
import android.bluetooth.BluetoothGattDescriptor
import android.bluetooth.BluetoothManager
import android.bluetooth.BluetoothProfile
import android.bluetooth.BluetoothStatusCodes
import android.bluetooth.le.ScanCallback
import android.bluetooth.le.ScanResult
import android.bluetooth.le.ScanSettings
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.PackageManager
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.ParcelFileDescriptor
import android.os.ParcelUuid
import android.system.Os
import android.system.OsConstants
import java.io.FileInputStream
import java.io.FileOutputStream
import java.io.IOException
import java.util.UUID
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicReference

private val CCCD_UUID: UUID = UUID.fromString("00002902-0000-1000-8000-00805f9b34fb")
private const val SCAN_DURATION_MS = 10_000L
private const val CONNECT_TIMEOUT_MS = 60_000L
private const val WRITE_TIMEOUT_MS = 15_000L
private const val REQUESTED_MTU = 517
private const val DEFAULT_CHUNK_SIZE = 20

data class BleDeviceInfo(
    val address: String,
    val name: String,
    val rssi: Int?,
    val device: BluetoothDevice,
)

/** Finds Bluetooth Low Energy Jades and opens GATT NUS streams to them. */
class BleJades(
    private val context: Context,
    private val serviceUuid: UUID,
    private val rxUuid: UUID,
    private val txUuid: UUID,
) {
    private val main = Handler(Looper.getMainLooper())
    private val manager = context.getSystemService(Context.BLUETOOTH_SERVICE) as? BluetoothManager
    private val adapter: BluetoothAdapter? get() = manager?.adapter

    private var scanCallback: ScanCallback? = null
    private var stopScanTask: Runnable? = null

    fun requiredPermissions(): Array<String> = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
        arrayOf(Manifest.permission.BLUETOOTH_SCAN, Manifest.permission.BLUETOOTH_CONNECT)
    } else {
        arrayOf(Manifest.permission.ACCESS_FINE_LOCATION)
    }

    fun hasPermissions(): Boolean = requiredPermissions().all {
        context.checkSelfPermission(it) == PackageManager.PERMISSION_GRANTED
    }

    fun isAvailable(): Boolean = adapter != null
    fun isEnabled(): Boolean = adapter?.isEnabled == true

    private fun isJadeName(name: String?): Boolean {
        val trimmed = name?.trim().orEmpty()
        return trimmed.length >= 4 && trimmed.substring(0, 4).equals("jade", ignoreCase = true)
    }

    @SuppressLint("MissingPermission")
    fun startScan(
        all: Boolean,
        onUpdate: (List<BleDeviceInfo>) -> Unit,
        onDone: (String?) -> Unit,
    ) {
        stopScan()
        if (!hasPermissions()) {
            onDone("Android needs Bluetooth permission to scan for a Jade.")
            return
        }
        val bt = adapter
        if (bt == null) {
            onDone("This phone has no Bluetooth adapter.")
            return
        }
        if (!bt.isEnabled) {
            onDone("Bluetooth is turned off. Turn it on and scan again.")
            return
        }
        val scanner = bt.bluetoothLeScanner
        if (scanner == null) {
            onDone("Bluetooth LE scanner is not available.")
            return
        }

        val found = LinkedHashMap<String, BleDeviceInfo>()
        // Include already-bonded Jades immediately so paired devices appear right away.
        runCatching { bt.bondedDevices }.getOrNull().orEmpty().forEach { device ->
            val name = runCatching { device.name }.getOrNull()?.trim().orEmpty()
            val isLe = device.type == BluetoothDevice.DEVICE_TYPE_LE || device.type == BluetoothDevice.DEVICE_TYPE_DUAL
            if (isLe && (all && name.isNotEmpty() || isJadeName(name))) {
                found[device.address] = BleDeviceInfo(device.address, name.ifEmpty { device.address }, null, device)
            }
        }
        fun publish() {
            val list = found.values.sortedWith(
                compareByDescending<BleDeviceInfo> { it.rssi ?: Int.MIN_VALUE }.thenBy { it.name },
            )
            main.post { onUpdate(list) }
        }
        if (found.isNotEmpty()) publish()

        val targetParcel = ParcelUuid(serviceUuid)
        val callback = object : ScanCallback() {
            override fun onScanResult(callbackType: Int, result: ScanResult) {
                val device = result.device ?: return
                val record = result.scanRecord
                val name = (record?.deviceName ?: runCatching { device.name }.getOrNull())?.trim().orEmpty()
                val hasNus = record?.serviceUuids?.contains(targetParcel) == true
                if (!all && !hasNus && !isJadeName(name)) return
                if (all && !hasNus && name.isEmpty()) return
                found[device.address] = BleDeviceInfo(
                    address = device.address,
                    name = name.ifEmpty { device.address },
                    rssi = result.rssi,
                    device = device,
                )
                publish()
            }

            override fun onScanFailed(errorCode: Int) {
                stopScan()
                main.post { onDone("Bluetooth scan failed (error $errorCode).") }
            }
        }
        scanCallback = callback
        val settings = ScanSettings.Builder().setScanMode(ScanSettings.SCAN_MODE_LOW_LATENCY).build()
        try {
            scanner.startScan(null, settings, callback)
        } catch (e: Exception) {
            scanCallback = null
            onDone("Cannot start Bluetooth scan: ${e.message}")
            return
        }
        val stopTask = Runnable {
            stopScan()
            onDone(null)
        }
        stopScanTask = stopTask
        main.postDelayed(stopTask, SCAN_DURATION_MS)
    }

    @SuppressLint("MissingPermission")
    fun stopScan() {
        stopScanTask?.let(main::removeCallbacks)
        stopScanTask = null
        val cb = scanCallback ?: return
        scanCallback = null
        if (hasPermissions()) {
            runCatching { adapter?.bluetoothLeScanner?.stopScan(cb) }
        }
    }

    /**
     * Connects to [device], negotiates MTU, discovers NUS characteristics, handles
     * bonding if required, enables TX indications/notifications, and yields a [BleLink].
     */
    @SuppressLint("MissingPermission")
    fun open(
        device: BluetoothDevice,
        onReady: (Result<BleLink>) -> Unit,
        onLost: (BleLink) -> Unit,
    ) {
        if (!hasPermissions()) {
            onReady(Result.failure(IOException("Android needs Bluetooth permission to connect to the Jade.")))
            return
        }
        if (!isEnabled()) {
            onReady(Result.failure(IOException("Bluetooth is turned off.")))
            return
        }
        stopScan()

        val finished = AtomicBoolean()
        val discovered = AtomicBoolean()
        val linkRef = AtomicReference<BleLink?>()
        var gattRef: BluetoothGatt? = null
        var bondReceiver: BroadcastReceiver? = null
        var rxCharRef: BluetoothGattCharacteristic? = null
        var txCharRef: BluetoothGattCharacteristic? = null
        var chunkSize = DEFAULT_CHUNK_SIZE
        var retriedAfterBond = false

        fun unregisterBondReceiver() {
            val r = bondReceiver ?: return
            bondReceiver = null
            runCatching { context.unregisterReceiver(r) }
        }

        val timeoutTask = Runnable {
            if (finished.compareAndSet(false, true)) {
                unregisterBondReceiver()
                runCatching { gattRef?.disconnect() }
                runCatching { gattRef?.close() }
                onReady(Result.failure(IOException("Timed out connecting to the Bluetooth Jade (check for a 6-digit pairing prompt).")))
            }
        }
        main.postDelayed(timeoutTask, CONNECT_TIMEOUT_MS)

        fun failSetup(message: String) {
            if (finished.compareAndSet(false, true)) {
                main.removeCallbacks(timeoutTask)
                unregisterBondReceiver()
                runCatching { gattRef?.disconnect() }
                runCatching { gattRef?.close() }
                main.post { onReady(Result.failure(IOException(message))) }
            }
        }

        fun writeCccd(gatt: BluetoothGatt, tx: BluetoothGattCharacteristic): Boolean {
            if (!gatt.setCharacteristicNotification(tx, true)) return false
            val cccd = tx.getDescriptor(CCCD_UUID) ?: return false
            val value = if ((tx.properties and BluetoothGattCharacteristic.PROPERTY_INDICATE) != 0) {
                BluetoothGattDescriptor.ENABLE_INDICATION_VALUE
            } else {
                BluetoothGattDescriptor.ENABLE_NOTIFICATION_VALUE
            }
            return if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                gatt.writeDescriptor(cccd, value) == BluetoothStatusCodes.SUCCESS
            } else {
                @Suppress("DEPRECATION")
                cccd.value = value
                @Suppress("DEPRECATION")
                gatt.writeDescriptor(cccd)
            }
        }

        fun startDiscover(gatt: BluetoothGatt) {
            if (!discovered.compareAndSet(false, true)) return
            if (!gatt.discoverServices()) {
                failSetup("Failed to start Bluetooth service discovery on the Jade.")
            }
        }

        fun waitForBondAndRetry(gatt: BluetoothGatt, tx: BluetoothGattCharacteristic) {
            if (retriedAfterBond) {
                failSetup("Bluetooth pairing with the Jade failed. Remove the Jade from Bluetooth settings and try again.")
                return
            }
            retriedAfterBond = true
            unregisterBondReceiver()
            val receiver = object : BroadcastReceiver() {
                override fun onReceive(ctx: Context, intent: Intent) {
                    if (intent.action != BluetoothDevice.ACTION_BOND_STATE_CHANGED) return
                    val changed: BluetoothDevice? = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                        intent.getParcelableExtra(BluetoothDevice.EXTRA_DEVICE, BluetoothDevice::class.java)
                    } else {
                        @Suppress("DEPRECATION")
                        intent.getParcelableExtra(BluetoothDevice.EXTRA_DEVICE)
                    }
                    if (changed?.address != device.address) return
                    when (intent.getIntExtra(BluetoothDevice.EXTRA_BOND_STATE, BluetoothDevice.ERROR)) {
                        BluetoothDevice.BOND_BONDED -> {
                            unregisterBondReceiver()
                            if (!writeCccd(gatt, tx)) {
                                failSetup("Failed to subscribe to Jade Bluetooth replies after pairing.")
                            }
                        }
                        BluetoothDevice.BOND_NONE -> {
                            failSetup("Bluetooth pairing was cancelled or failed.")
                        }
                    }
                }
            }
            bondReceiver = receiver
            val filter = IntentFilter(BluetoothDevice.ACTION_BOND_STATE_CHANGED)
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                context.registerReceiver(receiver, filter, Context.RECEIVER_NOT_EXPORTED)
            } else {
                @Suppress("UnspecifiedRegisterReceiverFlag")
                context.registerReceiver(receiver, filter)
            }
            if (device.bondState == BluetoothDevice.BOND_NONE) {
                device.createBond()
            }
        }

        val callback = object : BluetoothGattCallback() {
            override fun onConnectionStateChange(gatt: BluetoothGatt, status: Int, newState: Int) {
                if (newState == BluetoothProfile.STATE_CONNECTED && status == BluetoothGatt.GATT_SUCCESS) {
                    if (!gatt.requestMtu(REQUESTED_MTU)) {
                        startDiscover(gatt)
                    }
                } else if (newState == BluetoothProfile.STATE_DISCONNECTED) {
                    val active = linkRef.get()
                    if (active != null) {
                        active.onDisconnected()
                    } else {
                        failSetup("The Bluetooth Jade disconnected (status $status). Confirm any 6-digit pairing code and try again.")
                    }
                } else if (status != BluetoothGatt.GATT_SUCCESS) {
                    failSetup("Bluetooth connection error (status $status).")
                }
            }

            override fun onMtuChanged(gatt: BluetoothGatt, mtu: Int, status: Int) {
                if (status == BluetoothGatt.GATT_SUCCESS) {
                    chunkSize = (mtu - 3).coerceIn(DEFAULT_CHUNK_SIZE, 512)
                }
                startDiscover(gatt)
            }

            override fun onServicesDiscovered(gatt: BluetoothGatt, status: Int) {
                if (status != BluetoothGatt.GATT_SUCCESS) {
                    failSetup("Bluetooth service discovery failed (status $status).")
                    return
                }
                val service = gatt.getService(serviceUuid)
                val rx = service?.getCharacteristic(rxUuid)
                val tx = service?.getCharacteristic(txUuid)
                if (rx == null || tx == null) {
                    failSetup("This Bluetooth device is not a Jade (Nordic UART Service not found).")
                    return
                }
                rxCharRef = rx
                txCharRef = tx
                if (device.bondState == BluetoothDevice.BOND_BONDING) {
                    waitForBondAndRetry(gatt, tx)
                } else if (!writeCccd(gatt, tx)) {
                    failSetup("Failed to enable Bluetooth notifications on the Jade.")
                }
            }

            override fun onDescriptorWrite(gatt: BluetoothGatt, descriptor: BluetoothGattDescriptor, status: Int) {
                if (descriptor.uuid != CCCD_UUID) return
                if (status == BluetoothGatt.GATT_INSUFFICIENT_AUTHENTICATION ||
                    status == BluetoothGatt.GATT_INSUFFICIENT_ENCRYPTION
                ) {
                    val tx = txCharRef ?: return failSetup("Missing TX characteristic.")
                    waitForBondAndRetry(gatt, tx)
                    return
                }
                if (status != BluetoothGatt.GATT_SUCCESS) {
                    failSetup("Failed to subscribe to Jade Bluetooth replies (status $status).")
                    return
                }
                val rx = rxCharRef ?: return failSetup("Missing RX characteristic.")
                if (finished.compareAndSet(false, true)) {
                    main.removeCallbacks(timeoutTask)
                    unregisterBondReceiver()
                    try {
                        val link = BleLink(gatt, rx, chunkSize, onLost)
                        linkRef.set(link)
                        main.post { onReady(Result.success(link)) }
                    } catch (e: Exception) {
                        runCatching { gatt.disconnect() }
                        runCatching { gatt.close() }
                        main.post { onReady(Result.failure(e)) }
                    }
                }
            }

            override fun onCharacteristicWrite(gatt: BluetoothGatt, characteristic: BluetoothGattCharacteristic, status: Int) {
                if (characteristic.uuid == rxUuid) {
                    linkRef.get()?.onWriteComplete(status)
                }
            }

            override fun onCharacteristicChanged(
                gatt: BluetoothGatt,
                characteristic: BluetoothGattCharacteristic,
                value: ByteArray,
            ) {
                if (characteristic.uuid == txUuid && value.isNotEmpty()) {
                    linkRef.get()?.onDataFromJade(value)
                }
            }

            @Deprecated("Deprecated in API 33")
            @Suppress("DEPRECATION")
            override fun onCharacteristicChanged(gatt: BluetoothGatt, characteristic: BluetoothGattCharacteristic) {
                if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU && characteristic.uuid == txUuid) {
                    val value = characteristic.value ?: return
                    if (value.isNotEmpty()) linkRef.get()?.onDataFromJade(value)
                }
            }
        }

        gattRef = device.connectGatt(context, false, callback, BluetoothDevice.TRANSPORT_LE)
        if (gattRef == null) {
            failSetup("Android could not open a Bluetooth connection to the Jade.")
        }
    }
}

/**
 * Carries bytes between a BLE GATT NUS connection and a socket pair. The Rust
 * library owns the other end of the socket and speaks CBOR-RPC.
 */
class BleLink(
    private val gatt: BluetoothGatt,
    private val rxChar: BluetoothGattCharacteristic,
    private val chunkSize: Int,
    private val lost: (BleLink) -> Unit,
) : JadeLink {
    private val closed = AtomicBoolean()
    private val ours: ParcelFileDescriptor
    private val theirs: ParcelFileDescriptor
    private val toRust: FileOutputStream

    private val writeLock = Any()
    @Volatile private var writeLatch: CountDownLatch? = null
    @Volatile private var writeStatus: Int = BluetoothGatt.GATT_FAILURE

    private val writeType = if ((rxChar.properties and BluetoothGattCharacteristic.PROPERTY_WRITE) != 0) {
        BluetoothGattCharacteristic.WRITE_TYPE_DEFAULT
    } else {
        BluetoothGattCharacteristic.WRITE_TYPE_NO_RESPONSE
    }

    init {
        val (a, b) = ParcelFileDescriptor.createSocketPair()
        ours = a
        theirs = b
        toRust = FileOutputStream(ours.fileDescriptor)
        Thread(::writeToBle, "ble-write").start()
    }

    override fun detachFd(): Int = theirs.detachFd()

    internal fun onDataFromJade(data: ByteArray) {
        if (closed.get()) return
        try {
            toRust.write(data)
        } catch (_: IOException) {
            close()
        }
    }

    internal fun onWriteComplete(status: Int) {
        synchronized(writeLock) {
            writeStatus = status
            writeLatch?.countDown()
        }
    }

    internal fun onDisconnected() {
        fail()
    }

    @SuppressLint("MissingPermission")
    private fun writeChunk(chunk: ByteArray): Boolean {
        val latch = CountDownLatch(1)
        synchronized(writeLock) {
            if (closed.get()) return false
            writeStatus = BluetoothGatt.GATT_FAILURE
            writeLatch = latch
        }
        val started = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            gatt.writeCharacteristic(rxChar, chunk, writeType) == BluetoothStatusCodes.SUCCESS
        } else {
            @Suppress("DEPRECATION")
            rxChar.writeType = writeType
            @Suppress("DEPRECATION")
            rxChar.value = chunk
            @Suppress("DEPRECATION")
            gatt.writeCharacteristic(rxChar)
        }
        if (!started) {
            synchronized(writeLock) { writeLatch = null }
            return false
        }
        val completed = try {
            latch.await(WRITE_TIMEOUT_MS, TimeUnit.MILLISECONDS)
        } catch (_: InterruptedException) {
            false
        }
        synchronized(writeLock) { writeLatch = null }
        return completed && !closed.get() && writeStatus == BluetoothGatt.GATT_SUCCESS
    }

    private fun writeToBle() {
        val fromRust = FileInputStream(ours.fileDescriptor)
        val buffer = ByteArray(4096)
        try {
            while (!closed.get()) {
                val n = fromRust.read(buffer)
                if (n < 0) break
                var offset = 0
                while (offset < n) {
                    val end = (offset + chunkSize).coerceAtMost(n)
                    val chunk = buffer.copyOfRange(offset, end)
                    if (!writeChunk(chunk)) {
                        throw IOException("Bluetooth write to the Jade failed")
                    }
                    offset = end
                }
            }
            close()
        } catch (_: IOException) {
            fail()
        }
        runCatching { ours.close() }
    }

    private fun fail() {
        if (close()) lost(this)
    }

    @SuppressLint("MissingPermission")
    override fun close(): Boolean {
        if (!closed.compareAndSet(false, true)) return false
        synchronized(writeLock) {
            writeStatus = BluetoothGatt.GATT_FAILURE
            writeLatch?.countDown()
        }
        runCatching { Os.shutdown(ours.fileDescriptor, OsConstants.SHUT_RDWR) }
        runCatching { gatt.disconnect() }
        runCatching { gatt.close() }
        return true
    }
}
