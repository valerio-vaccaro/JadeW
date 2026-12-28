package io.github.valerio_vaccaro.jadewallet

import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.hardware.usb.UsbDevice
import android.hardware.usb.UsbManager
import android.os.Build
import android.os.ParcelFileDescriptor
import android.system.Os
import android.system.OsConstants
import com.hoho.android.usbserial.driver.CdcAcmSerialDriver
import com.hoho.android.usbserial.driver.ProbeTable
import com.hoho.android.usbserial.driver.UsbSerialDriver
import com.hoho.android.usbserial.driver.UsbSerialPort
import com.hoho.android.usbserial.driver.UsbSerialProber
import com.hoho.android.usbserial.util.SerialInputOutputManager
import java.io.FileInputStream
import java.io.FileOutputStream
import java.io.IOException
import java.util.concurrent.atomic.AtomicBoolean

private const val PERMISSION = "io.github.valerio_vaccaro.jadewallet.USB_PERMISSION"
private const val BAUD_RATE = 115_200
private const val WRITE_TIMEOUT_MS = 5_000

/** Finds USB devices with a serial chip and asks the user for access to them. */
class UsbJades(private val context: Context, private val changed: () -> Unit) {
    private val manager = context.getSystemService(Context.USB_SERVICE) as UsbManager
    private var waiting: Pair<UsbDevice, (Boolean) -> Unit>? = null

    // The Jade models with an ESP32-S3 have no USB chip of their own.
    private val espressif = UsbSerialProber(
        ProbeTable()
            .addProduct(0x303a, 0x4001, CdcAcmSerialDriver::class.java)
            .addProduct(0x303a, 0x1001, CdcAcmSerialDriver::class.java),
    )

    init {
        val receiver = object : BroadcastReceiver() {
            override fun onReceive(context: Context, intent: Intent) {
                if (intent.action == PERMISSION) {
                    val (device, done) = waiting ?: return
                    waiting = null
                    done(manager.hasPermission(device))
                } else {
                    changed()
                }
            }
        }
        val filter = IntentFilter(PERMISSION).apply {
            addAction(UsbManager.ACTION_USB_DEVICE_ATTACHED)
            addAction(UsbManager.ACTION_USB_DEVICE_DETACHED)
        }
        if (Build.VERSION.SDK_INT >= 33) {
            context.registerReceiver(receiver, filter, Context.RECEIVER_NOT_EXPORTED)
        } else {
            // Another app could send these, but they only make this app look again.
            @Suppress("UnspecifiedRegisterReceiverFlag")
            context.registerReceiver(receiver, filter)
        }
    }

    private fun driver(device: UsbDevice): UsbSerialDriver? =
        espressif.probeDevice(device) ?: UsbSerialProber.getDefaultProber().probeDevice(device)

    /** Devices that may be a Jade, or with [all] every USB serial device. */
    fun list(ids: Set<Pair<Int, Int>>, all: Boolean): List<UsbDevice> =
        manager.deviceList.values
            .filter { all || (it.vendorId to it.productId) in ids }
            .filter { driver(it) != null }
            .sortedBy { it.deviceName }

    fun withPermission(device: UsbDevice, done: (Boolean) -> Unit) {
        if (manager.hasPermission(device)) return done(true)
        waiting = device to done
        val flags = if (Build.VERSION.SDK_INT >= 31) PendingIntent.FLAG_MUTABLE else 0
        val intent = Intent(PERMISSION).setPackage(context.packageName)
        manager.requestPermission(device, PendingIntent.getBroadcast(context, 0, intent, flags))
    }

    /** Opens the device. [lost] runs when the cable is out, not after [UsbLink.close]. */
    fun open(device: UsbDevice, lost: (UsbLink) -> Unit): UsbLink {
        val port = driver(device)?.ports?.firstOrNull() ?: throw IOException("no serial port on this USB device")
        val connection = manager.openDevice(device) ?: throw IOException("Android did not open the USB device")
        try {
            port.open(connection)
            port.setParameters(BAUD_RATE, 8, UsbSerialPort.STOPBITS_1, UsbSerialPort.PARITY_NONE)
            // Raised lines can restart the Jade.
            try {
                port.dtr = false
                port.rts = false
            } catch (_: UnsupportedOperationException) {
            }
            return UsbLink(port, lost)
        } catch (e: Exception) {
            runCatching { port.close() }
            connection.close()
            throw e
        }
    }
}

/** A byte link to a Jade (USB serial or Bluetooth LE), bridged over a socket pair. */
interface JadeLink {
    /** The descriptor for the Rust library, which then owns it. */
    fun detachFd(): Int
    /** Hangs up on both sides. True the first time. */
    fun close(): Boolean
}

/**
 * Carries bytes between the USB port and a socket. The Rust library has the
 * other end of the socket and speaks the Jade protocol. Either side can hang up.
 */
class UsbLink(private val port: UsbSerialPort, private val lost: (UsbLink) -> Unit) : JadeLink, SerialInputOutputManager.Listener {
    private val closed = AtomicBoolean()
    private val ours: ParcelFileDescriptor
    private val theirs: ParcelFileDescriptor
    private val toRust: FileOutputStream
    private val reader: SerialInputOutputManager

    init {
        val (a, b) = ParcelFileDescriptor.createSocketPair()
        ours = a
        theirs = b
        toRust = FileOutputStream(ours.fileDescriptor)
        reader = SerialInputOutputManager(port, this)
        reader.start()
        Thread(::writeToUsb, "usb-write").start()
    }

    /** The descriptor for the library, which then owns it. */
    override fun detachFd(): Int = theirs.detachFd()

    private fun writeToUsb() {
        val fromRust = FileInputStream(ours.fileDescriptor)
        val buffer = ByteArray(4096)
        try {
            while (true) {
                val n = fromRust.read(buffer)
                if (n < 0) break
                port.write(buffer, n, WRITE_TIMEOUT_MS)
            }
            close()
        } catch (_: IOException) {
            fail()
        }
        // Only here, when this thread no longer uses the descriptor.
        runCatching { ours.close() }
    }

    override fun onNewData(data: ByteArray) {
        try {
            toRust.write(data)
        } catch (_: IOException) {
            close()
        }
    }

    override fun onRunError(e: Exception) = fail()

    private fun fail() {
        if (close()) lost(this)
    }

    /** Hangs up on both sides. True the first time. */
    override fun close(): Boolean {
        if (!closed.compareAndSet(false, true)) return false
        // Wakes up both the library and the thread above.
        runCatching { Os.shutdown(ours.fileDescriptor, OsConstants.SHUT_RDWR) }
        reader.stop()
        runCatching { port.close() }
        return true
    }
}
